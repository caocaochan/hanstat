//! Non-secret local persistence for LastingTales: book links, chapter offsets,
//! cached open journeys, and monthly rate-limit state.
//!
//! Kept in `lastingtales.json` in [`crate::models::app_dir`]. Never stores
//! access tokens, refresh tokens, authorization codes, or PKCE verifiers.

use super::api::{Journey, MAX_PROGRESS, MediaType};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

const FILE: &str = "lastingtales.json";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BookLink {
    pub media_id: String,
    pub journey_id: Option<String>,
    pub title: String,
    pub media_type: MediaType,
    pub last_posted_progress: Option<u32>,
    pub cached_total: Option<u32>,
    pub character_count: Option<u32>,
    pub main_chapter_count: Option<u32>,
    pub extra_chapter_count: Option<u32>,
    /// Added to Yedu's 0-based reader spine index to compute LastingTales's
    /// chapter number (`chapter = spine + chapter_offset`). Defaults to `1`
    /// (or less when leading cover/TOC/frontmatter items are skipped).
    pub chapter_offset: i32,
    /// Pending title ID returned by `POST /api/v1/suggestions` while awaiting
    /// admin approval (cannot start a journey until approved).
    pub pending_suggestion_id: Option<String>,
    /// Unix milliseconds when this link was last modified (used for LWW cross-device sync).
    #[serde(default)]
    pub updated_at: u64,
}

impl Default for BookLink {
    fn default() -> Self {
        Self {
            media_id: String::new(),
            journey_id: None,
            title: String::new(),
            media_type: MediaType::WebNovel,
            last_posted_progress: None,
            cached_total: None,
            character_count: None,
            main_chapter_count: None,
            extra_chapter_count: None,
            chapter_offset: 1,
            pending_suggestion_id: None,
            updated_at: 0,
        }
    }
}

pub fn now_unix_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

impl BookLink {
    pub fn from_journey(j: &Journey, chapter_offset: i32) -> Self {
        Self {
            media_id: j.media_id.clone(),
            journey_id: Some(j.journey_id.clone()),
            title: j.title.clone(),
            media_type: j.media_type,
            last_posted_progress: j.progress,
            cached_total: j.total,
            character_count: j.character_count,
            main_chapter_count: j.main_chapter_count,
            extra_chapter_count: j.extra_chapter_count,
            chapter_offset,
            pending_suggestion_id: None,
            updated_at: now_unix_ms(),
        }
    }

    pub fn apply_journey(&mut self, j: &Journey) {
        self.media_id = j.media_id.clone();
        self.journey_id = Some(j.journey_id.clone());
        self.title = j.title.clone();
        self.media_type = j.media_type;
        if j.progress.is_some() {
            self.last_posted_progress = j.progress;
        }
        self.cached_total = j.total;
        self.character_count = j.character_count;
        self.main_chapter_count = j.main_chapter_count;
        self.extra_chapter_count = j.extra_chapter_count;
        self.pending_suggestion_id = None;
        self.updated_at = now_unix_ms();
    }

    /// Compute the LastingTales chapter number for 0-based `spine`.
    pub fn chapter_for_spine(&self, spine: u32) -> u32 {
        let raw = i64::from(spine) + i64::from(self.chapter_offset);
        raw.clamp(0, i64::from(MAX_PROGRESS)) as u32
    }

    /// Calibrate `chapter_offset` so that `spine` corresponds to `chapter`.
    pub fn calibrate(&mut self, spine: u32, chapter: u32) {
        self.chapter_offset = (i64::from(chapter) - i64::from(spine))
            .clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
        self.updated_at = now_unix_ms();
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Store {
    pub links: BTreeMap<String, BookLink>,
    /// Tombstones (`book_id -> deleted_at_ms`) so unlinks propagate across synced devices.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub removed: BTreeMap<String, u64>,
    pub journeys: Vec<Journey>,
    /// UTC `(year, month)` in which `429 monthly_limit_reached` was received.
    pub rate_limited_utc_ym: Option<(i32, u8)>,
}

impl Store {
    pub fn path() -> PathBuf {
        crate::models::app_dir().join(FILE)
    }

    pub fn load() -> Self {
        if cfg!(test) {
            return Self::default();
        }
        crate::saver::load_json::<Self>(&Self::path()).unwrap_or_default()
    }

    pub fn save(&self) -> Result<(), String> {
        if cfg!(test) {
            return Ok(());
        }
        let bytes = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        crate::saver::write(&Self::path(), bytes)
    }

    pub fn link(&self, book_id: &str) -> Option<&BookLink> {
        self.links.get(book_id)
    }

    pub fn link_mut(&mut self, book_id: &str) -> Option<&mut BookLink> {
        self.links.get_mut(book_id)
    }

    pub fn set_link(&mut self, book_id: String, mut link: BookLink) {
        if link.updated_at == 0 {
            link.updated_at = now_unix_ms();
        }
        self.removed.remove(&book_id);
        self.links.insert(book_id, link);
    }

    pub fn remove_link(&mut self, book_id: &str) -> bool {
        let existed = self.links.remove(book_id).is_some();
        if existed {
            self.removed.insert(book_id.to_owned(), now_unix_ms());
        }
        existed
    }

    /// Export all LastingTales book links & unlink tombstones for cross-device sync.
    pub fn export_sync(
        &self,
        post_mode: Option<String>,
        fetch_journeys_on_start: Option<bool>,
        settings_updated_at: u64,
    ) -> hanstat_reading_core::lan::LastingTalesSync {
        let mut links = BTreeMap::new();
        for (book_id, link) in &self.links {
            if !hanstat_reading_core::lan::is_book_id(book_id)
                || links.len() >= hanstat_reading_core::lan::MAX_LASTINGTALES_LINKS
            {
                continue;
            }
            links.insert(
                book_id.clone(),
                hanstat_reading_core::lan::LastingTalesLinkSync {
                    media_id: link.media_id.clone(),
                    journey_id: link.journey_id.clone(),
                    title: link.title.chars().take(250).collect(),
                    media_type: link.media_type.as_api_str().to_owned(),
                    last_posted_progress: link.last_posted_progress,
                    cached_total: link.cached_total,
                    character_count: link.character_count,
                    main_chapter_count: link.main_chapter_count,
                    extra_chapter_count: link.extra_chapter_count,
                    chapter_offset: link.chapter_offset,
                    pending_suggestion_id: link.pending_suggestion_id.clone(),
                    updated_at: link.updated_at,
                },
            );
        }
        let mut removed = BTreeMap::new();
        for (book_id, &ts) in &self.removed {
            if hanstat_reading_core::lan::is_book_id(book_id)
                && removed.len() < hanstat_reading_core::lan::MAX_LASTINGTALES_LINKS
            {
                removed.insert(book_id.clone(), ts);
            }
        }
        hanstat_reading_core::lan::LastingTalesSync {
            links,
            removed,
            post_mode,
            fetch_journeys_on_start,
            settings_updated_at,
        }
    }

    /// Idempotently merge incoming LastingTales links & tombstones using LWW timestamps
    /// (preserving the higher `last_posted_progress` on identical journeys).
    pub fn merge_sync(&mut self, incoming: &hanstat_reading_core::lan::LastingTalesSync) -> bool {
        let mut changed = false;
        for (book_id, &del_ts) in &incoming.removed {
            if !hanstat_reading_core::lan::is_book_id(book_id) {
                continue;
            }
            let prev_del = self.removed.get(book_id).copied().unwrap_or(0);
            if del_ts > prev_del {
                self.removed.insert(book_id.clone(), del_ts);
                changed = true;
            }
            if let Some(local) = self.links.get(book_id)
                && local.updated_at < del_ts
            {
                self.links.remove(book_id);
                changed = true;
            }
        }
        for (book_id, inc) in &incoming.links {
            if !hanstat_reading_core::lan::is_book_id(book_id) {
                continue;
            }
            if let Some(&del_ts) = self.removed.get(book_id)
                && del_ts > inc.updated_at
            {
                continue;
            }
            let media_type = match inc.media_type.as_str() {
                "book" => MediaType::Book,
                _ => MediaType::WebNovel,
            };
            let converted = BookLink {
                media_id: inc.media_id.clone(),
                journey_id: inc.journey_id.clone(),
                title: inc.title.clone(),
                media_type,
                last_posted_progress: inc.last_posted_progress,
                cached_total: inc.cached_total,
                character_count: inc.character_count,
                main_chapter_count: inc.main_chapter_count,
                extra_chapter_count: inc.extra_chapter_count,
                chapter_offset: inc.chapter_offset,
                pending_suggestion_id: inc.pending_suggestion_id.clone(),
                updated_at: inc.updated_at,
            };
            match self.links.get_mut(book_id) {
                None => {
                    self.removed.remove(book_id);
                    self.links.insert(book_id.clone(), converted);
                    changed = true;
                }
                Some(local) => {
                    let same_journey =
                        local.journey_id.is_some() && local.journey_id == converted.journey_id;
                    let max_progress =
                        match (local.last_posted_progress, converted.last_posted_progress) {
                            (Some(a), Some(b)) if same_journey => Some(a.max(b)),
                            (Some(a), None) if same_journey => Some(a),
                            (None, Some(b)) => Some(b),
                            (_, b) => b,
                        };
                    let adopt_incoming = converted.updated_at > local.updated_at
                        || (converted.updated_at == local.updated_at
                            && local.journey_id.is_none()
                            && converted.journey_id.is_some());
                    if adopt_incoming {
                        let mut next = converted;
                        if same_journey {
                            next.last_posted_progress = max_progress;
                        }
                        if *local != next {
                            *local = next;
                            changed = true;
                        }
                    } else if same_journey && local.last_posted_progress != max_progress {
                        local.last_posted_progress = max_progress;
                        changed = true;
                    }
                }
            }
        }
        changed
    }

    /// Move a book's LastingTales mapping when its file hash changes (e.g. a
    /// DuChinese or JJWXC EPUB rebuilt with newly published chapters).
    pub fn rekey(&mut self, old: &str, new: &str) -> bool {
        if old == new {
            return false;
        }
        if let Some(link) = self.links.remove(old) {
            self.links.insert(new.to_owned(), link);
            true
        } else {
            false
        }
    }

    /// Refresh cached open journeys and synchronize any linked books that match.
    pub fn update_journeys(&mut self, journeys: Vec<Journey>) {
        for link in self.links.values_mut() {
            if let Some(jid) = &link.journey_id {
                if let Some(j) = journeys.iter().find(|j| &j.journey_id == jid) {
                    link.apply_journey(j);
                }
            } else if !link.media_id.is_empty()
                && let Some(j) = journeys.iter().find(|j| j.media_id == link.media_id)
            {
                link.apply_journey(j);
            }
        }
        self.journeys = journeys;
    }

    pub fn clear_journey_id(&mut self, journey_id: &str) -> bool {
        let mut changed = false;
        for link in self.links.values_mut() {
            if link.journey_id.as_deref() == Some(journey_id) {
                link.journey_id = None;
                changed = true;
            }
        }
        let before = self.journeys.len();
        self.journeys.retain(|j| j.journey_id != journey_id);
        changed || self.journeys.len() != before
    }

    pub fn is_rate_limited_now(&self) -> bool {
        self.rate_limited_utc_ym == Some(current_utc_ym())
    }

    pub fn mark_rate_limited_now(&mut self) {
        self.rate_limited_utc_ym = Some(current_utc_ym());
    }

    pub fn clear_expired_rate_limit(&mut self) -> bool {
        if let Some(ym) = self.rate_limited_utc_ym
            && ym != current_utc_ym()
        {
            self.rate_limited_utc_ym = None;
            return true;
        }
        false
    }
}

/// Current UTC `(year, month)` for checking the monthly API limit reset.
pub fn current_utc_ym() -> (i32, u8) {
    let now = jiff::Timestamp::now();
    let dt = now.to_zoned(jiff::tz::TimeZone::UTC).date();
    (i32::from(dt.year()), dt.month() as u8)
}

/// Estimate the initial `chapter_offset` for a book from its included sections
/// (skipping leading excluded frontmatter/cover/TOC items) so the first body
/// chapter maps to chapter 1.
pub fn default_chapter_offset(sections: Option<&[bool]>) -> i32 {
    let leading_skipped = sections
        .and_then(|s| s.iter().position(|&included| included))
        .unwrap_or(0);
    1 - (leading_skipped as i32)
}

/// Explicit main-chapter markers such as `第一章`, `第12章`, `第一百零八回`,
/// `第3节`, `第1话`, `제1화`, `1장`, `Chapter 1`, `Ch. 2`.
/// Excludes volume/part containers (`卷`, `部`, `册`, `辑`, `季`).
static EXPLICIT_MAIN_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)(?:(?:^|[\s\u{3000}·•\-—–|:：/])第\s*[0-9０-９零〇一二三四五六七八九十百千万萬两兩]+\s*[章回节節篇幕话話课課](?:\s|$|[:：.\-–—、，,（(【\[])|^\s*(?:제\s*)?[0-9０-９]+\s*(?:화|회|장|편)(?:\s|$|[:：.\-–—.])|^\s*(?:chapter|ch\.?|episode|ep\.?)\s*(?:\d+|[ivxlcdm]+)(?:\s|$|[:：.\-–—.]))",
    )
    .unwrap()
});

/// Extra / bonus chapter markers (checked before main chapter markers so e.g.
/// `番外 第一章` counts as an extra chapter rather than a main chapter).
static EXTRA_CHAPTER_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)(?:^\s*(?:番外|特别篇|特別篇|外传|外傳|特典|彩蛋|小剧场|小劇場|외전|번외|특별편|(?:extra|bonus|side\s+story|special\s+chapter|omake)(?:\s|$|[:：.\-–—0-9]))|[【\[]\s*(?:番外|特别篇|特別篇|外传|外傳|特典|彩蛋|extra|bonus)\s*[】\]])",
    )
    .unwrap()
});

/// Front matter, back matter, and volume/part container headers that should
/// never be counted as main chapters.
static NON_CHAPTER_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)^(?:\s*(?:第\s*[0-9０-９零〇一二三四五六七八九十百千万萬两兩]+\s*[卷部册冊辑輯季]|卷\s*[0-9０-９零〇一二三四五六七八九十百千万萬两兩]+|[上中下][卷部册冊]|(?:volume|vol\.?|part|book|act)\s*(?:\d+|[ivxlcdm]+)|封面|书名页|書名頁|扉页|扉頁|版权(?:页|信息|声明)?|版權(?:頁|信息|聲明)?|内容简介|內容簡介|简介|簡介|作者简介|作者簡介|目录|目錄|前言|序言|序幕|序章|楔子|引子|自序|译序|譯序|导读|導讀|推荐序|推薦序|序|尾声|尾聲|终章|終章|后记|後記|跋|致谢|致謝|完结感言|完結感言|作者的话|作者的話|附录|附錄|注释|注釋|人物表|人物介绍|人物介紹|人物关系|人物關係|书评|書評|宣传|宣傳|广告|廣告|cover|title\s*page|copyright|colophon|table\s+of\s+contents|contents|preface|foreword|introduction|prologue|epilogue|afterword|acknowledg(?:e)?ments|appendix|about\s+the\s+author|front\s+matter|프롤로그|에필로그|작가의\s*말|목차|표지|판권)(?:\s|$|[:：.\-–—、，,（(【\[])|\s*第\s*[0-9０-９零〇一二三四五六七八九十百千万萬两兩]+\s*[卷部册冊辑輯季]\s*$)",
    )
    .unwrap()
});

/// Secondary numbered chapter headings (used only when no explicit `第一章` /
/// `Chapter 1` / `1화` pattern is present, e.g. `01 标题`, `1. 标题`, `一、标题`).
static NUMBERED_MAIN_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"^\s*(?:[0-9０-９]{1,4}\s*[\.、:：\-–—\s]\s*\S|[0-9０-９]{1,4}$|[一二三四五六七八九十百两兩]{1,5}\s*[、.．:：\s]\s*\S|[（(][0-9０-９一二三四五六七八九十百两兩]{1,5}[）)])",
    )
    .unwrap()
});

/// Extract heading tag contents (`<h1>`..`<h4>`) from XHTML/HTML source.
static HTML_HEADING_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?is)<h[1-4]\b[^>]*>(.*?)</h[1-4]>").unwrap());
static HTML_TAG_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)<[^>]+>").unwrap());

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DetectedChapters {
    pub main_chapters: Option<u32>,
    pub extra_chapters: Option<u32>,
    pub first_main_spine: Option<u32>,
}

#[derive(Clone, Debug)]
struct HeadingCandidate {
    label: String,
    depth: usize,
    spine: usize,
    fragment: Option<String>,
}

fn normalize_label(s: &str) -> String {
    let mut out = String::new();
    for word in s.split_whitespace() {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
    }
    out
}

fn is_extra_label(label: &str) -> bool {
    EXTRA_CHAPTER_RE.is_match(label)
}

fn is_explicit_main_label(label: &str) -> bool {
    !is_extra_label(label) && EXPLICIT_MAIN_RE.is_match(label)
}

fn is_non_chapter_label(label: &str) -> bool {
    !is_explicit_main_label(label) && NON_CHAPTER_RE.is_match(label)
}

fn is_numbered_main_label(label: &str) -> bool {
    !is_extra_label(label) && !is_non_chapter_label(label) && NUMBERED_MAIN_RE.is_match(label)
}

fn classify_candidates(candidates: &[HeadingCandidate]) -> DetectedChapters {
    if candidates.is_empty() {
        return DetectedChapters::default();
    }

    // Deduplicate identical `(spine, fragment, label)` entries while preserving order,
    // and track whether each entry is a container with deeper child entries.
    let mut seen = HashSet::new();
    let mut items: Vec<&HeadingCandidate> = Vec::with_capacity(candidates.len());
    for c in candidates {
        let key = (c.spine, c.fragment.as_deref(), c.label.as_str());
        if seen.insert(key) {
            items.push(c);
        }
    }

    let has_children: Vec<bool> = (0..items.len())
        .map(|i| {
            items
                .get(i + 1)
                .is_some_and(|next| next.depth > items[i].depth)
        })
        .collect();

    // Mark items nested inside an extra-section container (e.g. a `番外` folder).
    let mut in_extra_group = vec![false; items.len()];
    let mut extra_parent_depth: Option<usize> = None;
    for (i, item) in items.iter().enumerate() {
        if let Some(d) = extra_parent_depth
            && item.depth <= d
        {
            extra_parent_depth = None;
        }
        if extra_parent_depth.is_some() {
            in_extra_group[i] = true;
        } else if is_extra_label(&item.label) && has_children[i] {
            extra_parent_depth = Some(item.depth);
        }
    }

    let mut extra_count: u32 = 0;
    for (i, item) in items.iter().enumerate() {
        if has_children[i] {
            continue;
        }
        if in_extra_group[i] || is_extra_label(&item.label) {
            extra_count = extra_count.saturating_add(1);
        }
    }
    let extra_chapters = (extra_count > 0).then_some(extra_count);

    // Tier 1: Explicit chapter markers (`第一章`, `第1章`, `Chapter 1`, `1화`, etc.).
    let mut t1_count: u32 = 0;
    let mut t1_first_spine: Option<u32> = None;
    for (i, item) in items.iter().enumerate() {
        if in_extra_group[i] || is_extra_label(&item.label) {
            continue;
        }
        if is_explicit_main_label(&item.label) {
            t1_count = t1_count.saturating_add(1);
            if t1_first_spine.is_none() {
                t1_first_spine = u32::try_from(item.spine).ok();
            }
        }
    }
    if t1_count > 0 {
        return DetectedChapters {
            main_chapters: Some(t1_count),
            extra_chapters,
            first_main_spine: t1_first_spine,
        };
    }

    // Tier 2: Numbered chapter headings (`01 ...`, `1. ...`, `一、...`), leaf items only.
    let mut t2_count: u32 = 0;
    let mut t2_first_spine: Option<u32> = None;
    for (i, item) in items.iter().enumerate() {
        if has_children[i] || in_extra_group[i] {
            continue;
        }
        if is_numbered_main_label(&item.label) {
            t2_count = t2_count.saturating_add(1);
            if t2_first_spine.is_none() {
                t2_first_spine = u32::try_from(item.spine).ok();
            }
        }
    }
    if t2_count > 0 {
        return DetectedChapters {
            main_chapters: Some(t2_count),
            extra_chapters,
            first_main_spine: t2_first_spine,
        };
    }

    // Tier 3: Leaf TOC entries excluding front/back matter, volume dividers, and extras.
    let mut t3_count: u32 = 0;
    let mut t3_first_spine: Option<u32> = None;
    for (i, item) in items.iter().enumerate() {
        if has_children[i] || in_extra_group[i] || is_extra_label(&item.label) {
            continue;
        }
        if !item.label.is_empty() && !is_non_chapter_label(&item.label) {
            t3_count = t3_count.saturating_add(1);
            if t3_first_spine.is_none() {
                t3_first_spine = u32::try_from(item.spine).ok();
            }
        }
    }
    DetectedChapters {
        main_chapters: (t3_count > 0).then_some(t3_count),
        extra_chapters,
        first_main_spine: t3_first_spine,
    }
}

fn scan_spine_explicit_headings(epub: &hanstat_reading_core::epub::Epub) -> DetectedChapters {
    let mut candidates = Vec::new();
    for (spine_idx, href) in epub.spine.iter().enumerate() {
        let Some(bytes) = epub.read(href) else {
            continue;
        };
        let Ok(html) = std::str::from_utf8(&bytes) else {
            continue;
        };
        let mut found_in_doc = false;
        for cap in HTML_HEADING_RE.captures_iter(html) {
            let inner = HTML_TAG_RE.replace_all(&cap[1], " ");
            let label = normalize_label(&inner);
            if !label.is_empty()
                && label.chars().count() <= 80
                && (is_explicit_main_label(&label) || is_extra_label(&label))
            {
                candidates.push(HeadingCandidate {
                    label,
                    depth: 0,
                    spine: spine_idx,
                    fragment: Some(format!("h-{}", candidates.len())),
                });
                found_in_doc = true;
            }
        }
        if !found_in_doc {
            // Fallback: inspect the first couple of short non-empty lines of text.
            let stripped = HTML_TAG_RE.replace_all(html, "\n");
            for line in stripped
                .lines()
                .map(normalize_label)
                .filter(|l| !l.is_empty())
                .take(4)
            {
                if line.chars().count() <= 80
                    && (is_explicit_main_label(&line) || is_extra_label(&line))
                {
                    candidates.push(HeadingCandidate {
                        label: line,
                        depth: 0,
                        spine: spine_idx,
                        fragment: None,
                    });
                    break;
                }
            }
        }
    }
    classify_candidates(&candidates)
}

/// Detect main and extra chapter counts from an opened EPUB/TXT using chapter
/// heading patterns (`第一章`, `第1章`, `Chapter 1`, `1화`, `番外`, etc.).
pub fn detect_chapters(epub: &hanstat_reading_core::epub::Epub) -> DetectedChapters {
    let toc_candidates: Vec<HeadingCandidate> = epub
        .toc
        .iter()
        .map(|t| HeadingCandidate {
            label: normalize_label(&t.label),
            depth: t.depth,
            spine: t.spine,
            fragment: t.fragment.clone(),
        })
        .collect();

    // First check if the TOC itself has explicit chapter markers (`第一章`, etc.).
    let has_toc_explicit = toc_candidates
        .iter()
        .any(|c| is_explicit_main_label(&c.label));
    if has_toc_explicit {
        return classify_candidates(&toc_candidates);
    }

    // If the TOC has no explicit markers (e.g. volume-only TOC or missing TOC),
    // scan spine headings for explicit `第一章` / `Chapter 1` / `番外` patterns.
    let from_spine = scan_spine_explicit_headings(epub);
    if from_spine.main_chapters.is_some() {
        return from_spine;
    }

    // Otherwise fall back to numbered or front/back-matter-filtered TOC entries.
    let from_toc = classify_candidates(&toc_candidates);
    if from_toc.main_chapters.is_some() || from_toc.extra_chapters.is_some() {
        return from_toc;
    }

    from_spine
}

/// Read basic book metadata (title, author, suggested language code, and
/// pattern-detected main/extra chapter counts) from an EPUB/TXT without
/// running full analysis.
pub fn read_book_metadata(
    path: &Path,
    book_id: &str,
    entry: Option<&crate::history::Entry>,
) -> BookMetadata {
    let mut title = entry.map(|e| e.title.clone()).unwrap_or_default();
    let mut author = String::new();
    let mut main_chapters;
    let mut extra_chapters: Option<u32> = None;
    let mut first_main_spine: Option<u32> = None;
    let mut epub_lang = None;
    let mut epub_korean = false;

    if let Ok(epub) = {
        let input = crate::settings::Settings::load().inputs_for(path, Some(book_id));
        hanstat_reading_core::epub::Epub::open(path, input.encoding, input.language)
    } {
        if title.trim().is_empty() && !epub.title.trim().is_empty() {
            title = epub.title.clone();
        }
        if !epub.author.trim().is_empty() {
            author = epub.author.trim().to_owned();
        }
        let detected = detect_chapters(&epub);
        main_chapters = detected.main_chapters;
        extra_chapters = detected.extra_chapters;
        first_main_spine = detected.first_main_spine;
        if main_chapters.is_none() && !epub.spine.is_empty() {
            main_chapters = entry
                .map(|e| e.stats.sections_included)
                .filter(|&n| n > 0)
                .and_then(|n| u32::try_from(n).ok())
                .or_else(|| u32::try_from(epub.spine.len()).ok());
        }
        epub_lang = epub.language.clone();
        epub_korean = epub.lang.is_ko();
    } else {
        main_chapters = entry
            .map(|e| e.stats.sections_included)
            .filter(|&n| n > 0)
            .and_then(|n| u32::try_from(n).ok());
    }

    if title.trim().is_empty()
        && let Some(stem) = path.file_stem()
    {
        title = stem.to_string_lossy().trim().to_owned();
    }

    let language = guess_suggestion_language(entry, epub_lang.as_deref(), epub_korean);
    let character_count = entry
        .map(|e| e.stats.han_total)
        .filter(|&n| n > 0)
        .and_then(|n| u32::try_from(n).ok());

    BookMetadata {
        title,
        author,
        language,
        character_count,
        chapter_count: main_chapters,
        extra_chapter_count: extra_chapters,
        first_main_spine,
    }
}

#[derive(Clone, Debug, Default)]
pub struct BookMetadata {
    pub title: String,
    pub author: String,
    pub language: &'static str,
    pub character_count: Option<u32>,
    pub chapter_count: Option<u32>,
    pub extra_chapter_count: Option<u32>,
    pub first_main_spine: Option<u32>,
}

fn guess_suggestion_language(
    entry: Option<&crate::history::Entry>,
    epub_lang: Option<&str>,
    epub_korean: bool,
) -> &'static str {
    if epub_korean || entry.is_some_and(|e| e.stats.language.is_korean()) {
        return "ko";
    }
    if let Some(e) = entry {
        if e.stats.variant.eq_ignore_ascii_case("traditional") {
            return "zh-Hant";
        }
        if e.stats.variant.eq_ignore_ascii_case("simplified") {
            return "zh-Hans";
        }
    }
    if let Some(lang) = epub_lang {
        let lower = lang.to_ascii_lowercase();
        if lower.starts_with("ko") {
            return "ko";
        }
        if lower.starts_with("en") {
            return "en";
        }
        if lower.contains("hant") || lower.contains("tw") || lower.contains("hk") {
            return "zh-Hant";
        }
    }
    "zh-Hans"
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lastingtales::api::JourneyStatus;

    #[test]
    fn chapter_offset_and_calibration() {
        assert_eq!(default_chapter_offset(None), 1);
        assert_eq!(
            default_chapter_offset(Some(&[false, false, true, true])),
            -1
        );

        let mut link = BookLink {
            chapter_offset: default_chapter_offset(Some(&[false, false, true, true])),
            ..Default::default()
        };
        assert_eq!(link.chapter_for_spine(2), 1);
        assert_eq!(link.chapter_for_spine(11), 10);
        // Spine before first body chapter clamps cleanly to 0.
        assert_eq!(link.chapter_for_spine(0), 0);

        link.calibrate(5, 3);
        assert_eq!(link.chapter_for_spine(5), 3);
        assert_eq!(link.chapter_for_spine(6), 4);
    }

    #[test]
    fn store_rekey_and_clear_closed_journey() {
        let mut store = Store::default();
        let j = Journey {
            journey_id: "j-1".to_owned(),
            media_id: "m-1".to_owned(),
            title: "Test".to_owned(),
            media_type: MediaType::WebNovel,
            status: JourneyStatus::InProgress,
            started_on: "2026-12-09".to_owned(),
            progress: Some(12),
            total: Some(100),
            character_count: Some(250_000),
            main_chapter_count: Some(95),
            extra_chapter_count: Some(5),
        };
        store.set_link("old-id".to_owned(), BookLink::from_journey(&j, 1));
        assert_eq!(store.link("old-id").unwrap().character_count, Some(250_000));
        assert_eq!(store.link("old-id").unwrap().main_chapter_count, Some(95));
        assert_eq!(store.link("old-id").unwrap().extra_chapter_count, Some(5));
        store.update_journeys(vec![j]);
        assert!(store.rekey("old-id", "new-id"));
        assert!(store.link("old-id").is_none());
        assert_eq!(
            store.link("new-id").unwrap().journey_id.as_deref(),
            Some("j-1")
        );

        assert!(store.clear_journey_id("j-1"));
        assert_eq!(store.link("new-id").unwrap().journey_id, None);
        assert!(store.journeys.is_empty());
    }

    #[test]
    fn detects_explicit_main_and_extra_chapters_ignoring_front_and_back_matter() {
        let toc = vec![
            HeadingCandidate {
                label: "封面".into(),
                depth: 0,
                spine: 0,
                fragment: None,
            },
            HeadingCandidate {
                label: "版权信息".into(),
                depth: 0,
                spine: 1,
                fragment: None,
            },
            HeadingCandidate {
                label: "序言".into(),
                depth: 0,
                spine: 2,
                fragment: None,
            },
            HeadingCandidate {
                label: "第一卷 起始".into(),
                depth: 0,
                spine: 3,
                fragment: None,
            },
            HeadingCandidate {
                label: "第一章 深夜的便利店".into(),
                depth: 1,
                spine: 4,
                fragment: None,
            },
            HeadingCandidate {
                label: "第2章 新的客人".into(),
                depth: 1,
                spine: 5,
                fragment: None,
            },
            HeadingCandidate {
                label: "第三章 雨夜".into(),
                depth: 1,
                spine: 6,
                fragment: None,
            },
            HeadingCandidate {
                label: "番外 第一章 圣诞节".into(),
                depth: 1,
                spine: 7,
                fragment: None,
            },
            HeadingCandidate {
                label: "番外二 春日".into(),
                depth: 1,
                spine: 8,
                fragment: None,
            },
            HeadingCandidate {
                label: "后记".into(),
                depth: 0,
                spine: 9,
                fragment: None,
            },
        ];
        let d = classify_candidates(&toc);
        assert_eq!(d.main_chapters, Some(3));
        assert_eq!(d.extra_chapters, Some(2));
        assert_eq!(d.first_main_spine, Some(4));
    }

    #[test]
    fn detects_grouped_extras_and_filtered_named_chapters() {
        let toc = vec![
            HeadingCandidate {
                label: "封面".into(),
                depth: 0,
                spine: 0,
                fragment: None,
            },
            HeadingCandidate {
                label: "目录".into(),
                depth: 0,
                spine: 1,
                fragment: None,
            },
            HeadingCandidate {
                label: "独孤回归".into(),
                depth: 0,
                spine: 2,
                fragment: None,
            },
            HeadingCandidate {
                label: "雨夜来客".into(),
                depth: 0,
                spine: 3,
                fragment: None,
            },
            HeadingCandidate {
                label: "夏日便利店".into(),
                depth: 0,
                spine: 4,
                fragment: None,
            },
            HeadingCandidate {
                label: "番外篇".into(),
                depth: 0,
                spine: 5,
                fragment: None,
            },
            HeadingCandidate {
                label: "秋天的礼物".into(),
                depth: 1,
                spine: 6,
                fragment: None,
            },
            HeadingCandidate {
                label: "冬夜的咖啡".into(),
                depth: 1,
                spine: 7,
                fragment: None,
            },
            HeadingCandidate {
                label: "作者的话".into(),
                depth: 0,
                spine: 8,
                fragment: None,
            },
        ];
        let d = classify_candidates(&toc);
        assert_eq!(d.main_chapters, Some(3));
        assert_eq!(d.extra_chapters, Some(2));
        assert_eq!(d.first_main_spine, Some(2));
    }

    #[test]
    fn detects_korean_and_english_chapters() {
        let ko = vec![
            HeadingCandidate {
                label: "표지".into(),
                depth: 0,
                spine: 0,
                fragment: None,
            },
            HeadingCandidate {
                label: "프롤로그".into(),
                depth: 0,
                spine: 1,
                fragment: None,
            },
            HeadingCandidate {
                label: "1화 시작".into(),
                depth: 0,
                spine: 2,
                fragment: None,
            },
            HeadingCandidate {
                label: "2화 만남".into(),
                depth: 0,
                spine: 3,
                fragment: None,
            },
            HeadingCandidate {
                label: "외전 1".into(),
                depth: 0,
                spine: 4,
                fragment: None,
            },
            HeadingCandidate {
                label: "작가의 말".into(),
                depth: 0,
                spine: 5,
                fragment: None,
            },
        ];
        assert_eq!(
            classify_candidates(&ko),
            DetectedChapters {
                main_chapters: Some(2),
                extra_chapters: Some(1),
                first_main_spine: Some(2),
            }
        );

        let en = vec![
            HeadingCandidate {
                label: "Cover".into(),
                depth: 0,
                spine: 0,
                fragment: None,
            },
            HeadingCandidate {
                label: "Prologue".into(),
                depth: 0,
                spine: 1,
                fragment: None,
            },
            HeadingCandidate {
                label: "Chapter 1: The Beginning".into(),
                depth: 0,
                spine: 2,
                fragment: None,
            },
            HeadingCandidate {
                label: "Chapter 2: The End".into(),
                depth: 0,
                spine: 3,
                fragment: None,
            },
            HeadingCandidate {
                label: "Epilogue".into(),
                depth: 0,
                spine: 4,
                fragment: None,
            },
        ];
        assert_eq!(
            classify_candidates(&en),
            DetectedChapters {
                main_chapters: Some(2),
                extra_chapters: None,
                first_main_spine: Some(2),
            }
        );
    }

    #[test]
    fn merge_sync_lww_tombstones_and_max_progress() {
        let book_a = "a".repeat(64);
        let book_b = "b".repeat(64);
        let mut local = Store::default();
        local.links.insert(
            book_a.clone(),
            BookLink {
                media_id: "m1".into(),
                journey_id: Some("j1".into()),
                title: "Book A".into(),
                media_type: MediaType::WebNovel,
                last_posted_progress: Some(12),
                cached_total: Some(100),
                character_count: None,
                main_chapter_count: Some(100),
                extra_chapter_count: None,
                chapter_offset: 0,
                pending_suggestion_id: None,
                updated_at: 2000,
            },
        );
        local.links.insert(
            book_b.clone(),
            BookLink {
                media_id: "m2".into(),
                journey_id: Some("j2".into()),
                title: "Book B".into(),
                media_type: MediaType::Book,
                last_posted_progress: Some(5),
                cached_total: None,
                character_count: None,
                main_chapter_count: None,
                extra_chapter_count: None,
                chapter_offset: 0,
                pending_suggestion_id: None,
                updated_at: 1000,
            },
        );

        let mut remote = Store::default();
        remote.links.insert(
            book_a.clone(),
            BookLink {
                media_id: "m1".into(),
                journey_id: Some("j1".into()),
                title: "Book A".into(),
                media_type: MediaType::WebNovel,
                last_posted_progress: Some(25),
                cached_total: Some(100),
                character_count: None,
                main_chapter_count: Some(100),
                extra_chapter_count: None,
                chapter_offset: 0,
                pending_suggestion_id: None,
                updated_at: 1500, // older metadata, but higher progress on same journey!
            },
        );
        remote.removed.insert(book_b.clone(), 3000); // newer unlink tombstone!

        let payload = remote.export_sync(None, None, 0);
        assert!(local.merge_sync(&payload));
        assert_eq!(local.links[&book_a].last_posted_progress, Some(25));
        assert_eq!(local.links[&book_a].updated_at, 2000);
        assert!(!local.links.contains_key(&book_b));
        assert_eq!(local.removed.get(&book_b), Some(&3000));
        // Second merge is idempotent
        assert!(!local.merge_sync(&payload));
    }
}

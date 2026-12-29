//! Shared LastingTales API endpoints, OAuth constants, validation bounds,
//! wire types, EPUB chapter-pattern detector, and link math for desktop
//! (`src/lastingtales/`) and Android (`LastingTales*.kt`).

use crate::epub::Epub;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::sync::LazyLock;

pub const SITE_URL: &str = "https://lastingtales.vercel.app";
pub const INTEGRATION_URL: &str = "https://lastingtales.vercel.app/integration";
pub const API_BASE: &str = "https://lastingtales.vercel.app/api/v1";
pub const AUTHORIZE_URL: &str = "https://jzcxypvivkjmlzkjswwl.supabase.co/auth/v1/oauth/authorize";
pub const TOKEN_URL: &str = "https://jzcxypvivkjmlzkjswwl.supabase.co/auth/v1/oauth/token";
pub const DESKTOP_CLIENT_ID: &str = "97ce5a47-7777-481b-9aae-cb5844759eaf";
pub const ANDROID_CLIENT_ID: &str = "448adc7e-6f03-4c2e-a93d-09cb2522c3cf";
pub const ANDROID_REDIRECT_URI: &str = "yedu://lastingtales/callback";

pub const MAX_PROGRESS: u32 = 100_000;
pub const MAX_COMMENT_CHARS: usize = 5_000;
pub const MAX_REVIEW_CHARS: usize = 10_000;
pub const MAX_FINISH_BODY_BYTES: usize = 64 * 1024;
pub const MAX_TITLE_CHARS: usize = 300;
pub const MAX_AUTHOR_CHARS: usize = 200;
pub const MAX_COUNT_VALUE: u32 = i32::MAX as u32;
pub const MAX_COVER_BYTES: usize = 256_000;
pub const MAX_COVER_SIDE_PX: u32 = 4_000;
pub const COVER_TARGET_MAX_SIDE_PX: u32 = 1_200;
pub const COVER_JPEG_QUALITIES: [u8; 6] = [85, 75, 65, 55, 45, 35];
pub const MAX_MULTIPART_BYTES: usize = 300_000;

/// Supported written language codes for `POST /api/v1/suggestions`.
pub const SUGGESTION_LANGUAGES: &[(&str, &str)] = &[
    ("zh-Hans", "Simplified Chinese (zh-Hans)"),
    ("zh-Hant", "Traditional Chinese (zh-Hant)"),
    ("ko", "Korean (ko)"),
    ("en", "English (en)"),
];

/// Supported region codes for `POST /api/v1/suggestions`.
pub const SUGGESTION_REGIONS: &[(&str, &str)] = &[
    ("", "Not specified"),
    ("CN", "China (CN)"),
    ("TW", "Taiwan (TW)"),
    ("HK", "Hong Kong (HK)"),
    ("KR", "South Korea (KR)"),
    ("US", "United States (US)"),
    ("GB", "United Kingdom (GB)"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaType {
    Book,
    WebNovel,
}

impl MediaType {
    pub fn as_api_str(self) -> &'static str {
        match self {
            Self::Book => "book",
            Self::WebNovel => "web_novel",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Book => "Book",
            Self::WebNovel => "Web novel",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JourneyStatus {
    InProgress,
    Paused,
}

impl JourneyStatus {
    pub fn label(self) -> &'static str {
        match self {
            Self::InProgress => "In progress",
            Self::Paused => "Paused",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchResult {
    pub media_id: String,
    pub title: String,
    pub media_type: MediaType,
    pub author: Option<String>,
    pub character_count: Option<u32>,
    pub main_chapter_count: Option<u32>,
    pub extra_chapter_count: Option<u32>,
    pub cover: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchResponse {
    pub results: Vec<SearchResult>,
    pub page: u32,
    pub total_results: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Journey {
    pub journey_id: String,
    pub media_id: String,
    pub title: String,
    pub media_type: MediaType,
    pub status: JourneyStatus,
    pub started_on: String,
    pub progress: Option<u32>,
    pub total: Option<u32>,
    #[serde(default)]
    pub character_count: Option<u32>,
    #[serde(default)]
    pub main_chapter_count: Option<u32>,
    #[serde(default)]
    pub extra_chapter_count: Option<u32>,
}

/// Exponential backoff in seconds for 5xx server errors: `(5 << attempt.min(6)).min(300)`.
pub fn retry_backoff_secs(attempt: u32) -> u64 {
    (5u64 << attempt.min(6)).min(300)
}

/// Map a 0-based spine index to a clamped LastingTales chapter progress value.
pub fn chapter_for_spine(spine: u32, chapter_offset: i32) -> u32 {
    let raw = i64::from(spine) + i64::from(chapter_offset);
    raw.clamp(0, i64::from(MAX_PROGRESS)) as u32
}

/// Calibrate `chapter_offset` so that `spine` maps to `chapter`.
pub fn calibrated_offset(spine: u32, chapter: u32) -> i32 {
    (i64::from(chapter) - i64::from(spine)).clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
}

/// Format a half-star rating (`1..=10`) as `"0.5"`..`"5.0"`.
pub fn format_half_star_rating(half_stars: u8) -> String {
    let clamped = half_stars.clamp(1, 10);
    format!("{}.{}", clamped / 2, if clamped % 2 == 1 { 5 } else { 0 })
}

/// Default `chapter_offset` from a book's included-section mask so the first
/// included section maps to Chapter 1.
pub fn default_chapter_offset(sections: Option<&[bool]>) -> i32 {
    let leading_skipped = sections
        .and_then(|s| s.iter().position(|&included| included))
        .unwrap_or(0);
    1 - (leading_skipped as i32)
}

// ---------------------------------------------------------------------------
// 3-tier EPUB chapter detection & book metadata (shared by desktop & Android)
// ---------------------------------------------------------------------------

static EXPLICIT_MAIN_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)(?:(?:^|[\s\u{3000}·•\-—–|:：/])第\s*[0-9０-９零〇一二三四五六七八九十百千万萬两兩]+\s*[章回节節篇幕话話课課](?:\s|$|[:：.\-–—、，,（(【\[])|^\s*(?:제\s*)?[0-9０-９]+\s*(?:화|회|장|편)(?:\s|$|[:：.\-–—.])|^\s*(?:chapter|ch\.?|episode|ep\.?)\s*(?:\d+|[ivxlcdm]+)(?:\s|$|[:：.\-–—.]))",
    )
    .unwrap()
});

static EXTRA_CHAPTER_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)(?:^\s*(?:番外|特别篇|特別篇|外传|外傳|特典|彩蛋|小剧场|小劇場|외전|번외|특별편|(?:extra|bonus|side\s+story|special\s+chapter|omake)(?:\s|$|[:：.\-–—0-9]))|[【\[]\s*(?:番外|特别篇|特別篇|外传|外傳|特典|彩蛋|extra|bonus)\s*[】\]])",
    )
    .unwrap()
});

static NON_CHAPTER_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)^(?:\s*(?:第\s*[0-9０-９零〇一二三四五六七八九十百千万萬两兩]+\s*[卷部册冊辑輯季]|卷\s*[0-9０-９零〇一二三四五六七八九十百千万萬两兩]+|[上中下][卷部册冊]|(?:volume|vol\.?|part|book|act)\s*(?:\d+|[ivxlcdm]+)|封面|书名页|書名頁|扉页|扉頁|版权(?:页|信息|声明)?|版權(?:頁|信息|聲明)?|内容简介|內容簡介|简介|簡介|作者简介|作者簡介|目录|目錄|前言|序言|序幕|序章|楔子|引子|自序|译序|譯序|导读|導讀|推荐序|推薦序|序|尾声|尾聲|终章|終章|后记|後記|跋|致谢|致謝|完结感言|完結感言|作者的话|作者的話|附录|附錄|注释|注釋|人物表|人物介绍|人物介紹|人物关系|人物關係|书评|書評|宣传|宣傳|广告|廣告|cover|title\s*page|copyright|colophon|table\s+of\s+contents|contents|preface|foreword|introduction|prologue|epilogue|afterword|acknowledg(?:e)?ments|appendix|about\s+the\s+author|front\s+matter|프롤로그|에필로그|작가의\s*말|목차|표지|판권)(?:\s|$|[:：.\-–—、，,（(【\[])|\s*第\s*[0-9０-９零〇一二三四五六七八九十百千万萬两兩]+\s*[卷部册冊辑輯季]\s*$)",
    )
    .unwrap()
});

static NUMBERED_MAIN_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"^\s*(?:[0-9０-９]{1,4}\s*[\.、:：\-–—\s]\s*\S|[0-9０-９]{1,4}$|[一二三四五六七八九十百两兩]{1,5}\s*[、.．:：\s]\s*\S|[（(][0-9０-９一二三四五六七八九十百两兩]{1,5}[）)])",
    )
    .unwrap()
});

static HTML_HEADING_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?is)<h[1-4]\b[^>]*>(.*?)</h[1-4]>").unwrap());
static HTML_TAG_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)<[^>]+>").unwrap());

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DetectedChapters {
    pub main_chapters: Option<u32>,
    pub extra_chapters: Option<u32>,
    pub first_main_spine: Option<u32>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BookMetadata {
    pub title: String,
    pub author: String,
    pub language: &'static str,
    pub character_count: Option<u32>,
    pub chapter_count: Option<u32>,
    pub extra_chapter_count: Option<u32>,
    pub first_main_spine: Option<u32>,
}

#[derive(Clone, Debug)]
pub struct HeadingCandidate {
    pub label: String,
    pub depth: usize,
    pub spine: usize,
    pub fragment: Option<String>,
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

pub fn classify_candidates(candidates: &[HeadingCandidate]) -> DetectedChapters {
    if candidates.is_empty() {
        return DetectedChapters::default();
    }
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

    // Tier 1: Explicit chapter markers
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

    // Tier 2: Numbered chapter headings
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

    // Tier 3: Leaf TOC entries excluding front/back matter, volume dividers, and extras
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

fn scan_spine_explicit_headings(epub: &Epub) -> DetectedChapters {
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

/// Public entry point to classify already-extracted TOC items (used by desktop & Android tests).
pub fn classify_toc_entries(entries: &[crate::epub::TocEntry]) -> DetectedChapters {
    let candidates: Vec<HeadingCandidate> = entries
        .iter()
        .map(|t| HeadingCandidate {
            label: normalize_label(&t.label),
            depth: t.depth,
            spine: t.spine,
            fragment: t.fragment.clone(),
        })
        .collect();
    classify_candidates(&candidates)
}

/// Detect main and extra chapter counts from an opened EPUB/TXT using chapter
/// heading patterns (`第一章`, `第1章`, `Chapter 1`, `1화`, `番外`, etc.).
pub fn detect_chapters(epub: &Epub) -> DetectedChapters {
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

    if toc_candidates
        .iter()
        .any(|c| is_explicit_main_label(&c.label))
    {
        return classify_candidates(&toc_candidates);
    }

    let from_spine = scan_spine_explicit_headings(epub);
    if from_spine.main_chapters.is_some() {
        return from_spine;
    }

    let from_toc = classify_candidates(&toc_candidates);
    if from_toc.main_chapters.is_some() || from_toc.extra_chapters.is_some() {
        return from_toc;
    }

    from_spine
}

/// Suggest a LastingTales written language code (`"zh-Hans"`, `"zh-Hant"`, `"ko"`, `"ja"`, `"en"`,
/// `"de"`, `"fr"`) from an EPUB's `<dc:language>`, detected [`crate::lang::Lang`], and optional
/// analysis script variant.
pub fn guess_suggestion_language(
    epub_lang: Option<&str>,
    lang: crate::lang::Lang,
    script_variant: Option<&str>,
    epub_traditional: bool,
) -> &'static str {
    use crate::lang::Lang;
    match lang {
        Lang::Ko => return "ko",
        Lang::Ja => return "ja",
        Lang::En => return "en",
        Lang::De => return "de",
        Lang::Fr => return "fr",
        Lang::Es => return "es",
        Lang::Id => return "id",
        Lang::Zh => {}
    }
    if let Some(v) = script_variant {
        if v.eq_ignore_ascii_case("traditional") {
            return "zh-Hant";
        }
        if v.eq_ignore_ascii_case("simplified") {
            return "zh-Hans";
        }
    }
    if let Some(code) = epub_lang {
        let lower = code.to_ascii_lowercase();
        if lower.starts_with("ko") {
            return "ko";
        }
        if lower.starts_with("ja") {
            return "ja";
        }
        if lower.starts_with("en") {
            return "en";
        }
        if lower.starts_with("de") {
            return "de";
        }
        if lower.starts_with("fr") {
            return "fr";
        }
        if lower.starts_with("es") {
            return "es";
        }
        if lower.contains("hant") || lower.contains("tw") || lower.contains("hk") {
            return "zh-Hant";
        }
    }
    if epub_traditional {
        return "zh-Hant";
    }
    "zh-Hans"
}

/// Extract suggestion prefill metadata directly from an opened [`Epub`].
pub fn read_book_metadata_from_epub(
    epub: &Epub,
    title_override: Option<&str>,
    script_variant: Option<&str>,
    analyzed_chars: Option<u32>,
    analyzed_sections: Option<u32>,
) -> BookMetadata {
    let title = title_override
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| epub.title.trim().to_owned());
    let author = epub.author.trim().to_owned();
    let detected = detect_chapters(epub);
    let main_chapters = detected.main_chapters.or_else(|| {
        if epub.spine.is_empty() {
            None
        } else {
            analyzed_sections
                .filter(|&n| n > 0)
                .or_else(|| u32::try_from(epub.spine.len()).ok())
        }
    });
    let language = guess_suggestion_language(
        epub.language.as_deref(),
        epub.lang,
        script_variant,
        epub.duchinese_course.is_some_and(|(_, trad)| trad),
    );
    BookMetadata {
        title,
        author,
        language,
        character_count: analyzed_chars.filter(|&n| n > 0),
        chapter_count: main_chapters,
        extra_chapter_count: detected.extra_chapters,
        first_main_spine: detected.first_main_spine,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn link_math_backoff_and_language_guess() {
        assert_eq!(retry_backoff_secs(0), 5);
        assert_eq!(retry_backoff_secs(1), 10);
        assert_eq!(retry_backoff_secs(10), 300);
        assert_eq!(chapter_for_spine(0, 1), 1);
        assert_eq!(calibrated_offset(2, 1), -1);
        assert_eq!(format_half_star_rating(7), "3.5");
        assert_eq!(format_half_star_rating(10), "5.0");
        assert_eq!(
            guess_suggestion_language(Some("en-US"), crate::lang::Lang::Zh, None, false),
            "en"
        );
        assert_eq!(
            guess_suggestion_language(Some("zh-TW"), crate::lang::Lang::Zh, None, false),
            "zh-Hant"
        );
        assert_eq!(
            guess_suggestion_language(None, crate::lang::Lang::Ko, None, false),
            "ko"
        );
        assert_eq!(
            guess_suggestion_language(None, crate::lang::Lang::Ja, None, false),
            "ja"
        );
        assert_eq!(
            guess_suggestion_language(None, crate::lang::Lang::De, None, false),
            "de"
        );
        assert_eq!(
            guess_suggestion_language(None, crate::lang::Lang::Fr, None, false),
            "fr"
        );
    }
}

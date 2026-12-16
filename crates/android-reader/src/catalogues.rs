//! UniFFI catalogue adapters for 두루책방 (Duru), Slow Chinese, and DuChinese
//! delegating to [`hanstat_reading_core::catalogues`].

use crate::ReaderError;
use hanstat_reading_core::catalogues::{
    duchinese, duchinese_epub, duru, jjwxc, slow_chinese, slow_chinese_epub,
};
use hanstat_reading_core::extract::{EncodingChoice, LanguageChoice};
use hanstat_reading_core::lastingtales as core_lt;
use scraper::Html;
use std::collections::{HashMap, HashSet};
use std::path::Path;

#[derive(Clone, Debug, uniffi::Record)]
pub struct DuruEditionEntry {
    pub tier: u8,
    pub id: u32,
    pub filename: String,
    pub bytes: u64,
    pub sha256: String,
    pub title: String,
    pub credits: String,
    pub download_url: String,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct SlowChineseEpisodeEntry {
    pub path: String,
    pub title: String,
    pub url: String,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct SlowChineseTranscript {
    pub author: String,
    pub modified: String,
    pub paragraphs: Vec<String>,
    pub audio_url: Option<String>,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct DuChineseChapterInput {
    pub lesson_id: String,
    pub label: String,
    pub crd_json: Vec<u8>,
}

// ---------------------------------------------------------------------------
// 두루책방 (Duru) verified catalogue
// ---------------------------------------------------------------------------

#[uniffi::export]
pub fn duru_catalogue_entries() -> Vec<DuruEditionEntry> {
    duru::EDITIONS
        .iter()
        .map(|e| DuruEditionEntry {
            tier: e.tier,
            id: u32::from(e.id),
            filename: e.file.to_owned(),
            bytes: e.bytes,
            sha256: e.hash.to_owned(),
            title: e.title.to_owned(),
            credits: e.credits.to_owned(),
            download_url: e.download_url(),
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Slow Chinese archive parser, transcript parser & EPUB 3 + SMIL builder
// ---------------------------------------------------------------------------

#[uniffi::export]
pub fn slow_chinese_synced_paths() -> Vec<String> {
    let mut paths: Vec<String> = slow_chinese::TIMINGS.keys().cloned().collect();
    paths.sort();
    paths
}

#[uniffi::export]
pub fn parse_slow_chinese_archive(html_text: String) -> Vec<SlowChineseEpisodeEntry> {
    let doc = Html::parse_document(&html_text);
    slow_chinese::catalogue(&doc)
        .into_iter()
        .map(|ep| SlowChineseEpisodeEntry {
            url: ep.url(),
            path: ep.path,
            title: ep.title,
        })
        .collect()
}

#[uniffi::export]
pub fn parse_slow_chinese_transcript(
    html_text: String,
) -> Result<SlowChineseTranscript, ReaderError> {
    let doc = Html::parse_document(&html_text);
    let tr = slow_chinese::transcript(&doc).map_err(|detail| ReaderError::Open { detail })?;
    Ok(SlowChineseTranscript {
        author: tr.author,
        modified: tr.modified,
        paragraphs: tr.paragraphs,
        audio_url: tr.audio_url,
    })
}

#[uniffi::export]
#[allow(clippy::too_many_arguments)]
pub fn build_slow_chinese_epub(
    path: String,
    title: String,
    author: String,
    modified: String,
    paragraphs: Vec<String>,
    audio_url: Option<String>,
    audio_bytes: Option<Vec<u8>>,
    dest_path: String,
) -> Result<bool, ReaderError> {
    let episode = slow_chinese::Episode { path, title };
    let transcript = slow_chinese::Transcript {
        author,
        modified,
        paragraphs,
        audio_url,
    };
    let timing = audio_bytes.as_deref().and_then(|bytes| {
        slow_chinese::TIMINGS
            .get(&episode.path)
            .filter(|t| t.verified(&transcript.paragraphs, bytes))
    });
    let recording = audio_bytes
        .as_deref()
        .map(|bytes| (bytes, timing.map_or(0, |t| t.audio_duration_ms)));
    let bytes =
        slow_chinese_epub::build(&episode, &transcript, recording, timing).map_err(|e| {
            ReaderError::Open {
                detail: format!("Failed building Slow Chinese EPUB: {e}"),
            }
        })?;
    std::fs::write(&dest_path, bytes).map_err(|e| ReaderError::Open {
        detail: format!("Could not write Slow Chinese EPUB: {e}"),
    })?;
    Ok(timing.is_some())
}

// ---------------------------------------------------------------------------
// DuChinese `.crd` parser & EPUB 3 builder
// ---------------------------------------------------------------------------

#[uniffi::export]
pub fn epub_duchinese_key(path: String) -> Option<String> {
    let (course_id, traditional) =
        hanstat_reading_core::epub::duchinese_urn_of_epub(std::path::Path::new(&path))?;
    let script = if traditional { "trad" } else { "simp" };
    Some(format!("duchinese:{course_id}:{script}"))
}

#[uniffi::export]
#[allow(clippy::too_many_arguments)]
pub fn build_duchinese_epub(
    course_id: u64,
    title: String,
    description: String,
    source_url: String,
    traditional: bool,
    translations: bool,
    modified: String,
    cover_bytes: Option<Vec<u8>>,
    chapters: Vec<DuChineseChapterInput>,
    dest_path: String,
) -> Result<u32, ReaderError> {
    if chapters.is_empty() {
        return Err(ReaderError::Open {
            detail: "No DuChinese chapters provided.".to_owned(),
        });
    }
    let mut parsed: Vec<(String, String, duchinese::Text)> = Vec::with_capacity(chapters.len());
    for ch in chapters {
        let crd =
            duchinese::Crd::parse(&ch.crd_json).map_err(|detail| ReaderError::Open { detail })?;
        let text = duchinese::text(&crd, traditional);
        if text.paragraphs.is_empty() {
            continue;
        }
        parsed.push((ch.lesson_id, ch.label, text));
    }
    if parsed.is_empty() {
        return Err(ReaderError::Open {
            detail: "None of the selected DuChinese chapters contained readable text.".to_owned(),
        });
    }
    let book = duchinese_epub::Book {
        course: course_id,
        title: &title,
        description: &description,
        source: &source_url,
        traditional,
        translations,
        modified: &modified,
        cover: cover_bytes.as_deref(),
        chapters: parsed
            .iter()
            .map(|(lesson, label, text)| duchinese_epub::Chapter {
                lesson,
                label: label.clone(),
                text,
            })
            .collect(),
    };
    let bytes = duchinese_epub::build(&book).map_err(|detail| ReaderError::Open { detail })?;
    std::fs::write(&dest_path, bytes).map_err(|e| ReaderError::Open {
        detail: format!("Could not write DuChinese EPUB: {e}"),
    })?;
    Ok(parsed.len() as u32)
}

// ---------------------------------------------------------------------------
// DuChinese published catalogue, article HTML, CSRF, cookies & Duru verify
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, uniffi::Record)]
pub struct DuChineseCourseRecord {
    pub id: u64,
    pub title: String,
    pub description: String,
    pub group: String,
    pub levels: Vec<String>,
    pub lesson_count: u32,
    pub placeholder_count: u32,
    pub lessons_url: String,
    pub large_image_url: Option<String>,
    pub medium_image_url: Option<String>,
    pub release_at: Option<String>,
    pub article_lesson_id: Option<String>,
    pub article_free: bool,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct DuChineseCatalogueResult {
    pub fetched: u64,
    pub courses: Vec<DuChineseCourseRecord>,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct DuChineseLessonRecord {
    pub id: String,
    pub title: String,
    pub course_position: Option<u32>,
    pub free: bool,
    pub crd_url: Option<String>,
    pub audio_url: Option<String>,
    pub release_at: Option<String>,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct CookiePair {
    pub name: String,
    pub value: String,
}

#[uniffi::export]
pub fn duchinese_parse_published_catalogue(
    json_text: String,
) -> Result<DuChineseCatalogueResult, ReaderError> {
    let (fetched, courses) = duchinese::parse_published_catalogue(json_text.as_bytes())
        .map_err(|detail| ReaderError::Open { detail })?;
    Ok(DuChineseCatalogueResult {
        fetched,
        courses: courses
            .into_iter()
            .map(|c| DuChineseCourseRecord {
                id: c.id,
                title: c.title,
                description: c.description,
                group: c.group,
                levels: c.levels,
                lesson_count: c.lesson_count,
                placeholder_count: c.placeholder_count,
                lessons_url: c.lessons_url,
                large_image_url: c.large_image_url,
                medium_image_url: c.medium_image_url,
                release_at: c.release_at,
                article_lesson_id: c.article.as_ref().map(|a| a.lesson_id.clone()),
                article_free: c.article.as_ref().is_some_and(|a| a.free),
            })
            .collect(),
    })
}

#[uniffi::export]
pub fn duchinese_parse_article_lesson(
    html: String,
    expected_id: String,
) -> Result<DuChineseLessonRecord, ReaderError> {
    let l = duchinese::parse_article_lesson_html(&html, &expected_id)
        .map_err(|detail| ReaderError::Open { detail })?;
    Ok(DuChineseLessonRecord {
        id: l.id,
        title: l.title,
        course_position: l.course_position,
        free: l.free,
        crd_url: l.crd_url,
        audio_url: l.audio_url,
        release_at: l.release_at,
    })
}

#[uniffi::export]
pub fn duchinese_extract_csrf_token(html: String) -> Option<String> {
    duchinese::extract_csrf_token(&html)
}

#[uniffi::export]
pub fn duchinese_parse_pasted_cookies(raw: String) -> Vec<CookiePair> {
    duchinese::parse_pasted_cookies(&raw)
        .into_iter()
        .map(|(name, value)| CookiePair { name, value })
        .collect()
}

#[uniffi::export]
pub fn duchinese_resolve_url(url: String) -> Result<String, ReaderError> {
    duchinese::resolve_du_url(&url).map_err(|detail| ReaderError::Open { detail })
}

#[uniffi::export]
pub fn duchinese_epub_chapter_label(index_zero_based: u32, title: String) -> String {
    duchinese::epub_chapter_label(index_zero_based as usize, &title)
}

#[uniffi::export]
pub fn duchinese_epub_modified(release_ats: Vec<Option<String>>) -> String {
    duchinese::epub_modified(release_ats.iter().map(|s| s.as_deref())).to_owned()
}

#[uniffi::export]
pub fn slow_chinese_archive_url() -> String {
    slow_chinese::ARCHIVE.to_owned()
}

#[uniffi::export]
pub fn duru_verify_file(path: String, expected_bytes: u64, expected_sha256: String) -> bool {
    hanstat_reading_core::models::sha256_file(Path::new(&path))
        .is_ok_and(|(sha, len)| len == expected_bytes && sha.eq_ignore_ascii_case(&expected_sha256))
}

// ---------------------------------------------------------------------------
// JJWXC (晋江文学城) parser, TTF glyf decoder & deterministic EPUB 3 builder
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, uniffi::Record)]
pub struct JjwxcChapterRecord {
    pub number: u32,
    pub name: String,
    pub summary: String,
    pub words: u32,
    pub vip: bool,
    pub available: bool,
    pub ordinal: u32,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct JjwxcNovelRecord {
    pub id: String,
    pub title: String,
    pub author: String,
    pub cover_url: Option<String>,
    pub tagline: String,
    pub intro: Vec<String>,
    pub tags: Vec<String>,
    pub status: String,
    pub chapters: Vec<JjwxcChapterRecord>,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct JjwxcEpubChapterInput {
    pub info: JjwxcChapterRecord,
    pub paragraphs: Vec<String>,
    pub note: Vec<String>,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct JjwxcFontExactDecode {
    pub mapped_keys: Vec<u32>,
    pub mapped_values: Vec<u32>,
    pub missing_pua: Vec<u32>,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct JjwxcHeadingRecord {
    pub label: Option<String>,
    pub title: String,
    pub subtitle: Option<String>,
    pub toc_label: String,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct JjwxcCleanChapterResult {
    pub lines: Vec<String>,
    pub note: Vec<String>,
}

#[uniffi::export]
pub fn jjwxc_vip_probe_script() -> String {
    jjwxc::VIP_PROBE_JS.to_owned()
}

#[uniffi::export]
pub fn jjwxc_parse_novel_id(input: String) -> Option<String> {
    jjwxc::parse_novel_id(&input)
}

#[uniffi::export]
pub fn jjwxc_parse_novel(id: String, html: String) -> Result<JjwxcNovelRecord, ReaderError> {
    let n = jjwxc::parse_novel(&id, &html).map_err(|detail| ReaderError::Open { detail })?;
    Ok(JjwxcNovelRecord {
        id: n.id,
        title: n.title,
        author: n.author,
        cover_url: n.cover_url,
        tagline: n.tagline,
        intro: n.intro,
        tags: n.tags,
        status: n.status,
        chapters: n
            .chapters
            .into_iter()
            .map(|c| JjwxcChapterRecord {
                number: c.number,
                name: c.name,
                summary: c.summary,
                words: c.words,
                vip: c.vip,
                available: c.available,
                ordinal: c.ordinal,
            })
            .collect(),
    })
}

#[uniffi::export]
pub fn jjwxc_decode_font_exact(
    ttf_bytes: Vec<u8>,
    needed_codepoints: Vec<u32>,
) -> Result<JjwxcFontExactDecode, ReaderError> {
    let needed: HashSet<char> = needed_codepoints
        .into_iter()
        .filter_map(char::from_u32)
        .collect();
    let (map, missing) = jjwxc::decode_exact_from_ttf(&ttf_bytes, &needed)
        .map_err(|detail| ReaderError::Open { detail })?;
    let mut mapped_keys = Vec::with_capacity(map.len());
    let mut mapped_values = Vec::with_capacity(map.len());
    for (k, v) in map {
        mapped_keys.push(k as u32);
        mapped_values.push(v as u32);
    }
    Ok(JjwxcFontExactDecode {
        mapped_keys,
        mapped_values,
        missing_pua: missing.into_iter().map(|c| c as u32).collect(),
    })
}

#[uniffi::export]
pub fn jjwxc_decode_text(raw: String, keys: Vec<u32>, values: Vec<u32>) -> String {
    let map: HashMap<char, char> = keys
        .into_iter()
        .zip(values)
        .filter_map(|(k, v)| Some((char::from_u32(k)?, char::from_u32(v)?)))
        .collect();
    jjwxc::decode_text(&raw, &map)
}

#[uniffi::export]
pub fn jjwxc_uncensor(line: String) -> String {
    jjwxc::uncensor(&line)
}

#[uniffi::export]
pub fn jjwxc_tidy_line(line: String) -> String {
    jjwxc::tidy_line(&line)
}

#[uniffi::export]
pub fn jjwxc_note_html(page: String) -> String {
    jjwxc::note_html(&page)
}

#[uniffi::export]
pub fn jjwxc_split_note(lines: Vec<String>, note: Vec<String>) -> JjwxcCleanChapterResult {
    let t = jjwxc::split_note(lines, note);
    JjwxcCleanChapterResult {
        lines: t.lines,
        note: t.note,
    }
}

#[uniffi::export]
pub fn jjwxc_html_lines(html: String) -> Vec<String> {
    jjwxc::html_lines(&html)
}

#[uniffi::export]
pub fn jjwxc_plain_text(html: String) -> String {
    jjwxc::plain_text(&html)
}

#[uniffi::export]
pub fn jjwxc_banner(line: String) -> Option<String> {
    jjwxc::banner(&line)
}

#[uniffi::export]
pub fn jjwxc_is_extra(name: String) -> bool {
    jjwxc::is_extra(&name)
}

#[uniffi::export]
pub fn jjwxc_chinese_numeral(n: u32) -> String {
    jjwxc::chinese_numeral(n)
}

#[uniffi::export]
pub fn jjwxc_heading(info: JjwxcChapterRecord) -> JjwxcHeadingRecord {
    let ci = jjwxc::ChapterInfo {
        number: info.number,
        name: info.name,
        summary: info.summary,
        words: info.words,
        vip: info.vip,
        available: info.available,
        ordinal: info.ordinal,
    };
    let h = jjwxc::Heading::of(&ci);
    let toc_label = h.toc_label();
    JjwxcHeadingRecord {
        label: h.label,
        title: h.title,
        subtitle: h.subtitle,
        toc_label,
    }
}

#[uniffi::export]
pub fn jjwxc_build_epub(
    novel: JjwxcNovelRecord,
    cover: Option<Vec<u8>>,
    chapters: Vec<JjwxcEpubChapterInput>,
    modified_secs: i64,
    dest_path: String,
) -> Result<Vec<String>, ReaderError> {
    let core_novel = jjwxc::Novel {
        id: novel.id,
        title: novel.title,
        author: novel.author,
        cover_url: novel.cover_url,
        tagline: novel.tagline,
        intro: novel.intro,
        tags: novel.tags,
        status: novel.status,
        chapters: novel
            .chapters
            .into_iter()
            .map(|c| jjwxc::ChapterInfo {
                number: c.number,
                name: c.name,
                summary: c.summary,
                words: c.words,
                vip: c.vip,
                available: c.available,
                ordinal: c.ordinal,
            })
            .collect(),
    };
    let owned: Vec<(jjwxc::ChapterInfo, Vec<String>, Vec<String>)> = chapters
        .into_iter()
        .map(|ch| {
            (
                jjwxc::ChapterInfo {
                    number: ch.info.number,
                    name: ch.info.name,
                    summary: ch.info.summary,
                    words: ch.info.words,
                    vip: ch.info.vip,
                    available: ch.info.available,
                    ordinal: ch.info.ordinal,
                },
                ch.paragraphs,
                ch.note,
            )
        })
        .collect();
    let mut borrowed: Vec<jjwxc::Chapter<'_>> = owned
        .iter()
        .map(|(info, paragraphs, note)| jjwxc::Chapter {
            info,
            paragraphs,
            note,
        })
        .collect();
    let built = jjwxc::write_epub(&core_novel, cover.as_deref(), &mut borrowed, modified_secs)
        .map_err(|detail| ReaderError::Open { detail })?;
    let dest = Path::new(&dest_path);
    if let Some(parent) = dest.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    std::fs::write(dest, built.bytes).map_err(|e| ReaderError::Open {
        detail: format!("Could not write JJWXC EPUB: {e}"),
    })?;
    Ok(built.spine)
}

// ---------------------------------------------------------------------------
// LastingTales chapter-pattern detector, metadata reader & link math
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, uniffi::Record)]
pub struct LtDetectedChaptersRecord {
    pub main_chapters: Option<u32>,
    pub extra_chapters: Option<u32>,
    pub first_main_spine: Option<u32>,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct LtBookMetadataRecord {
    pub title: String,
    pub author: String,
    pub language: String,
    pub character_count: Option<u32>,
    pub chapter_count: Option<u32>,
    pub extra_chapter_count: Option<u32>,
    pub first_main_spine: Option<u32>,
}

#[uniffi::export]
pub fn lt_chapter_for_spine(spine: u32, chapter_offset: i32) -> u32 {
    core_lt::chapter_for_spine(spine, chapter_offset)
}

#[uniffi::export]
pub fn lt_calibrated_offset(spine: u32, chapter: u32) -> i32 {
    core_lt::calibrated_offset(spine, chapter)
}

#[uniffi::export]
pub fn lt_retry_backoff_secs(attempt: u32) -> u64 {
    core_lt::retry_backoff_secs(attempt)
}

#[uniffi::export]
pub fn lt_format_half_star_rating(half_stars: u8) -> String {
    core_lt::format_half_star_rating(half_stars)
}

#[uniffi::export]
pub fn lt_classify_toc_entries(entries: Vec<crate::ContentsEntry>) -> LtDetectedChaptersRecord {
    let core_entries: Vec<hanstat_reading_core::epub::TocEntry> = entries
        .into_iter()
        .map(|e| hanstat_reading_core::epub::TocEntry {
            label: e.label,
            spine: e.spine as usize,
            fragment: e.fragment,
            depth: e.depth as usize,
        })
        .collect();
    let det = core_lt::classify_toc_entries(&core_entries);
    LtDetectedChaptersRecord {
        main_chapters: det.main_chapters,
        extra_chapters: det.extra_chapters,
        first_main_spine: det.first_main_spine,
    }
}

#[uniffi::export]
pub fn lt_detect_epub_chapters(path: String) -> Result<LtDetectedChaptersRecord, ReaderError> {
    let epub = hanstat_reading_core::epub::Epub::open(
        Path::new(&path),
        EncodingChoice::Auto,
        LanguageChoice::Auto,
    )
    .map_err(|detail| ReaderError::Open { detail })?;
    let det = core_lt::detect_chapters(&epub);
    Ok(LtDetectedChaptersRecord {
        main_chapters: det.main_chapters,
        extra_chapters: det.extra_chapters,
        first_main_spine: det.first_main_spine,
    })
}

#[uniffi::export]
pub fn lt_read_book_metadata(
    path: String,
    title_override: Option<String>,
    script_variant: Option<String>,
    analyzed_chars: Option<u32>,
    analyzed_sections: Option<u32>,
) -> Result<LtBookMetadataRecord, ReaderError> {
    let epub = hanstat_reading_core::epub::Epub::open(
        Path::new(&path),
        EncodingChoice::Auto,
        LanguageChoice::Auto,
    )
    .map_err(|detail| ReaderError::Open { detail })?;
    let m = core_lt::read_book_metadata_from_epub(
        &epub,
        title_override.as_deref(),
        script_variant.as_deref(),
        analyzed_chars,
        analyzed_sections,
    );
    Ok(LtBookMetadataRecord {
        title: m.title,
        author: m.author,
        language: m.language.to_owned(),
        character_count: m.character_count,
        chapter_count: m.chapter_count,
        extra_chapter_count: m.extra_chapter_count,
        first_main_spine: m.first_main_spine,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ReaderBook, TextEncoding, TextLanguage};

    #[test]
    fn duru_catalogue_loads_all_verified_editions() {
        let entries = duru_catalogue_entries();
        assert_eq!(entries.len(), 124);
        assert_eq!(entries[0].tier, 1);
        assert_eq!(entries[0].filename, "101_ko-kr.epub");
        assert_eq!(entries[0].sha256.len(), 64);
    }

    #[test]
    fn slow_chinese_parse_and_epub_build_round_trip() {
        let archive_html = format!(
            r#"<div class="post-container"><ul class="posts">
               <li><a href="{}culture/ep1.html">1 咖啡馆</a></li>
               <li><a href="{}culture/other.html">About</a></li>
               </ul></div>"#,
            slow_chinese::SITE,
            slow_chinese::SITE,
        );
        let eps = parse_slow_chinese_archive(archive_html);
        assert_eq!(eps.len(), 1);
        assert_eq!(eps[0].title, "1 咖啡馆");

        let ep_html = r#"<meta name="author" content="Andrew"/>
            <meta property="article:published_time" content="2018-05-01"/>
            <div class="post-container"><h1>1 咖啡馆</h1>
            <iframe src="https://archive.org/embed/slowchinese_201909/ep1.mp3"></iframe>
            <p>今天我们聊聊咖啡馆。</p><p>很多人都喜欢去。</p>
            <div class="post-date">May 2018</div></div>"#;
        let tr = parse_slow_chinese_transcript(ep_html.into()).unwrap();
        assert_eq!(tr.paragraphs.len(), 2);
        assert!(tr.audio_url.unwrap().contains("ep1%2Emp3"));

        let dest = std::env::temp_dir().join(format!("slow-test-{}.epub", std::process::id()));
        build_slow_chinese_epub(
            "culture/ep1.html".into(),
            "1 咖啡馆".into(),
            tr.author,
            tr.modified,
            tr.paragraphs,
            None,
            Some(b"FAKE_MP3".to_vec()),
            dest.to_string_lossy().into_owned(),
        )
        .unwrap();
        let book = ReaderBook::open(
            dest.to_string_lossy().into_owned(),
            TextEncoding::Auto,
            TextLanguage::Auto,
        )
        .unwrap();
        assert_eq!(book.info().title, "1 咖啡馆");
        assert_eq!(book.info().chapter_count, 1);
        let _ = std::fs::remove_file(&dest);
    }

    #[test]
    fn duchinese_crd_and_epub_build_round_trip() {
        let crd = r#"{
            "version": "2",
            "words": [
                {"hanzi": "第一章", "tc_hanzi": "第一章"},
                {"hanzi": "\n"},
                {"hanzi": "渡口", "tc_hanzi": "渡口"},
                {"hanzi": "起雾", "tc_hanzi": "起霧"},
                {"hanzi": "了。", "tc_hanzi": "了。"}
            ],
            "sentence_indices": [2],
            "sentence_translations": ["Chapter 1", "Fog rose at the ferry."]
        }"#
        .as_bytes();
        let dest = std::env::temp_dir().join(format!("du-test-{}.epub", std::process::id()));
        let count = build_duchinese_epub(
            42,
            "雾渡".into(),
            "A ferry story".into(),
            "https://duchinese.net/lessons/courses/42".into(),
            true,
            true,
            "2026-12-07".into(),
            None,
            vec![DuChineseChapterInput {
                lesson_id: "1001".into(),
                label: "第一章".into(),
                crd_json: crd.to_vec(),
            }],
            dest.to_string_lossy().into_owned(),
        )
        .unwrap();
        assert_eq!(count, 1);
        let book = ReaderBook::open(
            dest.to_string_lossy().into_owned(),
            TextEncoding::Auto,
            TextLanguage::Auto,
        )
        .unwrap();
        assert!(book.info().traditional);
        let ch = book.chapter(0).unwrap();
        assert!(ch.text.contains("起霧"));
        assert!(ch.text.contains("Fog rose at the ferry."));
        assert_eq!(
            epub_duchinese_key(dest.to_string_lossy().into_owned()).as_deref(),
            Some("duchinese:42:trad")
        );
        let _ = std::fs::remove_file(&dest);
    }

    #[test]
    fn duchinese_crd_accepts_numeric_fields() {
        // The live site sends `"version":2` (a number) after the words.
        let crd = r#"{"words":[{"hanzi":2000,"tc_hanzi":2000},{"hanzi":"年","tc_hanzi":"年"}],
            "sentence_indices":[],"sentence_translations":[null],"version":2}"#
            .as_bytes();
        let parsed = duchinese::Crd::parse(crd).unwrap();
        let text = duchinese::text(&parsed, true);
        assert!(text.paragraphs.iter().any(|p| p.text.contains("2000年")));
        assert!(duchinese::Crd::parse(br#"{"version":3,"words":[{"hanzi":"x"}]}"#).is_err());
    }

    #[test]
    fn slow_chinese_synced_paths_is_non_empty() {
        let paths = slow_chinese_synced_paths();
        assert!(!paths.is_empty());
        assert!(paths.iter().all(|p| p.ends_with(".html")));
    }
}

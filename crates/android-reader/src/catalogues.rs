//! UniFFI catalogue adapters for 두루책방 (Duru), Slow Chinese, and DuChinese
//! delegating to [`hanstat_media::catalogues`].

use crate::ReaderError;
use crate::vocab::VocabMatcher;
use hanstat_media::catalogues::{
    duchinese, duchinese_epub, duru, gongzicp, jjwxc, myrics, slow_chinese, slow_chinese_epub,
};
use hanstat_reading_core::extract::{EncodingChoice, LanguageChoice};
use hanstat_reading_core::lang::Lang;
use hanstat_reading_core::lastingtales as core_lt;
use scraper::Html;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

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

#[derive(Clone, Debug, uniffi::Record)]
pub struct DuChineseCoverageEstimate {
    pub coverage_pct: f32,
    pub total_chars: u64,
    pub unknown_unique_words: u64,
}

#[uniffi::export]
pub fn duchinese_crd_hash(url: String) -> String {
    duchinese::crd_hash(&url).to_owned()
}

/// Deterministic digest of Chinese vocabulary knowledge, segmentation settings,
/// and script selection for caching DuChinese fit estimates.
#[uniffi::export]
pub fn duchinese_estimate_inputs_key(matcher: Arc<VocabMatcher>, traditional: bool) -> String {
    let k = matcher.table(Lang::Zh);
    let mut h = Sha256::new();
    h.update([
        u8::from(k.fold),
        u8::from(matcher.skip_hapax),
        u8::from(!k.fold && traditional),
    ]);
    let seg_label = crate::analysis::current_kind().label();
    h.update((seg_label.len() as u64).to_le_bytes());
    h.update(seg_label.as_bytes());
    let seg_digest = matcher.segmentation_digest();
    h.update((seg_digest.len() as u64).to_le_bytes());
    h.update(seg_digest.as_bytes());
    let mut words: Vec<(&String, u8)> = k.words.iter().map(|(w, s)| (w, *s as u8)).collect();
    words.sort_unstable_by(|a, b| a.0.cmp(b.0));
    h.update((words.len() as u64).to_le_bytes());
    for (w, s) in words {
        h.update((w.len() as u64).to_le_bytes());
        h.update(w.as_bytes());
        h.update([s]);
    }
    let mut chars: Vec<(char, u8)> = k.chars.iter().map(|(&c, &s)| (c, s as u8)).collect();
    chars.sort_unstable_by_key(|(c, _)| *c);
    h.update((chars.len() as u64).to_le_bytes());
    for (c, s) in chars {
        h.update((c as u32).to_le_bytes());
        h.update([s]);
    }
    h.finalize()[..12]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Estimate Chinese vocabulary coverage for a single DuChinese `.crd` chapter/article
/// using the same segmentation, name exclusion, and `skip_hapax` rules as Book Analysis.
#[uniffi::export]
pub fn estimate_duchinese_crd_coverage(
    crd_json: Vec<u8>,
    traditional: bool,
    matcher: Arc<VocabMatcher>,
) -> Result<DuChineseCoverageEstimate, ReaderError> {
    let crd = duchinese::Crd::parse(&crd_json).map_err(|detail| ReaderError::Open { detail })?;
    let text = duchinese::text(&crd, traditional);
    let mut paragraphs: Vec<String> = text.heading.into_iter().collect();
    paragraphs.extend(text.paragraphs.into_iter().map(|p| p.text));
    if paragraphs.is_empty() {
        return Err(ReaderError::Open {
            detail: "DuChinese chapter contains no readable Chinese text.".to_owned(),
        });
    }
    let book = hanstat_reading_core::extract::Book {
        title: None,
        format: "EPUB",
        lang: Lang::Zh,
        locale: None,
        sections: vec![hanstat_reading_core::extract::Section {
            label: "1".into(),
            href: None,
            kind: hanstat_reading_core::extract::SectionKind::Body,
            paragraphs,
        }],
        notes: Vec::new(),
        cover: None,
    };
    let (tr, si) = hanstat_analysis::analyze::detect_variant(&book);
    let variant = hanstat_reading_core::script::classify(tr, si);
    let kind = crate::analysis::current_kind();
    let never = AtomicBool::new(false);
    let (stats, auto_names) = hanstat_analysis::analyze::analyze_chinese(
        &book,
        kind,
        variant,
        matcher.user_names(Lang::Zh),
        &matcher.seg_known_zh,
        &|_, _| {},
        &never,
    )
    .map_err(|detail| ReaderError::Open { detail })?;

    let Some(st) = stats.into_iter().next() else {
        return Err(ReaderError::Open {
            detail: "DuChinese chapter produced no analysis statistics.".to_owned(),
        });
    };
    let han_total = st.class_counts[0];
    let mut word_freq: Vec<(String, u32)> = st.words.into_iter().collect();
    word_freq.sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

    let mut known_names: HashSet<String> = matcher.user_names(Lang::Zh).iter().cloned().collect();
    known_names.extend(auto_names.iter().cloned());
    let unglued: HashMap<String, u32> = st.unglued.into_iter().collect();
    let opts = hanstat_analysis::discover::Options::new(han_total, unglued);
    let discovered =
        hanstat_analysis::discover::discover(&book, &[true], &word_freq, &known_names, &opts);
    let mut book_names: Vec<String> = auto_names;
    book_names.extend(
        discovered
            .into_iter()
            .filter(|c| c.recommended)
            .map(|c| c.word),
    );
    let names = matcher.book_names(book_names.iter().map(String::as_str), Lang::Zh);

    let mut counted_total = 0u64;
    let mut known_occ = 0u64;
    let mut unknown_unique = 0u64;
    for (w, count) in word_freq {
        let status = matcher.status_of(&w, Lang::Zh);
        let is_name = !status.is_known() && names.marks(&w);
        let counted = (!matcher.skip_hapax || count > 1) && !is_name;
        if counted {
            counted_total += u64::from(count);
            if status.is_known() {
                known_occ += u64::from(count);
            } else {
                unknown_unique += 1;
            }
        }
    }
    let coverage_pct = if counted_total > 0 {
        ((known_occ as f64 / counted_total as f64) * 100.0) as f32
    } else {
        100.0
    };
    Ok(DuChineseCoverageEstimate {
        coverage_pct,
        total_chars: han_total,
        unknown_unique_words: unknown_unique,
    })
}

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
    hanstat_media::models::sha256_file(Path::new(&path))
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
pub fn jjwxc_uncensor(line: String) -> String {
    jjwxc::uncensor(&line)
}

#[uniffi::export]
pub fn jjwxc_note_html(page: String) -> String {
    jjwxc::note_html(&page)
}

/// A chapter's text and note from its HTML. An empty line is a blank line the
/// author left. `keys` and `values`: the font's code points and what they show.
#[uniffi::export]
pub fn jjwxc_clean_chapter(
    story_html: String,
    note_html: String,
    keys: Vec<u32>,
    values: Vec<u32>,
) -> Result<JjwxcCleanChapterResult, ReaderError> {
    let t = jjwxc::clean_chapter_html(&story_html, &note_html, &glyph_map(keys, values))
        .map_err(|detail| ReaderError::Open { detail })?;
    Ok(JjwxcCleanChapterResult {
        lines: t.lines,
        note: t.note,
    })
}

fn glyph_map(keys: Vec<u32>, values: Vec<u32>) -> HashMap<char, char> {
    keys.into_iter()
        .zip(values)
        .filter_map(|(k, v)| Some((char::from_u32(k)?, char::from_u32(v)?)))
        .collect()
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

impl From<JjwxcChapterRecord> for jjwxc::ChapterInfo {
    fn from(info: JjwxcChapterRecord) -> Self {
        Self {
            number: info.number,
            name: info.name,
            summary: info.summary,
            words: info.words,
            vip: info.vip,
            available: info.available,
            ordinal: info.ordinal,
        }
    }
}

/// See [`jjwxc::text_moves`]: from `from` on, up to the next, the text of a
/// chapter fetched again is `by` characters further on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Record)]
pub struct JjwxcTextMove {
    pub from: u32,
    pub by: i32,
}

/// `old` and `new`: the chapter as it was and is, with the note shown with it.
#[uniffi::export]
pub fn jjwxc_text_moves(
    old: JjwxcEpubChapterInput,
    new: JjwxcEpubChapterInput,
) -> Vec<JjwxcTextMove> {
    let moves = jjwxc::text_moves(
        &new.info.into(),
        (&old.paragraphs, &old.note),
        (&new.paragraphs, &new.note),
    );
    moves
        .into_iter()
        .map(|(from, by)| JjwxcTextMove { from, by })
        .collect()
}

/// The start and the end of a passage after `moves`; a place is one with both
/// the same.
#[uniffi::export]
pub fn jjwxc_moved(moves: Vec<JjwxcTextMove>, start: u32, end: u32) -> Vec<u32> {
    let moves: Vec<_> = moves.into_iter().map(|m| (m.from, m.by)).collect();
    vec![
        jjwxc::moved(&moves, start),
        jjwxc::moved_end(&moves, start, end),
    ]
}

#[uniffi::export]
pub fn jjwxc_heading(info: JjwxcChapterRecord) -> JjwxcHeadingRecord {
    let h = jjwxc::Heading::of(&info.into());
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
        chapters: novel.chapters.into_iter().map(Into::into).collect(),
    };
    let owned: Vec<(jjwxc::ChapterInfo, Vec<String>, Vec<String>)> = chapters
        .into_iter()
        .map(|ch| (jjwxc::ChapterInfo::from(ch.info), ch.paragraphs, ch.note))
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
// Gongzicp (长佩文学) JSON parser, AES-128-CBC decryptor & EPUB 3 builder
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, uniffi::Record)]
pub struct GongzicpChapterRecord {
    pub cid: u64,
    pub order: u32,
    pub ordinal: u32,
    pub name: String,
    pub volume: String,
    pub words: u32,
    pub vip: bool,
    pub owned: bool,
    pub available: bool,
    pub app_only: bool,
    pub price: u32,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct GongzicpNovelMetaRecord {
    pub id: String,
    pub title: String,
    pub author: String,
    pub cover_url: Option<String>,
    pub tagline: String,
    pub intro: Vec<String>,
    pub tags: Vec<String>,
    pub status: String,
    pub page_view_status: bool,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct GongzicpNovelRecord {
    pub id: String,
    pub title: String,
    pub author: String,
    pub cover_url: Option<String>,
    pub tagline: String,
    pub intro: Vec<String>,
    pub tags: Vec<String>,
    pub status: String,
    pub page_view_status: bool,
    pub chapters: Vec<GongzicpChapterRecord>,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct GongzicpEpubChapterInput {
    pub info: GongzicpChapterRecord,
    pub paragraphs: Vec<String>,
    pub note: Vec<String>,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct GongzicpChapterParsed {
    /// One of `"ok"`, `"unbought"`, `"need_sign_in"`, `"captcha"`, `"failed"`.
    pub kind: String,
    pub lines: Vec<String>,
    pub note: Vec<String>,
    pub check: u32,
    pub error: String,
}

impl From<gongzicp::ChapterInfo> for GongzicpChapterRecord {
    fn from(c: gongzicp::ChapterInfo) -> Self {
        Self {
            cid: c.cid,
            order: c.order,
            ordinal: c.ordinal,
            name: c.name,
            volume: c.volume,
            words: c.words,
            vip: c.vip,
            owned: c.owned,
            available: c.available,
            app_only: c.app_only,
            price: c.price,
        }
    }
}

impl From<GongzicpChapterRecord> for gongzicp::ChapterInfo {
    fn from(c: GongzicpChapterRecord) -> Self {
        Self {
            cid: c.cid,
            order: c.order,
            ordinal: c.ordinal,
            name: c.name,
            volume: c.volume,
            words: c.words,
            vip: c.vip,
            owned: c.owned,
            available: c.available,
            app_only: c.app_only,
            price: c.price,
        }
    }
}

#[uniffi::export]
pub fn gongzicp_parse_novel_id(input: String) -> Option<String> {
    gongzicp::parse_novel_id(&input)
}

#[uniffi::export]
pub fn gongzicp_parse_user_info(json: String) -> Result<Option<String>, ReaderError> {
    gongzicp::parse_user_info(&json).map_err(|detail| ReaderError::Open { detail })
}

#[uniffi::export]
pub fn gongzicp_parse_novel_info(
    id: String,
    json: String,
) -> Result<GongzicpNovelMetaRecord, ReaderError> {
    let m =
        gongzicp::parse_novel_info(&id, &json).map_err(|detail| ReaderError::Open { detail })?;
    Ok(GongzicpNovelMetaRecord {
        id: m.id,
        title: m.title,
        author: m.author,
        cover_url: m.cover_url,
        tagline: m.tagline,
        intro: m.intro,
        tags: m.tags,
        status: m.status,
        page_view_status: m.page_view_status,
    })
}

#[uniffi::export]
pub fn gongzicp_parse_chapter_list(
    json: String,
    page_view_status: bool,
) -> Result<Vec<GongzicpChapterRecord>, ReaderError> {
    let list = gongzicp::parse_chapter_list(&json, page_view_status)
        .map_err(|detail| ReaderError::Open { detail })?;
    Ok(list.into_iter().map(Into::into).collect())
}

#[uniffi::export]
pub fn gongzicp_parse_chapter_info(json: String) -> GongzicpChapterParsed {
    match gongzicp::parse_chapter_info(&json) {
        gongzicp::ChapterResponse::Ok(t) => GongzicpChapterParsed {
            kind: "ok".into(),
            lines: t.lines,
            note: t.note,
            check: 1,
            error: String::new(),
        },
        gongzicp::ChapterResponse::Unbought => GongzicpChapterParsed {
            kind: "unbought".into(),
            lines: Vec::new(),
            note: Vec::new(),
            check: 1,
            error: String::new(),
        },
        gongzicp::ChapterResponse::NeedSignIn => GongzicpChapterParsed {
            kind: "need_sign_in".into(),
            lines: Vec::new(),
            note: Vec::new(),
            check: 1,
            error: String::new(),
        },
        gongzicp::ChapterResponse::CaptchaRequired { check } => GongzicpChapterParsed {
            kind: "captcha".into(),
            lines: Vec::new(),
            note: Vec::new(),
            check,
            error: String::new(),
        },
        gongzicp::ChapterResponse::Failed(error) => GongzicpChapterParsed {
            kind: "failed".into(),
            lines: Vec::new(),
            note: Vec::new(),
            check: 1,
            error,
        },
    }
}

#[uniffi::export]
pub fn gongzicp_heading(info: GongzicpChapterRecord) -> JjwxcHeadingRecord {
    let h = gongzicp::heading_of(&info.into());
    let toc_label = h.toc_label();
    JjwxcHeadingRecord {
        label: h.label,
        title: h.title,
        subtitle: h.subtitle,
        toc_label,
    }
}

#[uniffi::export]
pub fn gongzicp_file_name(title: String, id: String) -> String {
    gongzicp::file_name(&title, &id)
}

#[uniffi::export]
pub fn gongzicp_auth_probe_script() -> String {
    gongzicp::AUTH_PROBE_JS.to_owned()
}

#[uniffi::export]
pub fn gongzicp_captcha_probe_script() -> String {
    gongzicp::CAPTCHA_PROBE_JS.to_owned()
}

#[uniffi::export]
pub fn gongzicp_start_api_fetch_script(req_id: u64, path_and_query: String) -> String {
    gongzicp::start_api_fetch_js(req_id, &path_and_query)
}

#[uniffi::export]
pub fn gongzicp_poll_api_fetch_script() -> String {
    gongzicp::POLL_API_FETCH_JS.to_owned()
}

#[uniffi::export]
pub fn gongzicp_build_epub(
    novel: GongzicpNovelRecord,
    cover: Option<Vec<u8>>,
    chapters: Vec<GongzicpEpubChapterInput>,
    modified_secs: i64,
    dest_path: String,
) -> Result<Vec<String>, ReaderError> {
    let core_novel = gongzicp::Novel {
        id: novel.id,
        title: novel.title,
        author: novel.author,
        cover_url: novel.cover_url,
        tagline: novel.tagline,
        intro: novel.intro,
        tags: novel.tags,
        status: novel.status,
        page_view_status: novel.page_view_status,
        chapters: novel.chapters.into_iter().map(Into::into).collect(),
    };
    let owned: Vec<(gongzicp::ChapterInfo, Vec<String>, Vec<String>)> = chapters
        .into_iter()
        .map(|ch| (gongzicp::ChapterInfo::from(ch.info), ch.paragraphs, ch.note))
        .collect();
    let borrowed: Vec<gongzicp::Chapter<'_>> = owned
        .iter()
        .map(|(info, paragraphs, note)| gongzicp::Chapter {
            info,
            paragraphs,
            note,
        })
        .collect();
    let built = gongzicp::write_epub(&core_novel, cover.as_deref(), &borrowed, modified_secs)
        .map_err(|detail| ReaderError::Open { detail })?;
    let dest = Path::new(&dest_path);
    if let Some(parent) = dest.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    std::fs::write(dest, built.bytes).map_err(|e| ReaderError::Open {
        detail: format!("Could not write Gongzicp EPUB: {e}"),
    })?;
    Ok(built.spine)
}

// ---------------------------------------------------------------------------
// Myrics (米國度) JSON/HTML parser & deterministic EPUB 3 builder
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, uniffi::Record)]
pub struct MyricsChapterRecord {
    pub cid: u64,
    pub order: u32,
    pub ordinal: u32,
    pub part: u32,
    pub name: String,
    pub words: u32,
    pub coin_type: u32,
    pub coin: u32,
    pub vip: bool,
    pub owned: bool,
    pub adult: bool,
    pub available: bool,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct MyricsNovelMetaRecord {
    pub id: String,
    pub title: String,
    pub author: String,
    pub cover_url: Option<String>,
    pub tagline: String,
    pub intro: Vec<String>,
    pub tags: Vec<String>,
    pub status: String,
    pub has_coin_chapter: bool,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct MyricsNovelRecord {
    pub id: String,
    pub title: String,
    pub author: String,
    pub cover_url: Option<String>,
    pub tagline: String,
    pub intro: Vec<String>,
    pub tags: Vec<String>,
    pub status: String,
    pub has_coin_chapter: bool,
    pub chapters: Vec<MyricsChapterRecord>,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct MyricsMenuPageRecord {
    pub page: u32,
    pub total_page: u32,
    pub chapters: Vec<MyricsChapterRecord>,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct MyricsEpubChapterInput {
    pub info: MyricsChapterRecord,
    pub paragraphs: Vec<String>,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct MyricsChapterParsed {
    /// One of `"ok"`, `"unbought"`, `"need_sign_in"`, `"adult_restricted"`, `"failed"`.
    pub kind: String,
    pub lines: Vec<String>,
    pub error: String,
}

impl From<myrics::ChapterInfo> for MyricsChapterRecord {
    fn from(c: myrics::ChapterInfo) -> Self {
        Self {
            cid: c.cid,
            order: c.order,
            ordinal: c.ordinal,
            part: c.part,
            name: c.name,
            words: c.words,
            coin_type: c.coin_type,
            coin: c.coin,
            vip: c.vip,
            owned: c.owned,
            adult: c.adult,
            available: c.available,
        }
    }
}

impl From<MyricsChapterRecord> for myrics::ChapterInfo {
    fn from(c: MyricsChapterRecord) -> Self {
        Self {
            cid: c.cid,
            order: c.order,
            ordinal: c.ordinal,
            part: c.part,
            name: c.name,
            words: c.words,
            coin_type: c.coin_type,
            coin: c.coin,
            vip: c.vip,
            owned: c.owned,
            adult: c.adult,
            available: c.available,
        }
    }
}

fn myrics_response_to_record(resp: myrics::ChapterResponse) -> MyricsChapterParsed {
    match resp {
        myrics::ChapterResponse::Ok(t) => MyricsChapterParsed {
            kind: "ok".into(),
            lines: t.lines,
            error: String::new(),
        },
        myrics::ChapterResponse::Unbought => MyricsChapterParsed {
            kind: "unbought".into(),
            lines: Vec::new(),
            error: String::new(),
        },
        myrics::ChapterResponse::NeedSignIn => MyricsChapterParsed {
            kind: "need_sign_in".into(),
            lines: Vec::new(),
            error: String::new(),
        },
        myrics::ChapterResponse::AdultRestricted => MyricsChapterParsed {
            kind: "adult_restricted".into(),
            lines: Vec::new(),
            error: String::new(),
        },
        myrics::ChapterResponse::Failed(error) => MyricsChapterParsed {
            kind: "failed".into(),
            lines: Vec::new(),
            error,
        },
    }
}

#[uniffi::export]
pub fn myrics_parse_novel_id(input: String) -> Option<String> {
    myrics::parse_novel_id(&input)
}

#[uniffi::export]
pub fn myrics_extract_csrf_token(html: String) -> Option<String> {
    myrics::extract_csrf_token(&html)
}

#[uniffi::export]
pub fn myrics_parse_login_error(html: String) -> Option<String> {
    myrics::parse_login_error(&html)
}

#[uniffi::export]
pub fn myrics_is_login_page(final_url: String, html: String) -> bool {
    myrics::is_login_page(&final_url, &html)
}

#[uniffi::export]
pub fn myrics_page_looks_signed_in(html: String) -> bool {
    myrics::page_looks_signed_in(&html)
}

#[uniffi::export]
pub fn myrics_parse_pasted_cookies(raw: String) -> HashMap<String, String> {
    myrics::parse_pasted_cookies(&raw).into_iter().collect()
}

#[uniffi::export]
pub fn myrics_parse_novel_detail(
    id: String,
    novel_json: String,
    author_json: Option<String>,
) -> Result<MyricsNovelMetaRecord, ReaderError> {
    let m = myrics::parse_novel_detail(&id, &novel_json, author_json.as_deref())
        .map_err(|detail| ReaderError::Open { detail })?;
    Ok(MyricsNovelMetaRecord {
        id: m.id,
        title: m.title,
        author: m.author,
        cover_url: m.cover_url,
        tagline: m.tagline,
        intro: m.intro,
        tags: m.tags,
        status: m.status,
        has_coin_chapter: m.has_coin_chapter,
    })
}

#[uniffi::export]
pub fn myrics_parse_menu_page(json: String) -> Result<MyricsMenuPageRecord, ReaderError> {
    let p = myrics::parse_menu_page(&json).map_err(|detail| ReaderError::Open { detail })?;
    Ok(MyricsMenuPageRecord {
        page: p.page,
        total_page: p.total_page,
        chapters: p.chapters.into_iter().map(Into::into).collect(),
    })
}

#[uniffi::export]
pub fn myrics_finalize_chapters(
    raw: Vec<MyricsChapterRecord>,
) -> Result<Vec<MyricsChapterRecord>, ReaderError> {
    let list = myrics::finalize_chapters(raw.into_iter().map(Into::into).collect())
        .map_err(|detail| ReaderError::Open { detail })?;
    Ok(list.into_iter().map(Into::into).collect())
}

#[uniffi::export]
pub fn myrics_parse_mobile_chapter(json: String, adult_chapter: bool) -> MyricsChapterParsed {
    myrics_response_to_record(myrics::parse_mobile_chapter_json(&json, adult_chapter))
}

#[uniffi::export]
pub fn myrics_parse_chapter_html(
    final_url: String,
    html: String,
    adult_chapter: bool,
) -> MyricsChapterParsed {
    myrics_response_to_record(myrics::parse_chapter_html(&final_url, &html, adult_chapter))
}

#[uniffi::export]
pub fn myrics_heading(info: MyricsChapterRecord) -> JjwxcHeadingRecord {
    let h = myrics::heading_of(&info.into());
    let toc_label = h.toc_label();
    JjwxcHeadingRecord {
        label: h.label,
        title: h.title,
        subtitle: h.subtitle,
        toc_label,
    }
}

#[uniffi::export]
pub fn myrics_file_name(title: String, id: String) -> String {
    myrics::file_name(&title, &id)
}

#[uniffi::export]
pub fn myrics_build_epub(
    novel: MyricsNovelRecord,
    cover: Option<Vec<u8>>,
    chapters: Vec<MyricsEpubChapterInput>,
    modified_secs: i64,
    dest_path: String,
) -> Result<Vec<String>, ReaderError> {
    let core_novel = myrics::Novel {
        id: novel.id,
        title: novel.title,
        author: novel.author,
        cover_url: novel.cover_url,
        tagline: novel.tagline,
        intro: novel.intro,
        tags: novel.tags,
        status: novel.status,
        has_coin_chapter: novel.has_coin_chapter,
        chapters: novel.chapters.into_iter().map(Into::into).collect(),
    };
    let owned: Vec<(myrics::ChapterInfo, Vec<String>)> = chapters
        .into_iter()
        .map(|ch| (myrics::ChapterInfo::from(ch.info), ch.paragraphs))
        .collect();
    let borrowed: Vec<myrics::Chapter<'_>> = owned
        .iter()
        .map(|(info, paragraphs)| myrics::Chapter { info, paragraphs })
        .collect();
    let built = myrics::write_epub(&core_novel, cover.as_deref(), &borrowed, modified_secs)
        .map_err(|detail| ReaderError::Open { detail })?;
    let dest = Path::new(&dest_path);
    if let Some(parent) = dest.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    std::fs::write(dest, built.bytes).map_err(|e| ReaderError::Open {
        detail: format!("Could not write Myrics EPUB: {e}"),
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

    #[test]
    fn duchinese_crd_coverage_estimate_matches_known_words() {
        let crd = r#"{
            "version": "2",
            "words": [
                {"hanzi": "我们"},
                {"hanzi": "喜欢"},
                {"hanzi": "学习"},
                {"hanzi": "中文。"},
                {"hanzi": "\n"},
                {"hanzi": "朋友"},
                {"hanzi": "喜欢"},
                {"hanzi": "电影。"}
            ]
        }"#
        .as_bytes()
        .to_vec();
        let matcher = VocabMatcher::new(crate::vocab::VocabSnapshotInput {
            per_lang: vec![crate::vocab::LangVocabInput {
                lang: "zh".into(),
                curriculum_levels: Vec::new(),
                marked_known: vec!["我们".into(), "喜欢".into(), "学习".into(), "中文".into()],
                marked_unknown: Vec::new(),
                list_words: Vec::new(),
                names: Vec::new(),
                learned_reading: Vec::new(),
                taken_back: Vec::new(),
                ..Default::default()
            }],
            match_script_variants: true,
            match_word_forms: true,
            skip_hapax: false,
            ..Default::default()
        });
        let k1 = duchinese_estimate_inputs_key(matcher.clone(), false);
        assert_eq!(k1.len(), 24);
        let est = estimate_duchinese_crd_coverage(crd, false, matcher).unwrap();
        assert!(est.coverage_pct > 50.0 && est.coverage_pct < 100.0);
        assert!(est.total_chars >= 12);
        assert!(est.unknown_unique_words >= 2);
    }

    #[test]
    fn gongzicp_uniffi_parse_and_epub_round_trip() {
        assert_eq!(
            gongzicp_parse_novel_id("https://www.gongzicp.com/novel-273600.html".into()).as_deref(),
            Some("273600")
        );
        let ch = GongzicpChapterRecord {
            cid: 1896248,
            order: 1,
            ordinal: 1,
            name: "丑闻".into(),
            volume: "正文".into(),
            words: 120,
            vip: false,
            owned: true,
            available: true,
            app_only: false,
            price: 0,
        };
        let novel = GongzicpNovelRecord {
            id: "273600".into(),
            title: "有名".into(),
            author: "木更木更".into(),
            cover_url: None,
            tagline: "无实。".into(),
            intro: vec!["文案第一行".into()],
            tags: vec!["纯爱".into()],
            status: "完结".into(),
            page_view_status: true,
            chapters: vec![ch.clone()],
        };
        let dest = std::env::temp_dir().join(format!("cp-test-{}.epub", std::process::id()));
        let spine = gongzicp_build_epub(
            novel,
            None,
            vec![GongzicpEpubChapterInput {
                info: ch,
                paragraphs: vec!["第一段。".into(), String::new(), "第二段。".into()],
                note: vec!["作者后记。".into()],
            }],
            1_700_000_000,
            dest.to_string_lossy().into_owned(),
        )
        .unwrap();
        assert_eq!(spine, ["titlepage", "intro", "ch_1896248"]);
        let book = ReaderBook::open(
            dest.to_string_lossy().into_owned(),
            TextEncoding::Auto,
            TextLanguage::Auto,
        )
        .unwrap();
        assert_eq!(book.info().title, "有名");
        let _ = std::fs::remove_file(&dest);
    }
}

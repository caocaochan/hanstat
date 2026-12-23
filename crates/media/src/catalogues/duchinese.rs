//! What duchinese.net serves, as far as importing needs it: a story or
//! course ([`Course`]), its chapters ([`Lesson`]) and a chapter's text
//! ([`Crd`], DuChinese's own segmented words with Simplified and Traditional
//! forms), and the chapter turned into paragraphs ([`text`]).
//!
//! None of this is a published API: the shapes were read from the site's
//! own requests on 2026-11-23. Fields are optional or defaulted wherever a
//! missing one can be lived with, so a small change on their side doesn't
//! stop everything.

use serde::{Deserialize, Deserializer, Serialize};

/// The chapter format this code reads (`"version"` in a `.crd` file).
pub const CRD_VERSION: &str = "2";
pub const BASE: &str = "https://duchinese.net";
/// Where chapter texts, audio, and images are served from.
pub const STATIC: &str = "https://static.duchinese.net/";
/// Published DuChinese catalogue JSON in the repository branch.
pub const PUBLISHED_CATALOGUE_URL: &str =
    "https://raw.githubusercontent.com/caocaochan/hanstat/duchinese-catalogue/catalogue.json";
/// Session cookie name on duchinese.net.
pub const SESSION_COOKIE: &str = "_reader-server_session";
pub const CATEGORIES: [&str; 2] = ["short_stories", "courses"];
pub const ARTICLES: &str = "/lessons.json?only_articles=true&order=rank";

/// A multi-chapter story or a course, from `/lessons/courses.json` or a
/// lesson's `course`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Course {
    pub id: u64,
    /// Present for a standalone lesson imported as a single-chapter book.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub article: Option<Article>,
    pub title: String,
    pub description: String,
    /// `short_stories`, `courses`, `article_collections`.
    pub group: String,
    /// `newbie`, `elementary`, `intermediate`, `upper intermediate`,
    /// `advanced`, `master`.
    #[serde(deserialize_with = "null_default")]
    pub levels: Vec<String>,
    /// Chapters released (or about to be: see [`Course::announced`]).
    pub lesson_count: u32,
    /// Chapters announced and not released yet.
    pub placeholder_count: u32,
    /// A series' chapter-list endpoint, or a standalone lesson's page.
    pub lessons_url: String,
    pub medium_image_url: Option<String>,
    pub large_image_url: Option<String>,
    pub release_at: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Article {
    pub lesson_id: String,
    pub free: bool,
}

/// One row of the site's article feed. Collection members also appear here.
#[derive(Deserialize)]
pub struct ArticleListing {
    #[serde(flatten)]
    lesson: Lesson,
    has_course: bool,
    canonical_url: String,
    level: String,
    synopsis: Option<String>,
    medium_image_url: Option<String>,
    large_image_url: Option<String>,
}

impl ArticleListing {
    pub fn into_course(self) -> Result<Option<Course>, String> {
        use sha2::{Digest, Sha256};
        let lesson = self.lesson;
        if self.has_course || lesson.course.is_some() || lesson.course_position.is_some() {
            return Ok(None);
        }
        let path = self
            .canonical_url
            .strip_prefix(BASE)
            .filter(|path| path.starts_with("/lessons/") && !lesson.id.is_empty())
            .ok_or_else(|| format!("Invalid DuChinese article link: {}", self.canonical_url))?;
        // Existing records and caches are keyed by numeric course IDs. Reserve
        // the upper half for lessons, whose native IDs can also be e.g. "T039".
        let digest = Sha256::digest(lesson.id.as_bytes());
        let id = u64::from_be_bytes(digest[..8].try_into().unwrap()) | (1 << 63);
        Ok(Some(Course {
            id,
            article: Some(Article {
                lesson_id: lesson.id,
                free: lesson.free,
            }),
            title: lesson.title,
            description: self.synopsis.unwrap_or_default(),
            group: "articles".into(),
            levels: vec![self.level],
            lesson_count: 1,
            lessons_url: path.to_owned(),
            medium_image_url: self.medium_image_url,
            large_image_url: self.large_image_url,
            release_at: lesson.release_at,
            ..Course::default()
        }))
    }
}

impl Course {
    /// Chapters announced in all: released and to come.
    pub fn announced(&self) -> u32 {
        self.lesson_count + self.placeholder_count
    }

    /// A story (one narrative), not a course of separate readings.
    pub fn is_story(&self) -> bool {
        self.group == "short_stories"
    }

    /// The course's page on the site.
    pub fn page(&self) -> String {
        let path = self.lessons_url.trim_end_matches(".json");
        let path = path.strip_suffix("/lessons").unwrap_or(path);
        format!("{BASE}{path}")
    }

    /// Its lowest level, as the site names them.
    pub fn level(&self) -> Level {
        self.levels
            .iter()
            .filter_map(|l| Level::parse(l))
            .min()
            .unwrap_or(Level::Unknown)
    }
}

/// DuChinese's six levels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Level {
    Newbie,
    Elementary,
    Intermediate,
    UpperIntermediate,
    Advanced,
    Master,
    Unknown,
}

impl Level {
    pub const ALL: [Level; 6] = [
        Level::Newbie,
        Level::Elementary,
        Level::Intermediate,
        Level::UpperIntermediate,
        Level::Advanced,
        Level::Master,
    ];

    pub fn parse(s: &str) -> Option<Level> {
        Some(
            match s
                .trim()
                .to_ascii_lowercase()
                .replace(['_', '-'], " ")
                .as_str()
            {
                "newbie" => Level::Newbie,
                "elementary" => Level::Elementary,
                "intermediate" => Level::Intermediate,
                "upper intermediate" => Level::UpperIntermediate,
                "advanced" => Level::Advanced,
                "master" => Level::Master,
                _ => return None,
            },
        )
    }

    pub fn label(self) -> &'static str {
        match self {
            Level::Newbie => "Newbie",
            Level::Elementary => "Elementary",
            Level::Intermediate => "Intermediate",
            Level::UpperIntermediate => "Upper intermediate",
            Level::Advanced => "Advanced",
            Level::Master => "Master",
            Level::Unknown => "Unknown level",
        }
    }
}

/// A chapter, from a course's `lessons.json` (or `/lessons/latest.json`,
/// with its `course`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Lesson {
    #[serde(deserialize_with = "string_or_number")]
    pub id: String,
    pub title: String,
    pub course_position: Option<u32>,
    pub free: bool,
    /// Missing for a chapter the account can't read.
    pub crd_url: Option<String>,
    /// Native narration MP3 on `static.duchinese.net`, if the account can read it.
    pub audio_url: Option<String>,
    pub release_at: Option<String>,
    pub course: Option<Course>,
}

impl Lesson {
    /// The account can read it: its text is linked.
    pub fn readable(&self) -> bool {
        self.crd_url.as_deref().is_some_and(|u| !u.is_empty())
    }

    /// The hash that names its text file (it changes when the text is
    /// edited), or `""`.
    pub fn crd_hash(&self) -> &str {
        self.crd_url.as_deref().map_or("", crd_hash)
    }

    /// Native audio is linked for this chapter.
    pub fn has_audio(&self) -> bool {
        self.audio_url.as_deref().is_some_and(|u| !u.is_empty())
    }

    /// The hash that names its audio file (it changes when re-recorded), or `""`.
    pub fn audio_hash(&self) -> &str {
        self.audio_url.as_deref().map_or("", audio_hash)
    }
}

/// `https://static.duchinese.net/documents/1442/5b4b…bed9.crd?17937` → `5b4b…bed9`.
pub fn crd_hash(url: &str) -> &str {
    let path = url.split(['?', '#']).next().unwrap_or("");
    let name = path.rsplit('/').next().unwrap_or("");
    name.strip_suffix(".crd").unwrap_or(name)
}

/// `https://static.duchinese.net/documents/1442/9f7d…6853.mp3?16366` → `9f7d…6853`.
pub fn audio_hash(url: &str) -> &str {
    let path = url.split(['?', '#']).next().unwrap_or("");
    let name = path.rsplit('/').next().unwrap_or("");
    name.rsplit_once('.').map_or(name, |(stem, _)| stem)
}

/// Lessons in reading order: by `course_position`, the order served otherwise.
pub fn in_order(mut lessons: Vec<Lesson>) -> Vec<Lesson> {
    lessons.sort_by_key(|l| l.course_position.unwrap_or(u32::MAX));
    lessons
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Crd {
    /// `"2"` or `2`: both are served.
    #[serde(deserialize_with = "string_or_number")]
    pub version: String,
    pub words: Vec<Word>,
    /// End time (in seconds) of each spoken syllable (equivalently the start
    /// time of the following syllable; syllable 0 starts at `0.0`), with an
    /// optional duplicate final duration entry.
    #[serde(deserialize_with = "times")]
    pub syllable_times: Vec<f64>,
    /// Where each sentence after the first begins, as an index into `words`.
    #[serde(deserialize_with = "indices")]
    pub sentence_indices: Vec<usize>,
    /// One per sentence (the first included); empty for blank ones.
    #[serde(deserialize_with = "strings_or_nulls")]
    pub sentence_translations: Vec<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Word {
    #[serde(deserialize_with = "string_or_number")]
    pub hanzi: String,
    #[serde(deserialize_with = "opt_string_or_number")]
    pub tc_hanzi: Option<String>,
    #[serde(deserialize_with = "string_or_number")]
    pub pinyin: String,
}

impl Crd {
    pub fn parse(bytes: &[u8]) -> Result<Crd, String> {
        let crd: Crd = serde_json::from_slice(bytes)
            .map_err(|e| format!("DuChinese sent a chapter 夜读 can't read ({e})"))?;
        if crd.version != CRD_VERSION {
            return Err(format!(
                "DuChinese changed its chapter format (version {:?}, 夜读 reads {CRD_VERSION}): \
                 a newer 夜读 is needed",
                crd.version
            ));
        }
        if crd.words.is_empty() {
            return Err("DuChinese sent an empty chapter".to_owned());
        }
        Ok(crd)
    }
}

/// A chapter as paragraphs.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Text {
    /// The chapter's own heading (its first line), if it has one.
    pub heading: Option<String>,
    pub paragraphs: Vec<Paragraph>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Paragraph {
    pub text: String,
    /// DuChinese's English for the sentences that begin in it.
    pub translation: String,
}

/// The longest first line taken as a heading.
const MAX_HEADING: usize = 30;

/// The chapter's paragraphs, in Traditional characters if `traditional`.
/// A short first line without sentence punctuation is its heading.
pub fn text(crd: &Crd, traditional: bool) -> Text {
    // Sentence of each word: how many sentence starts come at or before it.
    let mut starts = crd.sentence_indices.clone();
    starts.sort_unstable();
    starts.dedup();
    let mut paras: Vec<(String, Vec<usize>)> = vec![(String::new(), Vec::new())];
    let mut sentence = 0;
    let mut seen = vec![false; starts.len() + 1];
    for (i, w) in crd.words.iter().enumerate() {
        while sentence < starts.len() && starts[sentence] <= i {
            sentence += 1;
        }
        let s = if traditional {
            w.tc_hanzi
                .as_deref()
                .filter(|t| !t.is_empty())
                .unwrap_or(&w.hanzi)
        } else {
            &w.hanzi
        };
        if s.contains('\n') {
            for (k, part) in s.split('\n').enumerate() {
                if k > 0 {
                    paras.push((String::new(), Vec::new()));
                }
                paras.last_mut().unwrap().0.push_str(part);
            }
            continue;
        }
        let p = paras.last_mut().unwrap();
        p.0.push_str(s);
        // A sentence's translation goes with the paragraph it begins in.
        if !s.trim().is_empty() && !seen[sentence] {
            seen[sentence] = true;
            p.1.push(sentence);
        }
    }
    let mut paragraphs: Vec<Paragraph> = paras
        .into_iter()
        .filter_map(|(t, sentences)| {
            let text = t.trim().trim_start_matches('\u{3000}').trim().to_owned();
            (!text.is_empty()).then(|| Paragraph {
                translation: sentences
                    .iter()
                    .filter_map(|&s| crd.sentence_translations.get(s))
                    .map(|t| t.trim())
                    .filter(|t| !t.is_empty())
                    .collect::<Vec<_>>()
                    .join(" "),
                text,
            })
        })
        .collect();
    let heading = paragraphs
        .first()
        .filter(|p| {
            paragraphs.len() > 1
                && p.text.chars().count() <= MAX_HEADING
                && !p.text.contains(['。', '！', '？', '!', '?', '…', '；'])
        })
        .map(|p| p.text.clone());
    if heading.is_some() {
        paragraphs.remove(0);
    }
    Text {
        heading,
        paragraphs,
    }
}

/// Per-block character timestamps extracted from a `.crd` file, in the exact
/// block order produced by [`text`] (heading if present, then paragraphs).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChapterTiming {
    /// True when the `.crd`'s first line became the EPUB's `<h2>` heading.
    /// When false, the EPUB's `<h2>` is a synthetic label not present in audio.
    pub has_heading: bool,
    /// `(text, char_times)` for each spoken block (heading if `has_heading`,
    /// followed by each paragraph). `char_times.len() == text.chars().count()`.
    pub blocks: Vec<(String, Vec<Option<f64>>)>,
    /// End timestamp of the final spoken syllable, if provided.
    pub end_time: Option<f64>,
}

/// Number of spoken syllables a `.crd` word's `pinyin` field represents.
///
/// Regular Chinese words list space-separated syllables (`"liú bèi"` → 2),
/// whereas numbers, acronyms, and foreign tokens encode a positive integer
/// syllable count (`"6"` for `"1680"`, `"2"` for `"JC"`, `"8"` for `"75.9%"`).
pub fn pinyin_syllables(pinyin: &str) -> usize {
    let trimmed = pinyin.trim();
    if trimmed.is_empty() {
        return 0;
    }
    if trimmed.bytes().all(|b| b.is_ascii_digit())
        && let Ok(n) = trimmed.parse::<usize>()
        && n > 0
    {
        return n;
    }
    trimmed.split_whitespace().count()
}

/// Extract per-character syllable start times from `crd`, matching the exact
/// text transformation of [`text`]. Returns `None` if `crd.syllable_times` is
/// missing or inconsistent with the words' pinyin syllable count.
///
/// In DuChinese `.crd` v2 files, `syllable_times[k]` is the end timestamp of
/// syllable `k` (equivalently the start of syllable `k + 1`), so syllable `0`
/// begins at `0.0` and syllable `k > 0` begins at `syllable_times[k - 1]`.
pub fn timing(crd: &Crd, traditional: bool) -> Option<ChapterTiming> {
    let total_syllables: usize = crd.words.iter().map(|w| pinyin_syllables(&w.pinyin)).sum();
    if total_syllables == 0 || crd.syllable_times.is_empty() {
        return None;
    }
    let n_times = crd.syllable_times.len();
    // DuChinese serves `total_syllables` end timestamps (one per spoken
    // syllable), or `total_syllables + 1` with the final duration duplicated.
    // Reject mismatched arrays (more than 5% off) rather than drifting.
    let excess = if n_times < total_syllables {
        total_syllables - n_times
    } else {
        n_times.saturating_sub(total_syllables + 1)
    };
    if excess * 20 > total_syllables {
        return None;
    }
    let start_time_at = |syl: usize| -> Option<f64> {
        if syl == 0 {
            return Some(0.0);
        }
        let prev = syl - 1;
        let idx = if n_times >= total_syllables {
            prev.min(n_times - 1)
        } else {
            ((prev * n_times) / total_syllables.max(1)).min(n_times - 1)
        };
        crd.syllable_times
            .get(idx)
            .copied()
            .filter(|t| t.is_finite() && *t >= 0.0)
    };

    let mut paras: Vec<(Vec<char>, Vec<Option<f64>>)> = vec![(Vec::new(), Vec::new())];
    let mut syl = 0usize;
    for w in &crd.words {
        let s = if traditional {
            w.tc_hanzi
                .as_deref()
                .filter(|t| !t.is_empty())
                .unwrap_or(&w.hanzi)
        } else {
            &w.hanzi
        };
        let k = pinyin_syllables(&w.pinyin);
        if s.contains('\n') {
            for (part_idx, part) in s.split('\n').enumerate() {
                if part_idx > 0 {
                    paras.push((Vec::new(), Vec::new()));
                }
                let p = paras.last_mut().unwrap();
                for c in part.chars() {
                    p.0.push(c);
                    p.1.push(None);
                }
            }
            syl += k;
            continue;
        }
        let chars: Vec<char> = s.chars().collect();
        let m = chars.len();
        let p = paras.last_mut().unwrap();
        for (j, c) in chars.into_iter().enumerate() {
            let t = if k == 0 {
                None
            } else {
                let offset = if k <= m {
                    j.min(k - 1)
                } else {
                    (j * k) / m.max(1)
                };
                start_time_at(syl + offset)
            };
            p.0.push(c);
            p.1.push(t);
        }
        syl += k;
    }

    let blocks: Vec<(String, Vec<Option<f64>>)> = paras
        .into_iter()
        .filter_map(|(chars, times)| {
            // Mirror `t.trim().trim_start_matches('\u{3000}').trim()` exactly.
            let mut a = 0;
            let mut b = chars.len();
            while a < b && (chars[a].is_whitespace() || chars[a] == '\u{3000}') {
                a += 1;
            }
            while b > a && chars[b - 1].is_whitespace() {
                b -= 1;
            }
            if a == b {
                return None;
            }
            let text: String = chars[a..b].iter().collect();
            Some((text, times[a..b].to_vec()))
        })
        .collect();
    if blocks.is_empty() {
        return None;
    }
    let has_heading = blocks.len() > 1
        && blocks[0].0.chars().count() <= MAX_HEADING
        && !blocks[0]
            .0
            .contains(['。', '！', '？', '!', '?', '…', '；']);
    let end_time = crd
        .syllable_times
        .get(total_syllables.saturating_sub(1))
        .or_else(|| crd.syllable_times.last())
        .copied()
        .filter(|t| t.is_finite() && *t >= 0.0);
    Some(ChapterTiming {
        has_heading,
        blocks,
        end_time,
    })
}

fn null_default<'de, D, T>(d: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}

fn string_or_number<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    Ok(match serde_json::Value::deserialize(d)? {
        serde_json::Value::String(s) => s,
        serde_json::Value::Number(n) => n.to_string(),
        _ => String::new(),
    })
}

fn opt_string_or_number<'de, D: Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    Ok(match serde_json::Value::deserialize(d)? {
        serde_json::Value::String(s) => Some(s),
        serde_json::Value::Number(n) => Some(n.to_string()),
        _ => None,
    })
}

fn strings_or_nulls<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    let v = Option::<Vec<serde_json::Value>>::deserialize(d)?.unwrap_or_default();
    Ok(v.into_iter()
        .map(|x| match x {
            serde_json::Value::String(s) => s,
            serde_json::Value::Number(n) => n.to_string(),
            _ => String::new(),
        })
        .collect())
}

fn indices<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<usize>, D::Error> {
    let v = Option::<Vec<serde_json::Value>>::deserialize(d)?.unwrap_or_default();
    Ok(v.iter()
        .filter_map(|x| match x {
            serde_json::Value::Number(n) => n.as_u64().map(|n| n as usize),
            serde_json::Value::String(s) => s.trim().parse().ok(),
            _ => None,
        })
        .collect())
}

fn times<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<f64>, D::Error> {
    let v = Option::<Vec<serde_json::Value>>::deserialize(d)?.unwrap_or_default();
    Ok(v.iter()
        .filter_map(|x| match x {
            serde_json::Value::Number(n) => n.as_f64().filter(|f| f.is_finite()),
            serde_json::Value::String(s) => s.trim().parse::<f64>().ok().filter(|f| f.is_finite()),
            _ => None,
        })
        .collect())
}

/// Parse the published GitHub `catalogue.json` into `(fetched_unix_secs, courses)`
/// (merging courses and standalone articles with deterministic synthetic IDs).
pub fn parse_published_catalogue(body: &[u8]) -> Result<(u64, Vec<Course>), String> {
    #[derive(Deserialize)]
    struct Published {
        format: u32,
        fetched: u64,
        courses: Vec<Course>,
        #[serde(default)]
        articles: Vec<ArticleListing>,
    }
    let p: Published = serde_json::from_slice(body)
        .map_err(|e| format!("夜读 can't read the catalogue on GitHub ({e})"))?;
    if p.format != 1 {
        return Err("The catalogue on GitHub needs a newer 夜读".to_owned());
    }
    let mut courses = p.courses;
    for a in p.articles {
        courses.extend(a.into_course()?);
    }
    Ok((p.fetched, courses))
}

/// Extract the embedded `window.lesson = { ... }` JSON object from an article page HTML.
pub fn parse_article_lesson_html(html: &str, expected_id: &str) -> Result<Lesson, String> {
    let missing = || format!("DuChinese's reader page is missing article {expected_id}");
    let (_, json) = html.split_once("window.lesson = ").ok_or_else(missing)?;
    let lesson = Lesson::deserialize(&mut serde_json::Deserializer::from_str(json))
        .map_err(|e| format!("Invalid DuChinese article {expected_id}: {e}"))?;
    if lesson.id != expected_id {
        return Err(missing());
    }
    Ok(lesson)
}

/// Extract the Rails/Devise `authenticity_token` from `/accounts/sign_in` HTML.
pub fn extract_csrf_token(html: &str) -> Option<String> {
    let start_idx = html.find(r#"action="/accounts/sign_in""#).unwrap_or(0);
    let form = &html[start_idx..];
    let name_idx = form.find(r#"name="authenticity_token""#)?;
    let tag_start = form[..name_idx].rfind('<')?;
    let tag_end = form[name_idx..].find('>')? + name_idx;
    let tag = &form[tag_start..tag_end];
    let marker = r#"value=""#;
    let v_start = tag.find(marker)? + marker.len();
    let v_end = tag[v_start..].find('"')? + v_start;
    let val = &tag[v_start..v_end];
    if val.is_empty() {
        return None;
    }
    Some(val.replace("&amp;", "&").replace("&#x2F;", "/"))
}

/// Parse a pasted `Cookie:` header or bare `_reader-server_session` token into `name -> value` pairs.
pub fn parse_pasted_cookies(raw: &str) -> std::collections::BTreeMap<String, String> {
    let s = raw.trim();
    let s = s
        .strip_prefix("Cookie:")
        .or_else(|| s.strip_prefix("cookie:"))
        .unwrap_or(s)
        .trim();
    let mut cookies = std::collections::BTreeMap::new();
    for part in s.split(';') {
        let part = part.trim();
        if let Some((k, v)) = part.split_once('=') {
            let (k, v) = (k.trim(), v.trim());
            if !k.is_empty() && !v.is_empty() && !k.contains(char::is_whitespace) {
                cookies.insert(k.to_owned(), v.to_owned());
            }
        }
    }
    if cookies.is_empty() && !s.is_empty() && !s.contains(char::is_whitespace) {
        cookies.insert(SESSION_COOKIE.to_owned(), s.to_owned());
    }
    cookies
}

/// Resolve and allowlist a DuChinese relative path or HTTPS URL.
pub fn resolve_du_url(url: &str) -> Result<String, String> {
    if url.starts_with('/') && !url.starts_with("//") {
        Ok(format!("{BASE}{url}"))
    } else if url.starts_with(&format!("{BASE}/")) || url.starts_with(STATIC) {
        Ok(url.to_owned())
    } else {
        Err(format!("DuChinese pointed outside its site ({url})."))
    }
}

/// Canonical EPUB cover URL (shared by desktop & Android so both hash identically).
pub fn epub_cover_url(course: &Course) -> Option<&str> {
    course
        .large_image_url
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            course
                .medium_image_url
                .as_deref()
                .filter(|s| !s.trim().is_empty())
        })
}

/// Canonical EPUB chapter label (`"1. Title"`).
pub fn epub_chapter_label(index_zero_based: usize, title: &str) -> String {
    let clean = title.trim();
    if clean.is_empty() {
        format!("Chapter {}", index_zero_based + 1)
    } else {
        format!("{}. {clean}", index_zero_based + 1)
    }
}

/// Canonical deterministic `dcterms:modified` date for a DuChinese EPUB (latest lesson `release_at`, or `"2026-01-01"`).
pub fn epub_modified<'a>(release_ats: impl IntoIterator<Item = Option<&'a str>>) -> &'a str {
    release_ats
        .into_iter()
        .flatten()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .max()
        .unwrap_or("2026-01-01")
}

/// Canonical EPUB `<dc:source>` URL for a DuChinese course.
pub fn epub_source_url(course: &Course) -> String {
    format!("{BASE}{}", course.lessons_url)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Made up, in the shape DuChinese serves (no text of theirs).
    pub(crate) const CRD: &str = r#"{
        "version": "2",
        "words": [
            {"hanzi": "小猫", "tc_hanzi": "小貓", "pinyin": "xiǎo māo"},
            {"hanzi": "\n\n", "tc_hanzi": "\n\n"},
            {"hanzi": "    ", "tc_hanzi": "    "},
            {"hanzi": "这", "tc_hanzi": "這"},
            {"hanzi": "是", "tc_hanzi": "是"},
            {"hanzi": "一只", "tc_hanzi": "一隻"},
            {"hanzi": "猫", "tc_hanzi": "貓"},
            {"hanzi": "。", "tc_hanzi": "。"},
            {"hanzi": "它", "tc_hanzi": "它"},
            {"hanzi": "很", "tc_hanzi": "很"},
            {"hanzi": "小", "tc_hanzi": "小"},
            {"hanzi": "，", "tc_hanzi": "，"},
            {"hanzi": "\n", "tc_hanzi": "\n"},
            {"hanzi": "    ", "tc_hanzi": "    "},
            {"hanzi": "也", "tc_hanzi": "也"},
            {"hanzi": "很", "tc_hanzi": "很"},
            {"hanzi": "可爱", "tc_hanzi": "可愛"},
            {"hanzi": "。", "tc_hanzi": "。"}
        ],
        "syllable_times": [0.5],
        "sentence_indices": [1, 3, 8],
        "sentence_translations": ["Kitten", "", "This is a cat.", "It is small, and cute."]
    }"#;

    #[test]
    fn paragraphs_heading_and_translations() {
        let crd = Crd::parse(CRD.as_bytes()).unwrap();
        let t = text(&crd, false);
        assert_eq!(t.heading.as_deref(), Some("小猫"));
        let p: Vec<(&str, &str)> = t
            .paragraphs
            .iter()
            .map(|p| (p.text.as_str(), p.translation.as_str()))
            .collect();
        // A sentence running over two paragraphs is translated once, with the first.
        assert_eq!(
            p,
            [
                (
                    "这是一只猫。它很小，",
                    "This is a cat. It is small, and cute."
                ),
                ("也很可爱。", "")
            ]
        );
        let t = text(&crd, true);
        assert_eq!(t.heading.as_deref(), Some("小貓"));
        assert_eq!(t.paragraphs[0].text, "這是一隻貓。它很小，");
    }

    #[test]
    fn a_long_first_line_is_text_not_a_heading() {
        let crd = Crd::parse(
            r#"{"version":"2","words":[{"hanzi":"今天天气很好。"},{"hanzi":"\n"},{"hanzi":"我们去公园。"}]}"#
                .as_bytes(),
        )
        .unwrap();
        let t = text(&crd, false);
        assert_eq!(t.heading, None);
        assert_eq!(t.paragraphs.len(), 2);
    }

    #[test]
    fn other_versions_and_junk_are_refused() {
        assert!(Crd::parse(br#"{"version":"3","words":[{"hanzi":"x"}]}"#).is_err());
        assert!(Crd::parse(b"<html>").is_err());
        assert!(
            Crd::parse(r#"{"version":2,"words":[{"hanzi":2000},{"hanzi":"年"}]}"#.as_bytes())
                .is_ok()
        );
        assert!(Crd::parse(br#"{"version":"2","words":[]}"#).is_err());
    }

    #[test]
    fn standalone_catalogue_excludes_collection_members_and_has_stable_ids() {
        let row = serde_json::json!({
            "id": "T039", "title": "Taishan Stone", "has_course": false, "course": null,
            "level": "advanced", "canonical_url": "https://duchinese.net/lessons/T039-taishan-stone"
        });
        let item = |row| {
            serde_json::from_value::<ArticleListing>(row)
                .unwrap()
                .into_course()
                .unwrap()
        };
        let article = item(row.clone()).unwrap();
        assert_eq!(article.article.as_ref().unwrap().lesson_id, "T039");
        assert_eq!(article.announced(), 1);
        assert_eq!(article.level(), Level::Advanced);
        assert_eq!(article.page(), row["canonical_url"]);
        assert_eq!(item(row.clone()).unwrap().id, article.id);
        assert!(article.id >= 1 << 63);
        let mut member = row.clone();
        member["has_course"] = true.into();
        assert!(item(member).is_none());
        let mut member = row.clone();
        member["course"] = serde_json::json!({"id":39});
        assert!(item(member).is_none());
        let mut numeric = row;
        numeric["id"] = 39.into();
        assert_ne!(item(numeric).unwrap().id, article.id);
    }

    #[test]
    fn lessons_and_courses_parse_leniently() {
        let l: Vec<Lesson> = serde_json::from_str(
            r#"[{"id":"2562","free":false,"locked":true,"course_position":1,"title":"T"},
                {"id":2561,"free":true,"locked":false,"course_position":0,
                 "crd_url":"https://static.duchinese.net/documents/2561/abc123.crd?1",
                 "audio_url":"https://static.duchinese.net/documents/2561/def456.mp3?9",
                 "course":{"id":124,"levels":null,"lesson_count":2,"placeholder_count":3,
                           "group":"short_stories","lessons_url":"/lessons/courses/124-x/lessons.json"}}]"#,
        )
        .unwrap();
        let l = in_order(l);
        assert_eq!(l[0].id, "2561");
        assert!(l[0].readable() && !l[1].readable());
        assert_eq!(l[0].crd_hash(), "abc123");
        assert!(l[0].has_audio() && !l[1].has_audio());
        assert_eq!(l[0].audio_hash(), "def456");
        let c = l[0].course.as_ref().unwrap();
        assert_eq!(c.announced(), 5);
        assert!(c.is_story());
        assert_eq!(c.page(), "https://duchinese.net/lessons/courses/124-x");
        assert_eq!(
            Level::parse("upper intermediate"),
            Some(Level::UpperIntermediate)
        );
        assert_eq!(
            Level::parse("upper_intermediate"),
            Some(Level::UpperIntermediate)
        );
    }

    #[test]
    fn timing_maps_syllables_including_numbers_and_erhua() {
        // Real DuChinese .crd format: `pinyin` for numbers/acronyms is the integer
        // syllable count ("2000" -> 2 syllables), and `syllable_times[k]` is the
        // END time of syllable k (= start time of syllable k + 1).
        let raw = r#"{
            "version": "2",
            "words": [
                {"hanzi": "刘备", "tc_hanzi": "劉備", "pinyin": "liú bèi"},
                {"hanzi": "\n\n"},
                {"hanzi": "这", "tc_hanzi": "這", "pinyin": "zhè"},
                {"hanzi": "2000", "pinyin": "2"},
                {"hanzi": "年", "pinyin": "nián"},
                {"hanzi": "有点儿", "tc_hanzi": "有點兒", "pinyin": "yǒu diǎn'r"},
                {"hanzi": "冷", "pinyin": "lěng"},
                {"hanzi": "。"}
            ],
            "syllable_times": [0.5, 2.0, 2.5, 2.8, 3.1, 3.4, 3.8, 4.2, 5.0]
        }"#;
        let crd = Crd::parse(raw.as_bytes()).unwrap();
        let t = timing(&crd, false).unwrap();
        assert!(t.has_heading);
        assert_eq!(t.end_time, Some(5.0));
        assert_eq!(t.blocks.len(), 2);
        assert_eq!(t.blocks[0].0, "刘备");
        assert_eq!(t.blocks[0].1, vec![Some(0.0), Some(0.5)]);
        assert_eq!(t.blocks[1].0, "这2000年有点儿冷。");
        assert_eq!(
            t.blocks[1].1,
            vec![
                Some(2.0), // 这 (syl 2 starts at times[1])
                Some(2.5), // 2 (syl 3 starts at times[2])
                Some(2.8), // 0 (syl 4 starts at times[3])
                Some(2.8), // 0
                Some(2.8), // 0
                Some(3.1), // 年 (syl 5 starts at times[4])
                Some(3.4), // 有 (syl 6 starts at times[5])
                Some(3.8), // 点 (syl 7 starts at times[6])
                Some(3.8), // 儿
                Some(4.2), // 冷 (syl 8 starts at times[7])
                None,      // 。
            ]
        );
        // Duplicate final duration entry (n_times == total_syllables + 1) yields identical timing.
        let dup_raw = raw.replace("4.2, 5.0]", "4.2, 5.0, 5.0]");
        let dup_crd = Crd::parse(dup_raw.as_bytes()).unwrap();
        assert_eq!(timing(&dup_crd, false), Some(t.clone()));
        // Traditional text has the same timestamps.
        let tc = timing(&crd, true).unwrap();
        assert_eq!(tc.blocks[0].0, "劉備");
        assert_eq!(tc.blocks[1].0, "這2000年有點兒冷。");
        assert_eq!(tc.blocks[1].1, t.blocks[1].1);

        // Missing or wildly mismatched syllable_times returns None.
        let bad = Crd::parse(CRD.as_bytes()).unwrap();
        assert!(timing(&bad, false).is_none());
    }
}

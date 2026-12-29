//! Non-secret local persistence for LastingTales: book links, chapter offsets,
//! cached open journeys, and monthly rate-limit state.
//!
//! Kept in `lastingtales.json` in [`crate::models::app_dir`]. Never stores
//! access tokens, refresh tokens, authorization codes, or PKCE verifiers.

use super::api::{Journey, MAX_PROGRESS, MediaType};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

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
    ) -> hanstat_sync::lan::LastingTalesSync {
        let mut links = BTreeMap::new();
        for (book_id, link) in &self.links {
            if !hanstat_sync::lan::is_book_id(book_id)
                || links.len() >= hanstat_sync::lan::MAX_LASTINGTALES_LINKS
            {
                continue;
            }
            links.insert(
                book_id.clone(),
                hanstat_sync::lan::LastingTalesLinkSync {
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
            if hanstat_sync::lan::is_book_id(book_id)
                && removed.len() < hanstat_sync::lan::MAX_LASTINGTALES_LINKS
            {
                removed.insert(book_id.clone(), ts);
            }
        }
        hanstat_sync::lan::LastingTalesSync {
            links,
            removed,
            post_mode,
            fetch_journeys_on_start,
            settings_updated_at,
        }
    }

    /// Idempotently merge incoming LastingTales links & tombstones using LWW timestamps
    /// (preserving the higher `last_posted_progress` on identical journeys).
    pub fn merge_sync(&mut self, incoming: &hanstat_sync::lan::LastingTalesSync) -> bool {
        let mut current = self.export_sync(None, None, 0);
        // Only merge links & removed here (post_mode / fetch_journeys_on_start live in Settings).
        let incoming_links_only = hanstat_sync::lan::LastingTalesSync {
            links: incoming.links.clone(),
            removed: incoming.removed.clone(),
            ..Default::default()
        };
        if !current.merge(&incoming_links_only) {
            return false;
        }
        self.removed = current.removed;
        self.links = current
            .links
            .into_iter()
            .map(|(book_id, inc)| {
                let media_type = match inc.media_type.as_str() {
                    "book" => MediaType::Book,
                    _ => MediaType::WebNovel,
                };
                (
                    book_id,
                    BookLink {
                        media_id: inc.media_id,
                        journey_id: inc.journey_id,
                        title: inc.title,
                        media_type,
                        last_posted_progress: inc.last_posted_progress,
                        cached_total: inc.cached_total,
                        character_count: inc.character_count,
                        main_chapter_count: inc.main_chapter_count,
                        extra_chapter_count: inc.extra_chapter_count,
                        chapter_offset: inc.chapter_offset,
                        pending_suggestion_id: inc.pending_suggestion_id,
                        updated_at: inc.updated_at,
                    },
                )
            })
            .collect();
        true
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
pub use hanstat_reading_core::lastingtales::{
    BookMetadata, DetectedChapters, default_chapter_offset, detect_chapters,
};

/// Read basic book metadata (title, author, suggested language code, and
/// pattern-detected main/extra chapter counts) from an EPUB/TXT without
/// running full analysis.
pub fn read_book_metadata(
    path: &Path,
    book_id: &str,
    entry: Option<&crate::history::Entry>,
) -> BookMetadata {
    // A name the user gave stays here: the file's is sent.
    let settings = crate::settings::Settings::load();
    let entry_title = match settings.book_titles_updated.contains_key(book_id) {
        true => settings.book_file_titles.get(book_id).map(String::as_str),
        false => entry.map(|e| e.title.as_str()),
    };
    let entry_variant = entry.map(|e| e.stats.variant.as_str());
    let entry_chars = entry
        .map(|e| e.stats.han_total)
        .filter(|&n| n > 0)
        .and_then(|n| u32::try_from(n).ok());
    let entry_sections = entry
        .map(|e| e.stats.sections_included)
        .filter(|&n| n > 0)
        .and_then(|n| u32::try_from(n).ok());

    let mut meta = if let Ok(epub) = {
        let input = crate::settings::Settings::load().inputs_for(path, Some(book_id));
        hanstat_reading_core::epub::Epub::open(path, input.encoding, input.language)
    } {
        let mut m = hanstat_reading_core::lastingtales::read_book_metadata_from_epub(
            &epub,
            entry_title,
            entry_variant,
            entry_chars,
            entry_sections,
        );
        if let Some(lang) = entry
            .map(|e| e.stats.language.lang())
            .filter(|l| !l.is_zh())
        {
            m.language = hanstat_reading_core::lastingtales::guess_suggestion_language(
                epub.language.as_deref(),
                lang,
                entry_variant,
                epub.duchinese_course.is_some_and(|(_, trad)| trad),
            );
        }
        m
    } else {
        BookMetadata {
            title: entry_title.unwrap_or_default().to_owned(),
            author: String::new(),
            language: hanstat_reading_core::lastingtales::guess_suggestion_language(
                None,
                entry.map_or(hanstat_reading_core::lang::Lang::Zh, |e| {
                    e.stats.language.lang()
                }),
                entry_variant,
                false,
            ),
            character_count: entry_chars,
            chapter_count: entry_sections,
            extra_chapter_count: None,
            first_main_spine: None,
        }
    };

    if meta.title.trim().is_empty()
        && let Some(stem) = path.file_stem()
    {
        meta.title = stem.to_string_lossy().trim().to_owned();
    }
    meta
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lastingtales::api::JourneyStatus;
    use hanstat_reading_core::lastingtales::{HeadingCandidate, classify_candidates};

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

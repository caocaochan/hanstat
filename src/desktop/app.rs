//! Root `YeduApp` GPUI view: integrated frameless window toolbar (exact current
//! placement), dropdown menus, bottom status bar, toast notifications, and
//! route/modal dispatch.

use crate::book_report_export::{self, BookReportData, Personal, THEMES};
use crate::catalogues_backend::{
    DuEntry, DuEstimateResult, DuruCoverageEstimate, DuruEdition, JjwxcAuthCmd,
    JjwxcDownloadOutcome, JjwxcNativeAuthOutcome, JjwxcNovelPreview, SlowEpisode,
    build_duchinese_estimate_inputs, check_jjwxc_session, download_duchinese_missing_audio,
    download_duru_edition, download_jjwxc_chapters, download_slow_chinese_episode_opts,
    duchinese_error_pauses_background, duchinese_estimate_matches, duchinese_sign_in,
    duchinese_sign_in_cookie, duchinese_sign_out, duchinese_signed_in, estimate_duchinese_course,
    estimate_duru_coverage, fetch_duchinese_catalogue, fetch_duchinese_cover_bytes,
    fetch_jjwxc_novel, fetch_slow_chinese_catalogue, import_duchinese_course,
    load_cached_duchinese_estimates, open_jjwxc_signin_webview, parse_jjwxc_novel_id,
    release_duchinese_hold, save_cached_duchinese_estimates, scan_imported_duchinese_books,
    sign_out_jjwxc, start_jjwxc_native_signin,
};
use crate::components::{
    ButtonVariant, button, compact_button, divider_h, divider_v, icon_button, menu_row,
    popover_surface, tip,
};
use crate::dict_popup::{
    ActiveLookup, AnkiCardData, DictPopupEngine, PopupGroup, add_to_anki_blocking,
    anki_card_data_for_duplicate_check, check_anki_duplicates_blocking, fetch_anki_connect_schema,
    fetch_anki_model_fields, gui_browse_word_blocking, import_yomitan_zip_blocking,
    test_anki_connect_blocking,
};
use crate::icons::{FONT_UI, Icon, icon};
use crate::mascot::{
    CustomMascotLine, MascotOverlayView, achievement_cheer, add_custom_line_blocking,
    delete_custom_line, load_custom_lines, play_goal_met_voice,
};
use crate::motion;
use crate::quote_export::{QuoteAspect, QuoteOptions, rgba_to_render_image, save_quote_card_png};
use crate::reader_state::{
    BookmarksStore, BottomBarConfig, ContentsTab, FuriganaMode, PageSlice, ReaderSessionTimer,
    SearchHit, WordHighlightMode, paginate_chapter_with_ko_indent,
};
use crate::stats_engine::{
    ComputedPlan, FullBookAnalysis, InputsDigest, LibraryVocabStats, analyze_book_full,
    compute_library_stats_and_plan, coverage_only_refresh, lang_inputs_digest,
    reanalyse_library_entry, rebuild_book_report,
};
use crate::store::YeduStore;
use crate::sync_backend::{
    CloudBookEntry, DropboxDesktopConfig, DropboxSyncInput, DropboxSyncOutcome, LanReaderState,
    LanSyncServer, SyncConflict, disconnect_dropbox, download_dropbox_book_blocking,
    is_dropbox_connected, list_dropbox_cloud_books_blocking, load_dropbox_config,
    merge_custom_columns_sync, merge_vocabulary_config, resolve_conflict_keep_desktop,
    resolve_conflict_use_remote, start_dropbox_pkce_oauth, sync_dropbox_now_blocking,
    touch_sync_settings, update_dropbox_config, upload_dropbox_book_blocking, wait_dropbox_turn,
};
use crate::text_input::TextInput;
use crate::theme::{YeduTheme, hex, with_alpha};
use crate::tts_engine::{PlaybackScope, TtsController};
use crate::views::anki_picker::{AnkiPicker, AnkiSchema};
use crate::views::{book, home, library, modals, reader};
use gpui::{
    AnimationExt, AnyElement, Context, CursorStyle, Decorations, Div, Entity, ExternalPaths,
    FocusHandle, Focusable, FontWeight, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, RenderImage, ResizeEdge, SharedString, Stateful, Subscription, Window,
    WindowControlArea, div, prelude::*, px,
};
use hanstat::anki::Difficulty;
use hanstat::library_columns::{FieldType, HistCol};
use hanstat::plan as plan_core;
use hanstat::reading_stats as rs;
use hanstat::settings::{ReadFilter, Theme as SavedTheme};
use hanstat_reading_core::lang::{Lang, PerLang};
use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    Home,
    Progress,
    Library,
    Book,
    Reader,
    /// The shelf, or the comic that is open.
    Comics,
}

/// What the words of the popup are from.
pub struct PopupSource {
    pub id: String,
    pub title: String,
    pub lang: Lang,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LibraryTab {
    Books,
    Path,
    Stats,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LibrarySort {
    /// Most recently analysed.
    Recent,
    /// By a column of the Books table.
    Col(HistCol),
}

impl LibrarySort {
    /// As saved in [`hanstat::settings::Settings::library_sort`]. A column
    /// that is gone or hidden (hiding one drops its sort) gives `Recent`.
    pub fn from_saved(key: Option<&str>, columns: &hanstat::library_columns::Columns) -> Self {
        key.and_then(HistCol::from_key)
            .filter(|&c| columns.is_shown(c))
            .map_or(LibrarySort::Recent, LibrarySort::Col)
    }

    pub fn saved_key(self) -> Option<String> {
        match self {
            LibrarySort::Recent => None,
            LibrarySort::Col(c) => Some(c.key()),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LibraryStatsSub {
    Collection,
    Reading,
    Vocabulary,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadingUnit {
    All,
    Year,
    Month,
    Week,
    Day,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadingMeasure {
    Time,
    Chars,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BookTab {
    Overview,
    Words,
    Characters,
    Grammar,
    FromReading,
    Notes,
    Sections,
    Suggestions,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WordKnownState {
    Unknown,
    RemovableKnown,
    FromAnki(hanstat::anki::Status),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PopupAnkiState {
    CanAdd,
    Adding,
    Added,
    Duplicate,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WordFilter {
    All,
    Unknown,
    Learning,
    Young,
    Mature,
    Listed,
    Known,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReaderLayoutMode {
    SinglePage,
    TwoPageSpread,
    ContinuousScroll,
    Vertical,
    VisualNovel,
}

fn layout_name(l: ReaderLayoutMode) -> &'static str {
    match l {
        ReaderLayoutMode::SinglePage => "Pages",
        ReaderLayoutMode::TwoPageSpread => "Spread",
        ReaderLayoutMode::ContinuousScroll => "Scroll",
        ReaderLayoutMode::Vertical => "Vertical",
        ReaderLayoutMode::VisualNovel => "VisualNovel",
    }
}

fn layout_from_name(s: &str) -> Option<ReaderLayoutMode> {
    Some(match s {
        "Pages" => ReaderLayoutMode::SinglePage,
        "Spread" => ReaderLayoutMode::TwoPageSpread,
        "Scroll" => ReaderLayoutMode::ContinuousScroll,
        "Vertical" => ReaderLayoutMode::Vertical,
        "VisualNovel" => ReaderLayoutMode::VisualNovel,
        _ => return None,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpenMenu {
    AddBooks,
    Theme,
    Help,
    Update,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateInstallStage {
    Downloading { done: u64, total: u64 },
    Installing,
}

pub fn format_update_tag(tag: &str) -> String {
    format!("v{}", tag.trim_start_matches('v'))
}

fn update_notes_preview(notes: &str) -> String {
    let trimmed = notes.trim();
    let preview: String = trimmed.chars().take(600).collect();
    if preview.len() < trimmed.len() {
        format!("{preview}…")
    } else {
        preview
    }
}

enum ReportState {
    Idle,
    Preparing,
    Ready(Arc<BookReportData>),
    Failed(String),
}

pub struct ReportDialog {
    analysis: FullBookAnalysis,
    title: String,
    pub theme: &'static str,
    pub personal: bool,
    general_data: ReportState,
    personal_data: ReportState,
    pub preview: Option<Arc<RenderImage>>,
    cancel: Arc<std::sync::atomic::AtomicBool>,
}

impl ReportDialog {
    fn state(&self) -> &ReportState {
        if self.personal {
            &self.personal_data
        } else {
            &self.general_data
        }
    }

    pub fn data(&self) -> Option<&Arc<BookReportData>> {
        match self.state() {
            ReportState::Ready(data) => Some(data),
            _ => None,
        }
    }

    pub fn error(&self) -> Option<&str> {
        match self.state() {
            ReportState::Failed(e) => Some(e),
            _ => None,
        }
    }
}

impl Drop for ReportDialog {
    fn drop(&mut self) {
        self.cancel
            .store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActiveModal {
    Settings,
    Vocabulary,
    GoalEditor,
    QuoteCard,
    BookReport,
    AudiobookExport,
    Sync,
    Catalogues,
    WhatsNew,
    CustomThemeEditor,
    VoiceDesigner,
    ResetBookConfirm,
    DuplicateBook,
    /// An EPUB made of pictures: as a comic or as a book?
    ComicEpub,
    ReadingDates,
    EditSeries,
    DeleteBooksConfirm,
    DeleteFileConfirm,
    SetupWizard,
    SessionSummary,
    AnkiCardPreview,
    BookAudioDashboard,
    BookAnalysisOptions,
    ComicDetails,
    RemoveComics,
    #[cfg(feature = "lastingtales")]
    LastingTales,
}

#[derive(Clone, Debug)]
pub struct AnkiCardPreviewState {
    pub lang: Lang,
    pub deck: String,
    pub model: String,
    pub headword: String,
    pub book_word: String,
    pub data: AnkiCardData,
    pub chapter_idx: Option<usize>,
    pub para_idx: Option<usize>,
    pub fields: Vec<(String, Entity<TextInput>)>,
    pub tags_input: Entity<TextInput>,
    pub show_empty: bool,
    pub duplicate_status: Option<bool>,
    pub force_add: bool,
    pub submitting: bool,
    pub error: Option<String>,
}

#[derive(Clone, Debug)]
/// A dictionary, font, background or goal sound about to be deleted.
pub struct FileDelete {
    /// As in [`crate::sync_files`].
    pub kind: &'static str,
    pub id: String,
    pub title: String,
    pub everywhere: bool,
}

#[derive(Clone, Debug)]
pub struct SessionSummaryDialogData {
    pub book_id: String,
    pub book_title: String,
    pub lang: hanstat_reading_core::lang::Lang,
    pub is_past_session: bool,
    pub can_resume_reader: bool,
    pub start_unix: u64,
    pub end_unix: u64,
    pub segment_count: u32,
    pub totals: hanstat_reading_core::stats::SessionTotals,
    pub goal_listening: bool,
    pub speed_audio: bool,
    pub avg_speed_cpm: Option<f64>,
    pub book_total_chars: u64,
    pub book_progress_start: Option<f32>,
    pub book_progress_end: f32,
    pub est_remaining_secs: Option<f64>,
    pub day_total_secs: f64,
    pub day_total_chars: u64,
    pub day_goal: Option<hanstat::reading_stats::Goal>,
    pub day_goal_met: bool,
    pub streak_current: u32,
    pub streak_longest: u32,
}

#[derive(Clone, Debug)]
pub struct AudiobookChapterChoice {
    pub label: String,
    pub spines: Vec<usize>,
    pub checked: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AudiobookChapterBadge {
    Ready(String),
    Partial { cached: usize, total: usize },
    OtherVoice,
    None,
}

#[derive(Clone)]
pub struct AudiobookExportDialog {
    pub book_id: String,
    pub title: String,
    pub book_path: std::path::PathBuf,
    pub lang: Lang,
    pub traditional: bool,
    pub epub: Option<Arc<hanstat_reading_core::epub::Epub>>,
    pub fallback_profiles: Vec<hanstat_reading_core::audio::Speech>,
    pub chapters: Vec<AudiobookChapterChoice>,
    pub scanning: bool,
    pub scan: Option<hanstat_reading_core::audio::AudiobookScanResult>,
    pub selected_voice_idx: usize,
    pub include_srt: bool,
    pub include_vtt: bool,
    pub exporting: bool,
    pub error: Option<String>,
}

impl AudiobookExportDialog {
    pub fn selected_voice(&self) -> Option<&hanstat_reading_core::audio::AudiobookVoiceOption> {
        let scan = self.scan.as_ref()?;
        scan.voices
            .get(self.selected_voice_idx)
            .or_else(|| scan.voices.first())
    }

    pub fn chapter_badge(&self, idx: usize) -> AudiobookChapterBadge {
        let Some(scan) = &self.scan else {
            return AudiobookChapterBadge::None;
        };
        let Some(status) = scan.chapters.get(idx) else {
            return AudiobookChapterBadge::None;
        };
        let Some(voice) = self.selected_voice() else {
            return AudiobookChapterBadge::None;
        };
        match &voice.profile_id {
            None => {
                if status.has_native {
                    let lbl = status
                        .native_label
                        .as_deref()
                        .unwrap_or("Native")
                        .trim_end_matches(" audio")
                        .to_owned();
                    AudiobookChapterBadge::Ready(lbl)
                } else if !status.profile_hits.is_empty() {
                    AudiobookChapterBadge::OtherVoice
                } else {
                    AudiobookChapterBadge::None
                }
            }
            Some(pid) => {
                if let Some(&(_, hits)) = status.profile_hits.iter().find(|(id, _)| id == pid) {
                    if status.total_sentences > 0 && hits < status.total_sentences {
                        AudiobookChapterBadge::Partial {
                            cached: hits,
                            total: status.total_sentences,
                        }
                    } else {
                        AudiobookChapterBadge::Ready("Ready".to_owned())
                    }
                } else if status.has_native || !status.profile_hits.is_empty() {
                    AudiobookChapterBadge::OtherVoice
                } else {
                    AudiobookChapterBadge::None
                }
            }
        }
    }

    pub fn chapter_has_selected_audio(&self, idx: usize) -> bool {
        matches!(
            self.chapter_badge(idx),
            AudiobookChapterBadge::Ready(_) | AudiobookChapterBadge::Partial { .. }
        )
    }

    pub fn select_chapters_with_audio(&mut self) {
        let flags: Vec<bool> = (0..self.chapters.len())
            .map(|i| self.chapter_has_selected_audio(i))
            .collect();
        for (ch, has) in self.chapters.iter_mut().zip(flags) {
            ch.checked = has;
        }
    }
}

#[derive(Clone, Debug)]
pub struct ReadingDates {
    pub ids: Vec<String>,
    pub title: String,
    pub editing: bool,
    pub finishing: bool,
    pub bulk: bool,
    pub start: Entity<TextInput>,
    pub end: Entity<TextInput>,
    pub error: Option<String>,
}

#[derive(Clone, Debug)]
pub struct BookSeriesEdit {
    pub book_id: String,
    pub title: String,
    pub has_existing: bool,
    pub series: Entity<TextInput>,
    pub volume: Entity<TextInput>,
    pub error: Option<String>,
}

#[derive(Clone, Debug)]
pub struct HomeCoverMenu {
    pub book_id: String,
    pub position: gpui::Point<gpui::Pixels>,
}

#[derive(Clone, Debug)]
pub struct StatsBookMenu {
    pub book_id: String,
    pub in_library: bool,
    pub position: gpui::Point<gpui::Pixels>,
}

#[derive(Clone, Debug)]
pub struct ResetBookConfirm {
    pub id: String,
    pub title: String,
    pub read_secs: f64,
    pub read_chars: u64,
    pub listen_secs: f64,
    pub finished: bool,
    pub in_library: bool,
    pub from_stats_delete: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncTab {
    AndroidLan,
    Dropbox,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CatalogueTab {
    DuChinese,
    Jjwxc,
    SlowChinese,
    Duru,
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct CataloguePrefs {
    levels: HashSet<String>,
    kind: Option<String>,
    sort: DuSort,
    hide_imported: bool,
    include_notes: Option<bool>,
    duru_hide_imported: bool,
}

impl CataloguePrefs {
    fn path() -> std::path::PathBuf {
        hanstat::models::app_dir().join("catalogue-prefs.json")
    }
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum DuSort {
    #[default]
    Level,
    BestFit,
    Newest,
    Title,
    Chapters,
}

impl DuSort {
    pub const ALL: [DuSort; 5] = [
        DuSort::BestFit,
        DuSort::Level,
        DuSort::Newest,
        DuSort::Title,
        DuSort::Chapters,
    ];

    pub fn label(self) -> &'static str {
        match self {
            DuSort::BestFit => "Best fit",
            DuSort::Level => "Level",
            DuSort::Newest => "Newest",
            DuSort::Title => "Title",
            DuSort::Chapters => "Chapters",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsPage {
    Appearance,
    Reading,
    Reader,
    Dictionary,
    Anki,
    Audio,
    Analysis,
    Path,
    Comics,
    Shortcuts,
    #[cfg(feature = "lastingtales")]
    LastingTales,
    Storage,
    System,
    About,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VocabPage {
    Overview,
    Levels,
    Lists,
    Manual,
    Learned,
    LookedUp,
    Saved,
    Names,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AaTab {
    Layout,
    Text,
    Theme,
    Vn,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DictSettingsTab {
    Popup,
    Installed,
    Starter,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnkiSettingsTab {
    Cards,
    Tracking,
    Decks,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AboutTab {
    Updates,
    HowItWorks,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ZhCurriculum {
    Hsk3_2025,
    Hsk3_2021,
    Hsk2,
    Tocfl,
}

/// The popup's edges a drag moves.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PopupEdges {
    pub left: bool,
    pub right: bool,
    pub top: bool,
    pub bottom: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct PopupResizeDrag {
    pub start_mouse: gpui::Point<gpui::Pixels>,
    pub edges: PopupEdges,
    /// The size to keep, before the drag.
    pub start_size: [f32; 2],
    pub start: crate::views::reader::PopupPlacement,
    /// Where the popup is; a short entry is lower than its place allows.
    pub shown: gpui::Bounds<gpui::Pixels>,
}

/// A popup that was resized stays where it is until the next lookup.
#[derive(Clone, Copy, Debug)]
pub struct PlacedPopup {
    pub word: (usize, usize, usize),
    pub viewport: gpui::Size<gpui::Pixels>,
    pub place: crate::views::reader::PopupPlacement,
}

#[derive(Clone, Copy, Debug)]
pub struct LibColResizeDrag {
    pub col: HistCol,
    pub start_mouse_x: f32,
    pub start_width: f32,
    pub min_width: f32,
    pub max_width: f32,
    pub frozen_title_width: Option<f32>,
    pub moved: bool,
}

#[derive(Clone, Debug)]
pub struct ReaderSelection {
    pub chapter_idx: usize,
    pub para_idx: usize,
    pub anchor_byte: usize,
    pub focus_byte: usize,
    pub text: String,
}

impl ReaderSelection {
    pub fn byte_range(&self) -> std::ops::Range<usize> {
        let a = self.anchor_byte.min(self.focus_byte);
        let b = self.anchor_byte.max(self.focus_byte);
        a..b
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReaderPeekReturn {
    pub chapter: usize,
    pub page: usize,
    pub char_offset: Option<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PendingSearchJump {
    pub chapter: usize,
    pub para_idx: usize,
    pub byte_offset: usize,
}

#[derive(Clone, Debug)]
pub struct ReaderContextMenu {
    pub position: gpui::Point<gpui::Pixels>,
    pub para_idx: usize,
    pub text: String,
    pub context: Option<String>,
}

#[derive(Clone, Debug)]
pub struct ReaderNoteEditor {
    pub book_id: String,
    pub item_id: String,
    pub is_bookmark: bool,
    pub chapter_label: String,
    pub excerpt: String,
}

#[derive(Clone, Debug)]
pub struct ReaderDeleteConfirm {
    pub book_id: String,
    pub item_id: String,
    pub is_bookmark: bool,
    pub excerpt: String,
    pub note: String,
}

#[derive(Clone, Debug)]
pub struct ReaderTranslation {
    pub id: u64,
    pub source: String,
    pub translated: String,
    pub status: String,
    pub loading: bool,
    pub is_error: bool,
    pub needs_download: Option<u64>,
    pub lang: Lang,
    pub context: Option<String>,
    pub anchor: Option<gpui::Point<gpui::Pixels>>,
    pub cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

#[derive(Clone, Debug)]
pub struct MascotDragState {
    pub start_mouse: (f32, f32),
    pub start_pos: [f32; 2],
    pub moved: bool,
}

pub struct ShortcutSpec {
    pub id: &'static str,
    pub group: &'static str,
    pub label: &'static str,
    pub default_combo: &'static str,
}

pub const SHORTCUT_SPECS: &[ShortcutSpec] = &[
    ShortcutSpec {
        id: "home",
        group: "NAVIGATION & WORKSPACE",
        label: "Home dashboard",
        default_combo: "Ctrl+1",
    },
    ShortcutSpec {
        id: "library",
        group: "NAVIGATION & WORKSPACE",
        label: "Library",
        default_combo: "Ctrl+2",
    },
    ShortcutSpec {
        id: "book",
        group: "NAVIGATION & WORKSPACE",
        label: "Current book analysis",
        default_combo: "Ctrl+3",
    },
    ShortcutSpec {
        id: "reader",
        group: "NAVIGATION & WORKSPACE",
        label: "Resume Reader",
        default_combo: "Ctrl+4",
    },
    ShortcutSpec {
        id: "comics",
        group: "NAVIGATION & WORKSPACE",
        label: "Comics",
        default_combo: "Ctrl+5",
    },
    ShortcutSpec {
        id: "open",
        group: "NAVIGATION & WORKSPACE",
        label: "Open EPUB / TXT file",
        default_combo: "Ctrl+O",
    },
    ShortcutSpec {
        id: "settings",
        group: "NAVIGATION & WORKSPACE",
        label: "Settings",
        default_combo: "Ctrl+,",
    },
    ShortcutSpec {
        id: "close-window",
        group: "NAVIGATION & WORKSPACE",
        label: "Close modal / popup / Reader",
        default_combo: "Escape",
    },
    ShortcutSpec {
        id: "prev-page",
        group: "READER & TYPOGRAPHY",
        label: "Previous page",
        default_combo: "Left",
    },
    ShortcutSpec {
        id: "next-page",
        group: "READER & TYPOGRAPHY",
        label: "Next page",
        default_combo: "Right",
    },
    ShortcutSpec {
        id: "filter",
        group: "READER & TYPOGRAPHY",
        label: "Search inside book",
        default_combo: "Ctrl+F",
    },
    ShortcutSpec {
        id: "contents",
        group: "READER & TYPOGRAPHY",
        label: "Toggle Contents / Bookmarks drawer",
        default_combo: "C",
    },
    ShortcutSpec {
        id: "bookmark",
        group: "READER & TYPOGRAPHY",
        label: "Bookmark current chapter",
        default_combo: "B",
    },
    ShortcutSpec {
        id: "pause-timing",
        group: "READER & TYPOGRAPHY",
        label: "Start / Pause reading timer",
        default_combo: "P",
    },
    ShortcutSpec {
        id: "focus-mode",
        group: "READER & TYPOGRAPHY",
        label: "Toggle Focus mode (auto-hide toolbar)",
        default_combo: "F",
    },
    ShortcutSpec {
        id: "tts",
        group: "DICTIONARY, TRANSLATION & READ ALOUD",
        label: "Play / Pause Read aloud",
        default_combo: "K",
    },
    ShortcutSpec {
        id: "tts-prev-sentence",
        group: "DICTIONARY, TRANSLATION & READ ALOUD",
        label: "Read aloud: previous sentence",
        default_combo: "Shift+Left",
    },
    ShortcutSpec {
        id: "tts-next-sentence",
        group: "DICTIONARY, TRANSLATION & READ ALOUD",
        label: "Read aloud: next sentence",
        default_combo: "Shift+Right",
    },
    ShortcutSpec {
        id: "translate",
        group: "DICTIONARY, TRANSLATION & READ ALOUD",
        label: "Translate current passage",
        default_combo: "T",
    },
    ShortcutSpec {
        id: "quote",
        group: "DICTIONARY, TRANSLATION & READ ALOUD",
        label: "Export Quote Card PNG",
        default_combo: "Q",
    },
    ShortcutSpec {
        id: "mark-known",
        group: "DICTIONARY, TRANSLATION & READ ALOUD",
        label: "Mark looked-up word Known / Unknown",
        default_combo: "A",
    },
];

pub fn format_keystroke(ev: &KeyDownEvent) -> Option<String> {
    let raw = ev.keystroke.key.as_str();
    if matches!(
        raw,
        "control" | "shift" | "alt" | "platform" | "super" | "meta"
    ) {
        return None;
    }
    let key_label = match raw {
        "left" => "Left".to_owned(),
        "right" => "Right".to_owned(),
        "up" => "Up".to_owned(),
        "down" => "Down".to_owned(),
        "space" => "Space".to_owned(),
        "escape" => "Escape".to_owned(),
        "enter" => "Enter".to_owned(),
        "backspace" => "Backspace".to_owned(),
        "tab" => "Tab".to_owned(),
        "pageup" => "PageUp".to_owned(),
        "pagedown" => "PageDown".to_owned(),
        s if s.len() == 1 => s.to_uppercase(),
        other => {
            let mut cs = other.chars();
            let first = cs.next()?;
            format!("{}{}", first.to_uppercase(), cs.as_str())
        }
    };
    let mut parts = Vec::new();
    let m = &ev.keystroke.modifiers;
    if m.control || m.platform {
        parts.push("Ctrl");
    }
    if m.alt {
        parts.push("Alt");
    }
    if m.shift {
        parts.push("Shift");
    }
    parts.push(&key_label);
    Some(parts.join("+"))
}

enum BatchJob {
    CoverageOnly {
        entry: hanstat::history::Entry,
        inputs_joined: String,
    },
    Full {
        entry: hanstat::history::Entry,
        inputs_joined: String,
    },
    Import {
        path: std::path::PathBuf,
        manual: bool,
    },
}

/// The two choices of where to delete something.
fn delete_scope(
    all: bool,
    local_note: &'static str,
    set: fn(&mut YeduApp, bool),
    th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> Div {
    let choice = |id: &'static str, value: bool, title: &'static str, note: &'static str| {
        let on = all == value;
        let color = if value { th.red } else { th.mauve };
        div()
            .id(id)
            .px(px(12.0))
            .py(px(10.0))
            .rounded(px(10.0))
            .border_1()
            .border_color(if on { color } else { th.hairline })
            .bg(if on {
                with_alpha(color, 0.08)
            } else {
                th.surface0
            })
            .cursor(CursorStyle::PointingHand)
            .flex()
            .flex_col()
            .gap(px(2.0))
            .child(
                div()
                    .text_size(th.sz(13.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(if on && value { th.red_ink } else { th.text })
                    .child(title),
            )
            .child(
                div()
                    .text_size(th.sz(11.5))
                    .text_color(th.muted)
                    .child(note),
            )
    };
    div()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(
            choice(
                "del-scope-local",
                false,
                "Remove from this device only",
                local_note,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                set(this, false);
                cx.notify();
            })),
        )
        .child(
            choice(
                "del-scope-all",
                true,
                "Delete on all devices",
                "Removes from this PC, Dropbox, and synced devices.",
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                set(this, true);
                cx.notify();
            })),
        )
}

fn record_manual_book_addition(id: &str) {
    use hanstat::android_lan_core::tombstones::{LocalSyncTombstones, now_unix_ms};
    let _ = LocalSyncTombstones::update(|ts| ts.record_book_added_manual(id, now_unix_ms()));
}

type ReaderPagesKey = (
    String,
    usize,
    ReaderLayoutMode,
    i32,
    i32,
    u32,
    u32,
    u32,
    i32,
    i32,
);

pub struct PendingBookUndo {
    pub taken: Vec<(usize, hanstat::history::Entry)>,
    pub delete_all_devices: bool,
    pub until: Instant,
}

#[derive(Clone, Debug)]
pub struct DataDirMoveState {
    pub target: std::path::PathBuf,
    pub progress: hanstat::data_dir::MoveProgress,
}

/// An EPUB whose pages are pictures, waiting for the user's choice.
pub struct ComicEpub {
    path: std::path::PathBuf,
    incoming: IncomingBook,
    extra: Vec<std::path::PathBuf>,
}

pub struct DuplicateBook {
    pub title: String,
    old_id: String,
    incoming: IncomingBook,
}

enum IncomingBook {
    Document(
        Box<crate::store::OpenBook>,
        Option<crate::store::CoverAsset>,
    ),
    Package {
        path: std::path::PathBuf,
        id: String,
        title: String,
    },
}

fn package_title(path: &std::path::Path, filename: &str) -> String {
    // .hbook stores the book uncompressed, so only its EPUB metadata needs reading.
    std::fs::File::open(path)
        .ok()
        .and_then(|f| zip::ZipArchive::new(std::io::BufReader::new(f)).ok())
        .and_then(|mut archive| {
            hanstat::books::title_from_reader(archive.by_name_seek("book").ok()?)
        })
        .unwrap_or_else(|| {
            std::path::Path::new(filename)
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned()
        })
}

fn conflict_title(title: &str) -> String {
    title
        .trim()
        .trim_start_matches(['《', '「'])
        .trim_end_matches(['》', '」'])
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

pub struct YeduApp {
    pub duplicate_book: Option<DuplicateBook>,
    pub comic_epub: Option<ComicEpub>,
    pub focus_handle: FocusHandle,
    pub store: YeduStore,
    pub dark_mode: bool,
    pub system_dark: bool,
    pub reduce_motion: bool,
    pub mascot_last_shuffle: Instant,
    pub local_date: jiff::civil::Date,
    pub home_snow: Option<home::Snow>,
    pub route: Route,
    pub progress: crate::views::progress::ProgressState,
    pub reader_return_route: Route,
    pub route_epoch: usize,
    pub open_menu: Option<OpenMenu>,
    pub active_modal: Option<ActiveModal>,
    pub modal_return: Option<ActiveModal>,
    pub modal_epoch: usize,
    pub home_hovered_cover: Option<String>,
    pub home_cover_menu: Option<HomeCoverMenu>,
    pub stats_book_menu: Option<StatsBookMenu>,
    pub reset_book_confirm: Option<ResetBookConfirm>,
    pub reading_dates: Option<ReadingDates>,
    pub book_series_edit: Option<BookSeriesEdit>,
    pub pending_book_undo: Option<PendingBookUndo>,

    // Library state
    pub library_tab: LibraryTab,
    pub library_stats_sub: LibraryStatsSub,
    pub library_lang: Lang,
    pub library_all_langs: bool,
    pub library_diff_filter: Option<Difficulty>,
    pub library_sort: LibrarySort,
    pub library_sort_asc: bool,
    pub library_read: ReadFilter,
    pub lib_books_limit: usize,
    pub lib_columns_open: bool,
    pub lib_filter_menu_open: bool,
    pub lib_filter_col: Option<HistCol>,
    pub lib_filter_input: Entity<TextInput>,
    pub lib_renaming_col: Option<u32>,
    pub lib_last_deleted_col: Option<hanstat::library_columns::Deleted>,
    pub lib_hovered_col_divider: Option<HistCol>,
    pub lib_col_resize_drag: Option<LibColResizeDrag>,
    pub lib_new_col_input: Entity<TextInput>,
    pub lib_new_col_type: FieldType,
    pub lib_editing_cell: Option<(String, u32)>,
    pub lib_cell_input: Entity<TextInput>,
    pub lib_selected_ids: HashSet<String>,
    pub lib_search: Entity<TextInput>,
    pub plan_settings: plan_core::Settings,
    pub plan_options_open: bool,
    pub reading_unit: ReadingUnit,
    pub reading_measure: ReadingMeasure,
    pub reading_anchor_day: Option<i32>,
    pub lib_vocab_stats: Option<LibraryVocabStats>,
    pub computed_plan: Option<ComputedPlan>,
    pub lib_stats_loading: bool,
    pub lib_stats_gen: u64,
    pub read_rule_gen: u64,

    // Book Analysis state
    pub book_tab: BookTab,
    pub book_word_search: Entity<TextInput>,
    pub book_char_search: Entity<TextInput>,
    pub book_sug_search: Entity<TextInput>,
    pub book_sug_selected: HashSet<String>,
    pub book_sim_cpm: Option<u32>,
    pub book_opts_book_id: Option<String>,
    pub book_opts_lang: hanstat::extract::LanguageChoice,
    pub book_opts_enc: hanstat::extract::EncodingChoice,
    pub book_opts_seg: Option<hanstat::segment::SegmenterKind>,
    pub goal_sound_text_input: Entity<TextInput>,
    pub goal_sound_synth_busy: bool,
    pub book_word_filter: WordFilter,
    pub book_words_limit: usize,
    pub book_chars_limit: usize,
    pub book_export_open: bool,
    pub book_more_open: bool,
    pub book_lookup: Option<(String, Vec<PopupGroup>)>,
    pub full_analysis: Option<FullBookAnalysis>,
    /// What the reader counts as known, per language.
    pub reader_knowledge: PerLang<Option<std::sync::Arc<hanstat::anki::Knowledge>>>,
    /// Library word counts per language, for the popup.
    pub lib_word_counts: PerLang<Option<std::sync::Arc<crate::dict_popup::WordCounts>>>,
    pub book_word_counts: Option<std::sync::Arc<crate::dict_popup::WordCounts>>,
    /// Counts the words marked by hand, so a result computed from an older
    /// state is told apart.
    pub known_rev: u64,
    pub user_names: HashSet<String>,
    pub book_analyzing: bool,
    pub book_analysis_gen: u64,
    pub default_segmenter: hanstat::segment::SegmenterKind,
    pub batch_status: Option<String>,
    pub batch_cancel: Option<Arc<AtomicBool>>,
    pub auto_refresh_done_key: Option<String>,
    pub style_auto_started: bool,

    // Reader state
    pub reader_theme_id: String,
    pub reader_layout: ReaderLayoutMode,
    /// The layout Chinese and Korean books open in (the one saved in the
    /// reader prefs and synced).
    pub reader_layout_main: ReaderLayoutMode,
    /// The layout Japanese books open in: vertical unless changed.
    pub reader_layout_ja: ReaderLayoutMode,
    pub reader_font_size: f32,
    pub reader_line_height: f32,
    pub reader_contents_open: bool,
    pub reader_contents_tab: ContentsTab,
    pub reader_aa_open: bool,
    pub reader_aa_tab: AaTab,
    pub reader_more_open: bool,
    pub reader_bar_hovered: bool,
    pub reader_search_open: bool,
    pub reader_search_input: Entity<TextInput>,
    pub reader_search_hits: Arc<Vec<SearchHit>>,
    pub reader_search_norm_query: Arc<Vec<char>>,
    pub reader_search_active_hit: Option<usize>,
    pub reader_search_panel: crate::search_panel::SearchPanel,
    /// Counts the jumps to a match.
    pub reader_search_jumps: u64,
    pub reader_search_placed: Option<crate::search_panel::Placed>,
    /// The jump whose match was last scrolled into view.
    pub reader_search_scrolled: u64,
    pub reader_search_rects: crate::search_panel::MatchRects,
    pub reader_search_searching: bool,
    pub reader_search_scroll: gpui::UniformListScrollHandle,
    pub reader_pending_search_jump: Option<PendingSearchJump>,
    pub reader_search_seq: u64,
    pub book_open_gen: u64,
    pub reader_scroll_list: Option<((String, usize, usize), gpui::ListState)>,
    pub reader_stats_open: bool,
    pub reader_tts_open: bool,
    pub tts_picker: Option<Vec<crate::tts_engine::chapters::ChapterChoice>>,
    pub audiobook_export: Option<AudiobookExportDialog>,
    audiobook_scan_task: Option<gpui::Task<()>>,
    pub chapter_audio: Arc<Vec<Option<crate::tts_engine::chapters::ChapterAudio>>>,
    chapter_audio_scan: Option<gpui::Task<()>>,
    pub reader_word_highlights: WordHighlightMode,
    pub reader_furigana: FuriganaMode,
    pub reader_peek_return: Option<ReaderPeekReturn>,
    /// Marks the words that were unknown at an earlier reading instead of today's.
    pub reader_then: Option<crate::reader_state::ReaderThen>,
    /// The last session whose lookups are being recorded.
    reader_watched: String,
    /// 16-entry navigation back stack for links, TOC/bookmark/passage/search jumps.
    pub reader_back_stack: Vec<ReaderPeekReturn>,
    pub reader_saved_search_input: Entity<TextInput>,
    pub reader_note_editor: Option<ReaderNoteEditor>,
    pub comic: Option<crate::comic_reader::ComicReader>,
    /// Counts up with every comic opened: only the last one is shown.
    pub comic_opening: u64,
    pub comics: crate::comics_tab::ComicsTab,
    /// Pictures to take off the graphics card.
    pub comic_retired: Vec<Arc<gpui::RenderImage>>,
    /// A comic left the window in full screen.
    pub comic_full_screen: bool,
    /// Text recognition was asked for before it was downloaded.
    pub comic_waits: bool,
    /// "Not now" for that download, until the app is closed.
    pub comic_later: bool,
    pub reader_note_input: Entity<TextInput>,
    pub reader_delete_confirm: Option<ReaderDeleteConfirm>,
    pub reader_font_script_override: Option<hanstat_reading_core::typeset::ScriptLang>,
    pub reader_tts_playing: bool,
    pub tts_pause_for_popup: bool,
    pub tts: TtsController,
    pub bookmarks: BookmarksStore,
    pub bottom_bar: BottomBarConfig,
    pub reader_timer: ReaderSessionTimer,
    pub session_summary_dialog: Option<SessionSummaryDialogData>,
    pub book_sessions_expanded: bool,
    pub reader_pages_cache_key: Option<ReaderPagesKey>,
    pub reader_pages_cache: Arc<Vec<PageSlice>>,
    pub pending_layout_para: Option<usize>,
    pub last_vertical_key: Option<(String, usize)>,
    pub last_vertical_total_pages: usize,
    pub last_vertical_para_pages: Vec<(usize, usize)>,
    pub last_vertical_para_byte_pages: Vec<(usize, std::ops::Range<usize>, usize)>,
    pub last_tts_scroll_para: Option<usize>,
    pub last_spoken_page: Option<crate::reader_state::SpokenPage>,
    pub vn_auto: crate::vn_art::AutoPlay,
    pub vn_art: crate::vn_art::StageArt,
    pub vn_slides_cache_key: Option<(String, usize, crate::vn::VnGrouping, bool)>,
    pub vn_slides_cache: Arc<Vec<crate::vn::VnSlide>>,
    pub vn_reveal_start: Option<Instant>,
    pub vn_card_hidden: bool,
    pub vn_backlog_open: bool,
    pub vn_click_down_pos: Option<(f32, f32)>,
    pub vn_click_had_selection: bool,
    pub reader_last_wheel_turn: Instant,
    pub reader_translation: Option<ReaderTranslation>,
    pub reader_translation_seq: u64,
    pub reader_revealed_spoilers: HashSet<(usize, usize)>,
    pub dict_engine: DictPopupEngine,
    pub dict_popup_view: Entity<crate::views::reader::DictPopupOverlay>,
    pub reader_hover_targets: crate::views::reader::ReaderModifierLookupTargets,
    pub dict_checking_updates: bool,
    pub dict_importing: bool,
    pub dict_updating_ids: HashSet<String>,
    pub dict_update_status: Option<String>,
    pub dict_expanded_id: Option<String>,
    pub pending_file_delete: Option<FileDelete>,
    pub dict_rank_edit_id: Option<String>,
    pub dict_rank_input: Entity<TextInput>,
    pub dict_tone_slot: usize,
    pub dict_tone_hex_input: Entity<TextInput>,
    pub anki_card_preview: Option<AnkiCardPreviewState>,
    pub vocab_all_search_input: Entity<TextInput>,
    pub vocab_learned_search_input: Entity<TextInput>,
    pub vocab_looked_search_input: Entity<TextInput>,
    pub vocab_all_scroll: gpui::UniformListScrollHandle,
    pub active_lookup: Option<ActiveLookup>,
    pub popup_children: Vec<ActiveLookup>,
    pub popup_collapsed_overrides: std::collections::HashMap<String, bool>,
    pub popup_open_folds: std::collections::HashMap<String, bool>,
    pub popup_show_all_groups: bool,
    pub popup_dismissed_at: Instant,
    pub popup_dwell_seq: u64,
    history_foreground: Option<bool>,
    history_lookup: Option<(Instant, String, Lang, String, String, String)>,
    pub popup_lookup_seq: u64,
    pub popup_lookup_latest: std::sync::Arc<std::sync::atomic::AtomicU64>,
    pub popup_child_lookup_seq: u64,
    pub popup_child_lookup_latest: std::sync::Arc<std::sync::atomic::AtomicU64>,
    /// Incremented whenever the active lookup at level `0..3` switches to a different word.
    pub popup_lookup_rev: [u64; 3],
    /// Incremented whenever visible rows inside level `0..3` change (collapse, fold, show-more).
    pub popup_layout_rev: [u64; 3],
    /// One bit per popup level the pointer is over. A bitmask, not a bool: gpui
    /// reports the child's hover-in before the parent's hover-out (bubble order),
    /// so a single flag ended up false while the pointer was on a nested popup.
    pub popup_hover_levels: u8,
    pub popup_last_text_pos: Option<gpui::Point<gpui::Pixels>>,
    pub popup_auto_hide_seq: u64,
    pub popup_auto_hide_armed: bool,
    pub lookup_key_close: crate::dict_popup::LookupKeyCloseTracker,
    pub popup_scan_seq: u64,
    pub dict_scan_delay_input: Entity<TextInput>,
    pub dict_hide_delay_input: Entity<TextInput>,
    /// The dictionary whose position is being typed in Settings > Dictionary.
    pub rp_percent_input: Entity<TextInput>,
    pub rp_min_count_input: Entity<TextInput>,
    pub aa_font_size_input: Entity<TextInput>,
    pub aa_popup_size_input: Entity<TextInput>,
    pub aa_line_height_input: Entity<TextInput>,
    pub aa_paragraph_spacing_input: Entity<TextInput>,
    pub aa_margins_input: Entity<TextInput>,
    pub settings_scroll: gpui::ScrollHandle,
    pub nested_list_scrolls:
        std::cell::RefCell<std::collections::HashMap<&'static str, gpui::UniformListScrollHandle>>,
    pub vocab_recompute_seq: u64,
    pub popup_unlisted_typed: std::collections::HashMap<String, (String, String)>,
    pub popup_unlisted_word: String,
    pub popup_unlisted_reading_input: Entity<TextInput>,
    pub popup_unlisted_def_input: Entity<TextInput>,
    pub popup_anki_dups: HashSet<(Lang, String)>,
    pub saved_words: HashSet<String>,
    pub saving_words: HashSet<String>,
    pub popup_anki_checked: HashSet<(Lang, String)>,
    pub popup_anki_adding: HashSet<(Lang, String)>,
    pub popup_anki_added: HashSet<(Lang, String)>,
    pub popup_anki_dup_seq: u64,
    pub anki_card_lang: Lang,
    pub anki_schema: AnkiSchema,
    pub anki_picker: Option<AnkiPicker>,
    pub anki_pending_model: PerLang<Option<String>>,
    pub anki_fields_open: bool,
    pub anki_markers_open: bool,
    pub anki_conn_open: bool,
    pub anki_marker_picker_idx: Option<usize>,
    pub anki_tags_input: Entity<TextInput>,
    pub anki_url_input: Entity<TextInput>,
    pub anki_key_input: Entity<TextInput>,
    pub anki_field_inputs: Vec<(String, Entity<TextInput>)>,
    pub chart_hovered_bar: Option<(&'static str, usize)>,
    pub chart_hovered_dot: Option<usize>,
    pub chart_hovered_cov: Option<(&'static str, usize)>,
    pub chart_hovered_running_book: Option<usize>,
    pub popup_resize_drag: Option<PopupResizeDrag>,
    pub popup_select: crate::popup_select::PopupSelect,
    pub popup_placed: Option<PlacedPopup>,
    pub reader_fonts: Vec<crate::fonts::ReaderFontFamily>,
    pub reader_fonts_scanned: bool,
    pub reader_font_dropdown: Option<crate::fonts::ReaderFontSlot>,
    pub chinese_ui_font_dropdown_open: bool,
    pub pending_delete_books: Option<Vec<(String, String)>>,
    pub pending_delete_all_devices: bool,
    pub custom_themes: Vec<crate::theme::CustomThemeSpec>,
    pub custom_theme_draft: crate::theme::CustomThemeSpec,
    pub custom_theme_editing_id: Option<String>,
    pub custom_theme_name_input: Entity<TextInput>,
    pub custom_theme_hex_input: Entity<TextInput>,
    pub custom_theme_active_slot: usize,
    pub reader_selection: Option<ReaderSelection>,
    pub reader_selecting: bool,
    pub reader_context_menu: Option<ReaderContextMenu>,

    // Settings / Vocab / Extra modals state
    pub settings_page: SettingsPage,
    pub storage_usage: Option<crate::diagnostics::Usage>,
    pub storage_busy: bool,
    pub crash_report: Option<String>,
    pub show_crash: bool,
    pub settings_dict_tab: DictSettingsTab,
    pub settings_anki_tab: AnkiSettingsTab,
    pub settings_about_tab: AboutTab,
    pub settings_tts_engine_open: bool,
    pub settings_models_open: [bool; 5],
    pub settings_dict_theme_open: bool,
    pub settings_dict_lang_open: Option<String>,
    pub settings_tts_lang_open: bool,
    pub anki_deck_search: Entity<TextInput>,
    pub anki_model_search: Entity<TextInput>,
    pub backup: crate::backup::State,
    pub saved_manager: crate::views::vocab_modal::SavedManager,
    pub vocab_page: VocabPage,
    pub vocab_lang: Lang,
    pub vocab_lang_menu_open: bool,
    pub vocab_zh_curriculum: ZhCurriculum,
    pub vocab_clear_armed: bool,
    pub names_clear_armed: bool,
    pub lib_diff_menu_open: bool,
    pub du_filters_open: bool,
    pub du_cookie_open: bool,
    pub forget_peer_armed: Option<String>,
    pub book_sug_limit: usize,
    pub anki_connect_status: Option<String>,
    pub anki_info: Option<hanstat::anki::CollectionInfo>,
    pub anki_error: Option<String>,
    pub anki_path_input: Entity<TextInput>,
    pub fold_trad_simp: bool,
    pub goal_draft_mins: u32,
    pub goal_draft_chars: u64,
    pub reset_stats_armed: bool,
    pub azure_key_input: Entity<TextInput>,
    pub azure_region_input: Entity<TextInput>,
    pub azure_live_voices: Vec<(String, String)>,
    pub system_voices_cache: Vec<hanstat::tts_core::system::SystemVoice>,
    pub sleep_timer_custom_input: Entity<TextInput>,
    pub hbook_export_include_book: bool,
    pub audio_dashboard: Option<crate::tts_engine::BookAudioDashboardInfo>,
    pub audio_dashboard_loading: bool,
    pub media_controls: Option<crate::media_controls::DesktopMediaControls>,
    pub media_controls_attempted: bool,
    pub goal_sound_resume_at: Option<Instant>,
    pub local_instruct_input: Entity<TextInput>,
    pub vd_name_input: Entity<TextInput>,
    pub vd_desc_input: Entity<TextInput>,
    pub vd_text_input: Entity<TextInput>,
    pub vd_lang: hanstat_reading_core::lang::Lang,
    pub vd_busy: bool,
    pub vd_sample: Option<(Vec<u8>, Vec<i16>, u64)>,
    pub voice_preview_stop: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    pub voice_preview_gen: u64,
    pub voice_preview_active: Option<String>,
    pub voice_preview_generating: bool,
    pub add_word_input: Entity<TextInput>,
    pub lookup_min_count: u32,
    pub lookup_hide_known: bool,
    pub model_downloading: Option<String>,
    pub wizard: crate::views::wizard::WizardState,
    pub data_dir_moving: Option<DataDirMoveState>,
    pub data_dir_error: Option<String>,
    pub update_status: Option<String>,
    pub pending_update: Option<hanstat::update::Release>,
    pub installed_update: Option<(hanstat::update::Version, String)>,
    pub update_checking: bool,
    pub update_installing: bool,
    pub update_install_stage: Option<UpdateInstallStage>,
    pub update_restart_after: bool,
    pub whats_new_since: Option<hanstat::update::Version>,
    pub capturing_shortcut: Option<String>,
    pub style_rater: Option<hanstat::style::Rater>,
    pub style_rater_status: Option<String>,
    pub style_recompute_at: Instant,
    pub reader_prefs: crate::reader_state::ReaderPrefs,
    pub sync_tab: SyncTab,
    /// What is unfolded in the Sync window.
    pub sync_open: std::collections::HashSet<String>,
    /// How many dictionaries are here, and their size.
    pub sync_dictionaries: Option<(usize, u64)>,
    pub lan_server: Option<LanSyncServer>,
    pub lan_error: Option<String>,
    pub dropbox_status: Option<String>,
    pub dropbox_ask_space: Option<hanstat::dict::sync_files::AskSpace>,
    pub dropbox_syncing: bool,
    pub dropbox_config: DropboxDesktopConfig,
    pub dropbox_cloud_books: Vec<CloudBookEntry>,
    pub dropbox_cloud_loading: bool,
    pub dropbox_cloud_busy_id: Option<String>,
    pub dropbox_last_auto_sync: Instant,
    pub dropbox_startup_done: bool,
    #[cfg(feature = "lastingtales")]
    pub lt: crate::lastingtales::LtState,
    #[cfg(feature = "lastingtales")]
    pub lt_last_reader_pos: Option<(String, u32)>,
    pub sync_conflicts: Vec<SyncConflict>,
    pub catalogue_tab: CatalogueTab,
    pub du_entries: Vec<DuEntry>,
    pub du_imported_books: std::collections::HashMap<(u64, bool), String>,
    pub du_downloading: std::collections::HashMap<(u64, bool), Arc<AtomicBool>>,
    pub duru_hide_imported: bool,
    pub du_audio_downloading: HashSet<u64>,
    pub du_covers: std::collections::HashMap<u64, Arc<RenderImage>>,
    pub du_covers_pending: HashSet<u64>,
    pub du_hide_imported: bool,
    pub du_loading: bool,
    pub du_show_signin: bool,
    pub du_email_input: Entity<TextInput>,
    pub du_password_input: Entity<TextInput>,
    pub du_cookie_input: Entity<TextInput>,
    pub du_search_input: Entity<TextInput>,
    pub du_level_filter: HashSet<String>,
    pub du_kind_filter: Option<&'static str>,
    pub du_sort: DuSort,
    pub du_estimates: std::collections::BTreeMap<u64, hanstat::duchinese_core::store::Estimate>,
    pub du_estimate_key: String,
    pub du_has_knowledge: bool,
    pub du_estimating_ids: HashSet<u64>,
    pub du_estimate_failed: std::collections::HashMap<u64, String>,
    pub du_estimate_paused: Option<String>,
    pub du_estimate_remaining: Option<usize>,
    pub du_estimate_all: bool,
    pub du_estimate_gen: u64,
    pub du_limit: usize,
    pub du_traditional: bool,
    /// Per-book state of the reader's 简/繁 switch (`script_view`).
    pub script_saved: crate::script_view::SavedState,
    pub du_translations: bool,
    pub du_with_audio: bool,
    pub slow_search: Entity<TextInput>,
    pub duru_search: Entity<TextInput>,
    pub slow_imported: std::collections::HashMap<String, String>,
    pub slow_episodes: Vec<SlowEpisode>,
    pub slow_loading: bool,
    pub slow_transcript_only: bool,
    pub slow_limit: usize,
    pub duru_tier_filter: Option<u8>,
    pub duru_selected: HashSet<u16>,
    pub duru_estimates: std::collections::HashMap<u16, DuruCoverageEstimate>,
    pub duru_estimating: HashSet<u16>,
    pub jj_input: Entity<TextInput>,
    pub jj_show_signin: bool,
    pub jj_email_input: Entity<TextInput>,
    pub jj_password_input: Entity<TextInput>,
    pub jj_code_input: Entity<TextInput>,
    pub jj_countdown: u64,
    pub jj_code_prompt: Option<(String, bool, Option<String>)>,
    pub jj_auth_tx: Option<std::sync::mpsc::Sender<JjwxcAuthCmd>>,
    pub jj_novel: Option<JjwxcNovelPreview>,
    pub jj_selected_chapters: HashSet<u32>,
    pub jj_include_notes: bool,
    pub jj_loading: bool,
    pub jj_signed_in: bool,
    pub jj_session_checked: bool,
    pub jj_checking_session: bool,
    pub jj_signing_in: bool,
    pub jj_downloading: bool,
    pub jj_download_progress: Option<(usize, usize, String)>,
    pub jj_download_stop: Arc<std::sync::atomic::AtomicBool>,
    pub jj_status_message: Option<(String, bool)>,
    pub quote_text: String,
    pub quote_book_title: String,
    pub quote_chapter_label: String,
    pub quote_title_input: Entity<TextInput>,
    pub quote_author_input: Entity<TextInput>,
    pub quote_date_input: Entity<TextInput>,
    pub quote_vertical: bool,
    pub quote_direction_follow: bool,
    pub quote_use_sans: bool,
    pub quote_font_name: Option<String>,
    pub quote_title_font_name: Option<String>,
    pub quote_show_chapter: bool,
    pub quote_show_date: bool,
    pub quote_show_seal: bool,
    pub quote_overflow: bool,
    pub quote_theme_id: String,
    pub quote_aspect: QuoteAspect,
    pub quote_preview: Option<(Arc<RenderImage>, f32, f32)>,
    pub quote_preview_key: String,
    pub report_dialog: Option<ReportDialog>,

    // Mascot & Goal Celebration state
    pub mascot_view: Entity<MascotOverlayView>,
    pub mascot_picker_lang: Option<Lang>,
    pub mascot_custom_lines: Vec<CustomMascotLine>,
    pub mascot_line_input: Entity<TextInput>,
    pub mascot_line_synth: bool,
    pub mascot_line_busy: bool,
    pub mascot_drag: Option<MascotDragState>,
    pub goal_was_met: bool,
    pub goal_celebrate_until: Option<Instant>,
    pub last_saved_bounds: Option<(i32, i32, i32, i32, bool)>,
    pub window_bounds_save_seq: u64,
    pub pending_initial_maximize_until: Option<Instant>,
    pub _window_bounds_sub: Option<Subscription>,

    // Toast feedback
    pub toast: Option<(String, Instant)>,
}

impl YeduApp {
    pub fn new(initial_route: Route, cx: &mut Context<Self>) -> Self {
        let focus_handle = cx.focus_handle();
        let is_fresh_install = hanstat::settings::Settings::is_fresh_install();
        let mut store = YeduStore::load();
        if !is_fresh_install && !store.settings.first_run_completed {
            // Existing profile created before the Setup Wizard existed: never interrupt,
            // and pre-seed prompted languages so only genuinely new languages prompt later.
            store.settings.first_run_completed = true;
            let existing_langs = store.book_langs();
            store.settings.mark_languages_prompted(existing_langs);
            let _ = store.settings.save();
        }
        if store.settings.mascot && store.settings.mascot_shuffle {
            store.settings.mascot_design =
                crate::mascot::pick_shuffled_design(store.settings.mascot_design);
            let _ = store.settings.save();
        }
        let plan_settings = store.plan_settings.clone();
        let dark_mode = store.settings.theme.is_dark(true);
        let init_reduce_motion = store.settings.reduce_motion;
        let init_default_segmenter = store.settings.segmenter_kind();
        let library_lang = store.settings.library_lang();
        let library_sort =
            LibrarySort::from_saved(store.settings.library_sort.as_deref(), &store.columns);
        let library_sort_asc =
            library_sort != LibrarySort::Recent && store.settings.library_sort_asc;
        let library_read = store
            .settings
            .library_read
            .unwrap_or_else(|| legacy_read_filter(&store.columns));
        let goal_draft_mins = store.summary.goal.map(|g| g.minutes).unwrap_or(30);
        let goal_draft_chars = store.summary.goal.map(|g| g.chars).unwrap_or(0);
        let reader_prefs = crate::reader_state::ReaderPrefs::load();
        // Loaded asynchronously after window open so Anki SQLite delta-copy (~450 ms) never blocks startup.
        let anki_info = None;
        let anki_saved = hanstat::anki::Settings::load().0;
        let init_fold_trad_simp = anki_saved.match_across_scripts;
        let init_anki_path = anki_saved
            .collection
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        let anki_path_input = cx.new(|cx| {
            let mut t = TextInput::new(
                "Path to collection.anki2 or Anki profile folder…",
                Some(Icon::FolderOpen),
                cx,
            );
            t.set_value(init_anki_path);
            t
        });
        let azure_key_input =
            cx.new(|cx| TextInput::new("Paste Azure Speech subscription key…", None, cx));
        let local_instruct_input =
            cx.new(|cx| TextInput::new("Style prompt (e.g. 用温柔平稳的语气朗读)…", None, cx));
        let vd_name_input =
            cx.new(|cx| TextInput::new("Voice name (e.g. Warm Narrator)…", None, cx));
        let vd_desc_input = cx.new(|cx| {
            TextInput::new(
                "Describe the voice (e.g. gentle young woman, clear Mandarin storyteller)…",
                None,
                cx,
            )
        });
        let vd_text_input = cx.new(|cx| {
            let mut t = TextInput::new("Sample sentence to speak…", None, cx);
            t.value = "夏夜的风轻轻吹过窗台，远处的灯火如同散落的星辰。".to_owned();
            t
        });
        let parent_for_add_word_change = cx.entity().downgrade();
        let parent_for_add_word_submit = cx.entity().downgrade();
        let parent_for_add_word_clear = cx.entity().downgrade();
        let add_word_input = cx.new(|cx| {
            TextInput::new("Search or add a word or name…", None, cx)
                .on_change(move |_, _, cx| {
                    let _ = parent_for_add_word_change.update(cx, |_, cx| cx.notify());
                })
                .on_submit(move |val, _, cx| {
                    let text = val.trim().to_owned();
                    if text.is_empty() {
                        return;
                    }
                    let added = parent_for_add_word_submit
                        .update(cx, |app, cx| match app.vocab_page {
                            VocabPage::Manual => {
                                app.add_vocab_manual_word(&text, app.vocab_lang, cx)
                            }
                            VocabPage::Names => app.add_vocab_name(&text, app.vocab_lang, cx),
                            _ => false,
                        })
                        .unwrap_or(false);
                    if added {
                        let parent_c = parent_for_add_word_clear.clone();
                        cx.spawn(async move |inp, cx| {
                            let _ = inp.update(cx, |inp, cx| {
                                inp.set_value("");
                                cx.notify();
                            });
                            let _ = parent_c.update(cx, |_, cx| cx.notify());
                        })
                        .detach();
                    }
                })
        });
        let lib_new_col_input = cx.new(|cx| TextInput::new("New column (e.g. Genre)…", None, cx));
        let lib_filter_input = cx.new(|cx| TextInput::new("Value, min..max, or days…", None, cx));
        let lib_cell_input = cx.new(|cx| TextInput::new("Value…", None, cx));
        let mascot_line_input = cx.new(|cx| {
            TextInput::new(
                "Type a custom line for your mascot (up to 50 chars)…",
                None,
                cx,
            )
        });
        let parent_for_qt = cx.entity().downgrade();
        let quote_title_input = cx.new(|cx| {
            TextInput::new("Book title…", None, cx).on_change(move |v, _, cx| {
                let s = v.to_owned();
                let _ = parent_for_qt.update(cx, |app, cx| {
                    app.quote_book_title = s;
                    cx.notify();
                });
            })
        });
        let parent_for_qa = cx.entity().downgrade();
        let quote_author_input = cx.new(|cx| {
            TextInput::new("Author (optional)…", None, cx).on_change(move |_, _, cx| {
                let _ = parent_for_qa.update(cx, |_, cx| cx.notify());
            })
        });
        let parent_for_qd = cx.entity().downgrade();
        let quote_date_input = cx.new(|cx| {
            TextInput::new("Date (optional, e.g. 2026-12-09)…", None, cx).on_change(
                move |_, _, cx| {
                    let _ = parent_for_qd.update(cx, |_, cx| cx.notify());
                },
            )
        });
        let dict_engine = DictPopupEngine::new_deferred();
        let dict_freq_sort = dict_engine.config.freq_sort.clone();
        cx.spawn(async move |this, cx| {
            let loaded = cx
                .background_executor()
                .spawn(async move {
                    crate::dict_popup::load_dict_engine_blocking(dict_freq_sort.as_deref())
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.dict_engine.install_loaded(loaded);
                cx.notify();
            });
        })
        .detach();
        let parent_for_atags = cx.entity().downgrade();
        let init_tags = dict_engine.config.anki.chinese.tags.clone();
        let anki_tags_input = cx.new(|cx| {
            let mut t = TextInput::new("Space-separated tags (e.g. yedu mining)…", None, cx)
                .on_change(move |v, _, cx| {
                    let s = v.to_owned();
                    let _ = parent_for_atags.update(cx, |app, cx| {
                        let lang = app.anki_card_lang;
                        app.dict_engine.config.anki.profile_mut(lang).tags = s;
                        app.dict_engine.save_config();
                        cx.notify();
                    });
                });
            t.value = init_tags;
            t
        });
        let parent_for_aurl = cx.entity().downgrade();
        let init_url = dict_engine.config.anki.url.clone();
        let anki_url_input = cx.new(|cx| {
            let mut t =
                TextInput::new("http://127.0.0.1:8765", None, cx).on_change(move |v, _, cx| {
                    let s = v.to_owned();
                    let _ = parent_for_aurl.update(cx, |app, cx| {
                        app.dict_engine.config.anki.url = s;
                        app.reset_anki_connection();
                        app.dict_engine.save_config();
                        app.invalidate_popup_anki_cache();
                        cx.notify();
                    });
                });
            t.value = init_url;
            t
        });
        let parent_for_akey = cx.entity().downgrade();
        let init_akey = dict_engine.config.anki.key.clone();
        let anki_key_input = cx.new(|cx| {
            let mut t = TextInput::new("Optional AnkiConnect API key…", None, cx).on_change(
                move |v, _, cx| {
                    let s = v.to_owned();
                    let _ = parent_for_akey.update(cx, |app, cx| {
                        app.dict_engine.config.anki.key = s;
                        app.reset_anki_connection();
                        app.dict_engine.save_config();
                        app.invalidate_popup_anki_cache();
                        cx.notify();
                    });
                },
            );
            t.value = init_akey;
            t
        });
        let parent_for_scan = cx.entity().downgrade();
        let init_scan_ms = dict_engine.config.scan_delay_ms.to_string();
        let dict_scan_delay_input = cx.new(|cx| {
            let mut t = TextInput::new("250", None, cx).on_change(move |v, _, cx| {
                if let Ok(ms) = v.trim().parse::<u32>() {
                    let clamped = ms.min(2000);
                    let _ = parent_for_scan.update(cx, |app, cx| {
                        app.dict_engine.config.scan_delay_ms = clamped;
                        app.dict_engine.save_config();
                        cx.notify();
                    });
                }
            });
            t.set_value(init_scan_ms);
            t
        });
        let parent_for_hide = cx.entity().downgrade();
        let init_hide_ms = dict_engine.config.hide_delay_ms.to_string();
        let dict_hide_delay_input = cx.new(|cx| {
            let mut t = TextInput::new("0", None, cx).on_change(move |v, _, cx| {
                if let Ok(ms) = v.trim().parse::<u32>() {
                    let clamped = ms.min(5000);
                    let _ = parent_for_hide.update(cx, |app, cx| {
                        app.dict_engine.config.hide_delay_ms = clamped;
                        app.dict_engine.save_config();
                        cx.notify();
                    });
                }
            });
            t.set_value(init_hide_ms);
            t
        });
        let parent_for_rpp = cx.entity().downgrade();
        let init_rp_pct = plan_settings.read_percent.to_string();
        let rp_percent_input = cx.new(|cx| {
            let mut t = TextInput::new("50", None, cx).on_change(move |v, _, cx| {
                if let Ok(pct) = v.trim().parse::<u8>() {
                    let clamped = pct.clamp(1, 100);
                    let _ = parent_for_rpp.update(cx, |app, cx| {
                        if app.plan_settings.read_percent != clamped {
                            app.plan_settings.read_percent = clamped;
                            app.on_read_rule_changed(200, cx);
                        }
                    });
                }
            });
            t.set_value(init_rp_pct);
            t
        });
        let parent_for_rpm = cx.entity().downgrade();
        let init_rp_min = plan_settings.read_min_count.to_string();
        let rp_min_count_input = cx.new(|cx| {
            let mut t = TextInput::new("3", None, cx).on_change(move |v, _, cx| {
                if let Ok(min_c) = v.trim().parse::<u32>() {
                    let clamped = min_c.clamp(1, 999);
                    let _ = parent_for_rpm.update(cx, |app, cx| {
                        if app.plan_settings.read_min_count != clamped {
                            app.plan_settings.read_min_count = clamped;
                            app.on_read_rule_changed(200, cx);
                        }
                    });
                }
            });
            t.set_value(init_rp_min);
            t
        });
        let parent_for_aafs = cx.entity().downgrade();
        let init_aa_fs = format!("{:.0}", reader_prefs.size.clamp(12.0, 40.0));
        let aa_font_size_input = cx.new(|cx| {
            let mut t = TextInput::new("22", None, cx).on_change(move |v, _, cx| {
                if let Ok(fs) = v.trim().parse::<f32>()
                    && (12.0..=40.0).contains(&fs)
                {
                    let _ = parent_for_aafs.update(cx, |app, cx| {
                        app.reader_font_size = fs;
                        app.save_reader_prefs();
                        app.close_all_popups();
                        cx.notify();
                    });
                }
            });
            t.set_value(init_aa_fs);
            t
        });
        let parent_for_aapop = cx.entity().downgrade();
        let init_aa_pop = format!(
            "{:.0}",
            dict_engine
                .config
                .font_size
                .unwrap_or(13.0)
                .clamp(10.0, 26.0)
        );
        let aa_popup_size_input = cx.new(|cx| {
            let mut t = TextInput::new("13", None, cx).on_change(move |v, _, cx| {
                if let Ok(fs) = v.trim().parse::<f32>()
                    && (10.0..=26.0).contains(&fs)
                {
                    let _ = parent_for_aapop.update(cx, |app, cx| {
                        app.dict_engine.config.font_size = Some(fs);
                        app.dict_engine.save_config();
                        app.notify_dict_popup(cx);
                        cx.notify();
                    });
                }
            });
            t.set_value(init_aa_pop);
            t
        });
        let parent_for_aalh = cx.entity().downgrade();
        let init_aa_lh = format!("{:.1}", reader_prefs.line_spacing.clamp(1.2, 2.6));
        let aa_line_height_input = cx.new(|cx| {
            let mut t = TextInput::new("1.8", None, cx).on_change(move |v, _, cx| {
                if let Ok(lh) = v.trim().parse::<f32>()
                    && (1.2..=2.6).contains(&lh)
                {
                    let _ = parent_for_aalh.update(cx, |app, cx| {
                        app.reader_line_height = (lh * 10.0).round() / 10.0;
                        app.save_reader_prefs();
                        app.close_all_popups();
                        cx.notify();
                    });
                }
            });
            t.set_value(init_aa_lh);
            t
        });
        let parent_for_aaps = cx.entity().downgrade();
        let init_aa_ps = reader_prefs
            .paragraph_spacing
            .map(|p| format!("{:.2}", p.clamp(0.0, 2.5)))
            .unwrap_or_default();
        let aa_paragraph_spacing_input = cx.new(|cx| {
            let mut t = TextInput::new("Auto", None, cx).on_change(move |v, _, cx| {
                let trimmed = v.trim();
                let parsed = if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("auto") {
                    Some(None)
                } else if let Ok(p) = trimmed.parse::<f32>()
                    && (0.0..=2.5).contains(&p)
                {
                    Some(Some((p * 100.0).round() / 100.0))
                } else {
                    None
                };
                if let Some(next_spacing) = parsed {
                    let _ = parent_for_aaps.update(cx, |app, cx| {
                        app.reader_prefs.paragraph_spacing = next_spacing;
                        app.save_reader_prefs();
                        app.close_all_popups();
                        cx.notify();
                    });
                }
            });
            t.set_value(init_aa_ps);
            t
        });
        let parent_for_aam = cx.entity().downgrade();
        let init_aa_m = format!("{:.1}", reader_prefs.margins.clamp(0.6, 1.6));
        let aa_margins_input = cx.new(|cx| {
            let mut t = TextInput::new("1.0", None, cx).on_change(move |v, _, cx| {
                if let Ok(m) = v.trim().parse::<f32>()
                    && (0.6..=1.6).contains(&m)
                {
                    let _ = parent_for_aam.update(cx, |app, cx| {
                        app.reader_prefs.margins = (m * 10.0).round() / 10.0;
                        app.save_reader_prefs();
                        app.close_all_popups();
                        cx.notify();
                    });
                }
            });
            t.set_value(init_aa_m);
            t
        });
        let mascot_custom_lines = load_custom_lines();
        let goal_was_met = store.summary.goal.is_some_and(|goal| {
            let today = store
                .summary
                .days
                .get(&store.summary.today)
                .copied()
                .unwrap_or_default();
            let goal_today = store.summary.goal_day(&today);
            let mins_ok =
                goal.minutes == 0 || goal_today.read_secs >= f64::from(goal.minutes) * 60.0;
            let chars_ok = goal.chars == 0 || goal_today.read_chars >= goal.chars;
            (goal.minutes > 0 || goal.chars > 0) && mins_ok && chars_ok
        });
        let custom_themes = crate::theme::load_custom_themes();
        let reader_theme_id =
            resolve_saved_reader_theme_id(&reader_prefs.theme, &custom_themes, dark_mode);
        let reader_layout = match reader_prefs.extra.get("view_mode").and_then(|v| v.as_str()) {
            Some("Scroll" | "scroll") => ReaderLayoutMode::ContinuousScroll,
            Some("VisualNovel" | "visual_novel") => ReaderLayoutMode::VisualNovel,
            _ if reader_prefs.vertical => ReaderLayoutMode::Vertical,
            _ if reader_prefs.spread => ReaderLayoutMode::TwoPageSpread,
            _ => ReaderLayoutMode::SinglePage,
        };
        let reader_font_size = reader_prefs.size.clamp(12.0, 40.0);
        let reader_line_height = reader_prefs.line_spacing.clamp(1.2, 2.6);
        let reader_word_highlights = resolve_saved_word_highlights(&reader_prefs.extra);
        let bottom_bar = reader_prefs.bottom_bar;
        let user_names: HashSet<String> = hanstat::load_user_dict().0.into_iter().collect();

        let initial_route = match initial_route {
            Route::Comics if !store.settings.comics => Route::Home,
            route => route,
        };
        let comics = crate::comics_tab::ComicsTab::new(&store.settings.comics_sort, cx);
        let parent_for_lib = cx.entity().downgrade();
        let lib_search = cx.new(|cx| {
            TextInput::new("Filter books by title…", Some(Icon::MagnifyingGlass), cx).on_change(
                move |_, _, cx| {
                    let _ = parent_for_lib.update(cx, |_, cx| cx.notify());
                },
            )
        });
        let parent_for_drank = cx.entity().downgrade();
        let dict_rank_input = cx.new(|cx| {
            TextInput::new("1", None, cx).on_change(move |_, _, cx| {
                let _ = parent_for_drank.update(cx, |_, cx| cx.notify());
            })
        });
        let parent_for_thex = cx.entity().downgrade();
        let dict_tone_hex_input = cx.new(|cx| {
            TextInput::new("#E64553", None, cx).on_change(move |v, _, cx| {
                if let Some(rgb) = crate::theme::parse_hex_rgb(v.trim()) {
                    let _ = parent_for_thex.update(cx, |app, cx| {
                        let mut cols = app.dict_engine.config.custom_tone_colors.unwrap_or([
                            [210, 15, 57],
                            [64, 160, 43],
                            [30, 102, 245],
                            [136, 57, 239],
                        ]);
                        let slot = app.dict_tone_slot.min(3);
                        cols[slot] = rgb;
                        app.dict_engine.config.custom_tone_colors = Some(cols);
                        app.dict_engine.save_config();
                        cx.notify();
                    });
                }
            })
        });
        let parent_for_vall = cx.entity().downgrade();
        let vocab_all_search_input = cx.new(|cx| {
            TextInput::new("Search all known words…", Some(Icon::MagnifyingGlass), cx).on_change(
                move |_, _, cx| {
                    let _ = parent_for_vall.update(cx, |_, cx| cx.notify());
                },
            )
        });
        let parent_for_vlrn = cx.entity().downgrade();
        let vocab_learned_search_input = cx.new(|cx| {
            TextInput::new("Filter learned words…", Some(Icon::MagnifyingGlass), cx).on_change(
                move |_, _, cx| {
                    let _ = parent_for_vlrn.update(cx, |_, cx| cx.notify());
                },
            )
        });
        let parent_for_vlk = cx.entity().downgrade();
        let vocab_looked_search_input = cx.new(|cx| {
            TextInput::new("Filter looked-up words…", Some(Icon::MagnifyingGlass), cx).on_change(
                move |_, _, cx| {
                    let _ = parent_for_vlk.update(cx, |_, cx| cx.notify());
                },
            )
        });
        let parent_for_words = cx.entity().downgrade();
        let book_word_search = cx.new(|cx| {
            TextInput::new("Filter words…", Some(Icon::MagnifyingGlass), cx).on_change(
                move |_, _, cx| {
                    let _ = parent_for_words.update(cx, |_, cx| cx.notify());
                },
            )
        });
        let parent_for_chars = cx.entity().downgrade();
        let book_char_search = cx.new(|cx| {
            TextInput::new("Filter characters…", Some(Icon::MagnifyingGlass), cx).on_change(
                move |_, _, cx| {
                    let _ = parent_for_chars.update(cx, |_, cx| cx.notify());
                },
            )
        });
        let parent_for_sug = cx.entity().downgrade();
        let book_sug_search = cx.new(|cx| {
            TextInput::new("Filter suggested names…", Some(Icon::MagnifyingGlass), cx).on_change(
                move |_, _, cx| {
                    let _ = parent_for_sug.update(cx, |_, cx| cx.notify());
                },
            )
        });
        let saved_goal_text = rs::with(|st| st.settings.goal_sound_text.clone());
        let goal_sound_text_input = cx.new(|cx| {
            let mut ti = TextInput::new("Custom daily-goal cheer text…", None, cx);
            if !saved_goal_text.is_empty() {
                ti.set_value(saved_goal_text);
            }
            ti
        });
        let parent_for_anki_decks = cx.entity().downgrade();
        let anki_deck_search = cx.new(|cx| {
            TextInput::new("Filter decks…", Some(Icon::MagnifyingGlass), cx).on_change(
                move |_, _, cx| {
                    let _ = parent_for_anki_decks.update(cx, |_, cx| cx.notify());
                },
            )
        });
        let parent_for_anki_models = cx.entity().downgrade();
        let anki_model_search = cx.new(|cx| {
            TextInput::new("Filter note types…", Some(Icon::MagnifyingGlass), cx).on_change(
                move |_, _, cx| {
                    let _ = parent_for_anki_models.update(cx, |_, cx| cx.notify());
                },
            )
        });
        let parent_for_reader_search = cx.entity().downgrade();
        let reader_search_input = cx.new(|cx| {
            TextInput::new("Search in book…", Some(Icon::MagnifyingGlass), cx).on_change(
                move |q, _, cx| {
                    let query = q.to_owned();
                    let _ = parent_for_reader_search.update(cx, |app, cx| {
                        app.schedule_reader_search(query, cx);
                    });
                },
            )
        });
        let parent_for_saved_search = cx.entity().downgrade();
        let reader_saved_search_input = cx.new(|cx| {
            TextInput::new("Filter saved items…", Some(Icon::MagnifyingGlass), cx).on_change(
                move |_, _, cx| {
                    let _ = parent_for_saved_search.update(cx, |_, cx| cx.notify());
                },
            )
        });
        let parent_for_note_input = cx.entity().downgrade();
        let reader_note_input = cx.new(|cx| {
            TextInput::new("Add a private note…", None, cx).on_change(move |_, _, cx| {
                let _ = parent_for_note_input.update(cx, |_, cx| cx.notify());
            })
        });
        let azure_region_input =
            cx.new(|cx| TextInput::new("Azure region (e.g. eastus, westeurope)…", None, cx));
        let sleep_timer_custom_input = cx.new(|cx| TextInput::new("Minutes (1–180)…", None, cx));

        let parent_for_jj = cx.entity().downgrade();
        let jj_input = cx.new(|cx| {
            TextInput::new(
                "Paste JJWXC novel URL or ID…",
                Some(Icon::MagnifyingGlass),
                cx,
            )
            .on_change(move |_, _, cx| {
                let _ = parent_for_jj.update(cx, |_, cx| cx.notify());
            })
        });
        let jj_email_input = cx.new(|cx| TextInput::new("JJWXC username or email…", None, cx));
        let jj_password_input = cx.new(|cx| TextInput::new("Password…", None, cx));
        let jj_code_input = cx.new(|cx| TextInput::new("6-digit verification code…", None, cx));
        let du_email_input = cx.new(|cx| TextInput::new("DuChinese email…", None, cx));
        let du_password_input = cx.new(|cx| TextInput::new("Password…", None, cx));
        let du_cookie_input =
            cx.new(|cx| TextInput::new("Or paste _reader-server_session cookie…", None, cx));
        let mut search_field = |label: &'static str| {
            let parent = cx.entity().downgrade();
            cx.new(|cx| {
                TextInput::new(label, Some(Icon::MagnifyingGlass), cx).on_change(move |_, _, cx| {
                    let _ = parent.update(cx, |_, cx| cx.notify());
                })
            })
        };
        let slow_search = search_field("Search episodes or categories…");
        let duru_search = search_field("Search titles or credits…");
        let parent_for_du_search = cx.entity().downgrade();
        let du_search_input = cx.new(|cx| {
            TextInput::new("Filter DuChinese titles…", Some(Icon::MagnifyingGlass), cx).on_change(
                move |_, _, cx| {
                    let _ = parent_for_du_search.update(cx, |_, cx| cx.notify());
                },
            )
        });
        // Start instantly with bundled font; scan all system CJK fonts in parallel off-thread.
        let reader_fonts = crate::fonts::initial_bundled_fonts();
        cx.spawn(async move |this, cx| {
            let scanned = cx
                .background_executor()
                .spawn(async { crate::fonts::scan_disk_cjk_fonts_bg() })
                .await;
            let _ = this.update(cx, |app, cx| {
                let mut fams = crate::fonts::finalize_scanned_fonts(scanned, cx);
                crate::fonts::ensure_prefs_fonts_loaded(&app.reader_prefs, &mut fams, cx);
                if let Some(ref zh_ui) = app.store.settings.chinese_ui_font {
                    let _ = crate::fonts::ensure_reader_font_loaded(&mut fams, zh_ui, cx);
                }
                app.reader_fonts = fams;
                app.reader_fonts_scanned = true;
                cx.notify();
            });
        })
        .detach();
        let custom_theme_draft = crate::theme::CustomThemeSpec::default();
        let parent_for_ct = cx.entity().downgrade();
        let custom_theme_name_input = cx.new(|cx| {
            TextInput::new("Theme name…", None, cx).on_change(move |v, _, cx| {
                let s = v.to_owned();
                let _ = parent_for_ct.update(cx, |app, cx| {
                    app.custom_theme_draft.name = s;
                    cx.notify();
                });
            })
        });
        let parent_for_cthex = cx.entity().downgrade();
        let custom_theme_hex_input = cx.new(|cx| {
            TextInput::new("#rrggbb", None, cx).on_change(move |v, _, cx| {
                let s = v.trim().to_owned();
                if crate::theme::parse_hex_u32(&s).is_some() {
                    let formatted = if s.starts_with('#') {
                        s.to_lowercase()
                    } else {
                        format!("#{}", s.to_lowercase())
                    };
                    let _ = parent_for_cthex.update(cx, |app, cx| {
                        app.set_custom_theme_slot_hex(app.custom_theme_active_slot, formatted);
                        cx.notify();
                    });
                }
            })
        });

        // Load TTS config (Azure DPAPI key + Qwen model check) and saved bookmarks/passages
        // asynchronously off the UI thread so startup never blocks on Credential Manager or disk.
        cx.spawn(async move |this, cx| {
            let (tts_cfg, bookmarks, saved_words) = cx
                .background_executor()
                .spawn(async move {
                    (
                        crate::tts_engine::TtsConfig::load(),
                        crate::reader_state::BookmarksStore::load(),
                        crate::saved_words::words(),
                    )
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.tts_pause_for_popup = tts_cfg.pause_for_popup;
                match saved_words {
                    Ok(words) => app.saved_words.extend(words),
                    Err(e) => app.push_toast(format!("Could not load saved words: {e}"), cx),
                }
                let init_instruct = tts_cfg.local_instruct.clone();
                let init_region = tts_cfg.region.clone();
                let init_slot_lang = tts_cfg.active_slot.lang();
                let cached_az =
                    crate::tts_engine::load_cached_azure_voices(&init_region, init_slot_lang);
                app.tts.apply_loaded_config(tts_cfg);
                if !cached_az.is_empty() {
                    app.azure_live_voices = cached_az;
                }
                app.azure_region_input.update(cx, |inp, cx| {
                    inp.set_value(init_region);
                    cx.notify();
                });
                app.local_instruct_input.update(cx, |inp, cx| {
                    inp.set_value(init_instruct);
                    cx.notify();
                });
                if app.bookmarks.bookmarks.is_empty() && app.bookmarks.passages.is_empty() {
                    app.bookmarks = bookmarks;
                } else {
                    for (k, v) in bookmarks.bookmarks {
                        app.bookmarks.bookmarks.entry(k).or_insert(v);
                    }
                    for (k, v) in bookmarks.passages {
                        app.bookmarks.passages.entry(k).or_insert(v);
                    }
                }
                cx.notify();
            });
        })
        .detach();

        let parent_for_mascot = cx.entity().downgrade();
        let mascot_view = cx.new(|_| MascotOverlayView::new(parent_for_mascot));
        let parent_for_popup = cx.entity().downgrade();
        let dict_popup_view =
            cx.new(|_| crate::views::reader::DictPopupOverlay::new(parent_for_popup));

        // Dedicated adaptive mascot animation loop: polls at ~25–30 FPS during
        // voice lip-sync and hops, and idles with zero repaints when static,
        // notifying ONLY `mascot_view` so `YeduApp::render` never re-runs.
        cx.spawn(async move |this, cx| {
            while let Ok(wait) = this.update(cx, |app, cx| {
                let cheering = app.mascot_view.read(cx).state.is_cheering();
                let in_settings = app.active_modal == Some(ActiveModal::Settings);
                let visible = app.store.settings.mascot
                    && (in_settings
                        || !app.is_reading()
                        || app.store.settings.mascot_in_reader
                        || cheering);
                if !visible {
                    app.mascot_view.update(cx, |mv, _| {
                        mv.state.hush();
                    });
                    return Duration::from_millis(200);
                }
                let settings = app.store.settings.clone();
                app.mascot_view.update(cx, |mv, cx| {
                    let (dirty, next_wait) = mv.state.advance(&settings);
                    if dirty {
                        cx.notify();
                    }
                    next_wait
                })
            }) {
                cx.background_executor().timer(wait).await;
            }
        })
        .detach();

        // Background 8 Hz reader/TTS/LAN/timer ticker.
        cx.spawn(async move |this, cx| {
            let mut subtick: u8 = 0;
            let mut last_batch = None;
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(125))
                    .await;
                subtick = subtick.wrapping_add(1);
                let is_second = subtick.is_multiple_of(8);
                let keep_going = this
                    .update(cx, |app, cx| {
                        let mut changed = false;
                        let celebrating =
                            app.goal_celebrate_until.is_some_and(|u| Instant::now() < u);
                        if celebrating {
                            if !app.store.settings.mascot {
                                app.mascot_view.update(cx, |mv, _| {
                                    mv.state.frame = mv.state.frame.wrapping_add(1);
                                });
                            }
                            changed = true;
                        }
                        if app.vn_auto.running {
                            app.tick_vn_auto(cx);
                        }
                        if app.route == Route::Reader {
                            if subtick.is_multiple_of(4)
                                && let Some(batch) = &app.tts.batch
                            {
                                let snapshot = batch.snapshot();
                                if last_batch.as_ref() != Some(&snapshot) {
                                    if snapshot.2
                                        && (app.reader_contents_open || app.tts_picker.is_some())
                                    {
                                        app.refresh_chapter_audio(cx);
                                    }
                                    last_batch = Some(snapshot);
                                    changed |= app.reader_tts_open;
                                }
                            }
                            // Auto-resume Read Aloud after goal celebration chime/voice finishes.
                            if let Some(resume_at) = app.goal_sound_resume_at
                                && Instant::now() >= resume_at
                            {
                                app.goal_sound_resume_at = None;
                                app.tts.set_goal_sound_pause(false);
                                changed = true;
                            }
                            // Process OS media controls (Windows SMTC / macOS Now Playing / Linux MPRIS).
                            let media_actions = app
                                .media_controls
                                .as_ref()
                                .map(|mc| mc.drain_actions())
                                .unwrap_or_default();
                            for action in media_actions {
                                match action {
                                    crate::media_controls::MediaAction::Play => {
                                        if app.tts.is_active() {
                                            app.tts.set_paused(false);
                                        } else {
                                            app.toggle_reader_tts(cx);
                                        }
                                    }
                                    crate::media_controls::MediaAction::Pause => {
                                        app.tts.set_paused(true);
                                    }
                                    crate::media_controls::MediaAction::Toggle => {
                                        app.toggle_reader_tts(cx);
                                    }
                                    crate::media_controls::MediaAction::Next => {
                                        app.tts.step_sentence(1);
                                    }
                                    crate::media_controls::MediaAction::Previous => {
                                        app.tts.step_sentence(-1);
                                    }
                                    crate::media_controls::MediaAction::Stop => {
                                        app.tts.stop();
                                        app.reader_tts_playing = false;
                                    }
                                }
                                changed = true;
                            }
                            // Automatic chapter advance when Read Aloud reaches end of chapter.
                            if app.tts.take_chapter_finished()
                                && let Some(next_ch) = app.next_non_empty_chapter_idx()
                            {
                                app.jump_reader_chapter(next_ch, false, cx);
                                app.start_reader_tts_from_chapter_start(cx);
                                changed = true;
                            }
                            let active = app.tts.is_playing();
                            let tts_any = app.tts.is_active();
                            if active != app.reader_tts_playing || tts_any {
                                app.reader_tts_playing = active;
                                changed = true;
                            }
                            if let Some(mc) = app.media_controls.as_mut() {
                                let (book_t, ch_t) = app
                                    .store
                                    .open_book
                                    .as_ref()
                                    .map(|b| {
                                        let ch = b
                                            .chapters
                                            .get(b.current_chapter)
                                            .map(|c| c.label.as_str())
                                            .unwrap_or("");
                                        (b.title.as_str(), ch)
                                    })
                                    .unwrap_or(("", ""));
                                let src_lbl = app.tts.active_source_label().unwrap_or_default();
                                mc.sync_state(tts_any, active, book_t, ch_t, &src_lbl);
                            }
                            // VN typewriter reveal tick (fallback cleanup if timer stopped)
                            if app.reader_layout == ReaderLayoutMode::VisualNovel
                                && app.vn_reveal_start.is_some()
                                && !app.vn_is_revealing()
                            {
                                app.vn_reveal_start = None;
                                changed = true;
                            }
                            // Read Aloud auto-follow across all layouts
                            if active && let Some(tts_idx) = app.tts.current_para() {
                                match app.reader_layout {
                                    ReaderLayoutMode::VisualNovel => {
                                        if !app.reader_prefs.vn.voice_on_step
                                            && !app.vn_auto.running
                                            && let Some(open) = &mut app.store.open_book
                                            && tts_idx < app.vn_slides_cache.len()
                                            && tts_idx != open.current_page
                                        {
                                            open.current_page = tts_idx;
                                            app.vn_reveal_start = None;
                                            changed = true;
                                        }
                                    }
                                    ReaderLayoutMode::SinglePage
                                    | ReaderLayoutMode::TwoPageSpread
                                    | ReaderLayoutMode::Vertical => {
                                        changed |= app.follow_spoken_page(tts_idx);
                                    }
                                    ReaderLayoutMode::ContinuousScroll => {
                                        if app.last_tts_scroll_para != Some(tts_idx)
                                            && let Some(open) = &app.store.open_book
                                            && let Some(ch) =
                                                open.chapters.get(open.current_chapter)
                                            && let Some(bi) = ch.blocks.iter().position(|b| {
                                                matches!(
                                                    b,
                                                    crate::store::ChapterBlock::Paragraph {
                                                        para_idx,
                                                        ..
                                                    } if *para_idx == tts_idx
                                                )
                                            })
                                            && let Some((_, ls)) = &app.reader_scroll_list
                                        {
                                            ls.scroll_to_reveal_item(bi + 1);
                                            app.last_tts_scroll_para = Some(tts_idx);
                                            changed = true;
                                        }
                                    }
                                }
                            } else if !active {
                                app.last_tts_scroll_para = None;
                                app.last_spoken_page = None;
                            }
                        }
                        if app.store.settings.mascot
                            && app.store.settings.mascot_shuffle
                            && app.store.settings.mascot_shuffle_every > 0
                            && app.mascot_last_shuffle.elapsed()
                                >= Duration::from_secs(
                                    app.store.settings.mascot_shuffle_every as u64 * 60,
                                )
                        {
                            app.store.settings.mascot_design = crate::mascot::pick_shuffled_design(
                                app.store.settings.mascot_design,
                            );
                            let _ = app.store.settings.save();
                            app.mascot_last_shuffle = Instant::now();
                            changed = true;
                        }
                        if subtick.is_multiple_of(2) && app.poll_lan_sync(cx) {
                            changed = true;
                        }
                        // How far a Dropbox sync is.
                        if subtick.is_multiple_of(4)
                            && app.active_modal == Some(ActiveModal::Sync)
                            && (app.dropbox_syncing
                                || app.dropbox_cloud_busy_id.is_some()
                                || app
                                    .lan_server
                                    .as_ref()
                                    .is_some_and(|s| s.pairing.is_some() || s.activity.is_some()))
                        {
                            changed = true;
                        }
                        if subtick.is_multiple_of(2) && app.poll_lastingtales(cx) {
                            changed = true;
                        }
                        #[cfg(feature = "lastingtales")]
                        if app.route == Route::Reader
                            && app.reader_peek_return.is_none()
                            && let Some(b) = &app.store.open_book
                        {
                            let cur = (b.id.clone(), b.current_chapter as u32);
                            if let Some((prev_id, prev_sp)) = &app.lt_last_reader_pos
                                && prev_id == &cur.0
                                && *prev_sp != cur.1
                            {
                                let (bid, sp) = (cur.0.clone(), cur.1);
                                app.lt_on_chapter_change(&bid, sp);
                            }
                            app.lt_last_reader_pos = Some(cur);
                        }
                        if is_second {
                            let date = hanstat::reading_stats::local_now().date();
                            if date != app.local_date {
                                app.local_date = date;
                                changed = true;
                            }
                            app.maybe_auto_sync_dropbox(cx);
                            if app.route == Route::Reader {
                                for sentence in app.tts.drain_completed_sentences() {
                                    app.record_audio(sentence);
                                }
                                if app.reader_layout == ReaderLayoutMode::ContinuousScroll {
                                    app.sync_continuous_scroll_chars(false);
                                }
                                let menus = app.active_modal.is_some()
                                    || app.reader_contents_open
                                    || app.reader_aa_open
                                    || app.reader_search_open
                                    || app.reader_stats_open
                                    || app.reader_tts_open;
                                let idle_mins = rs::with(|st| st.settings.idle_mins);
                                let prev_secs = app.reader_timer.active_secs as u64;
                                let prev_cpm = app.reader_timer.cpm().map(|v| v.round() as u64);
                                let prev_idle = app.reader_timer.idle_paused;
                                let prev_paused =
                                    app.reader_timer.paused || app.reader_timer.idle_paused;
                                if (!app.reader_timer.paused
                                    && !app.reader_timer.idle_paused
                                    && !menus
                                    && app.reader_peek_return.is_none())
                                    || app.reader_tts_playing
                                {
                                    let prog = app.current_open_book_progress();
                                    app.reader_timer
                                        .ensure_started(crate::store::now_unix(), prog);
                                    // Lookups are recorded from here on, so none can be told from "not recorded".
                                    if app.reader_watched != app.reader_timer.session_id
                                        && let Some(b) = &app.store.open_book
                                    {
                                        app.reader_watched = app.reader_timer.session_id.clone();
                                        hanstat::progress_history::event(
                                            "watch",
                                            b.lang.tag(),
                                            "",
                                            &b.id,
                                            &app.reader_watched,
                                            serde_json::json!({}),
                                        );
                                    }
                                }
                                app.reader_timer.tick(
                                    menus,
                                    app.reader_peek_return.is_some(),
                                    app.reader_tts_playing,
                                    idle_mins,
                                );
                                let cur_secs = app.reader_timer.active_secs as u64;
                                let cur_cpm = app.reader_timer.cpm().map(|v| v.round() as u64);
                                let cur_paused =
                                    app.reader_timer.paused || app.reader_timer.idle_paused;
                                let just_idled = !prev_idle && app.reader_timer.idle_paused;
                                if just_idled
                                    || app.reader_timer.last_flush_at.elapsed()
                                        >= Duration::from_secs(30)
                                {
                                    app.sync_live_reading_session();
                                }
                                // Only repaint Reader when pause state, displayed session time, or live CPM changes.
                                let time_display_changed = cur_secs != prev_secs
                                    && (app.reader_stats_open
                                        || (app.bottom_bar.session_time
                                            && (cur_secs < 60 || cur_secs / 60 != prev_secs / 60)));
                                let speed_display_changed =
                                    app.bottom_bar.session_speed && cur_cpm != prev_cpm;
                                if cur_paused != prev_paused
                                    || time_display_changed
                                    || speed_display_changed
                                {
                                    changed = true;
                                }
                            }
                            if app.poll_style_rater(cx) {
                                changed = true;
                            }
                            if app.check_goal_celebration(cx) {
                                changed = true;
                            }
                            if app
                                .pending_book_undo
                                .as_ref()
                                .is_some_and(|u| Instant::now() >= u.until)
                            {
                                app.finalize_pending_book_undo(cx);
                                changed = true;
                            }
                            if app
                                .toast
                                .as_ref()
                                .is_some_and(|(_, until)| Instant::now() >= *until)
                            {
                                app.toast = None;
                                changed = true;
                            }
                        }
                        if changed {
                            cx.notify();
                        }
                    })
                    .is_ok();
                if !keep_going {
                    break;
                }
            }
        })
        .detach();

        // Pre-warm Jieba and cached Sudachi off the UI thread so the first reader
        // frame or hover never stalls.
        cx.background_executor()
            .spawn(async {
                crate::reader_state::prewarm_reader_jieba();
                hanstat::japanese::prewarm();
            })
            .detach();

        let catalogue: CataloguePrefs =
            hanstat::saver::load_json(&CataloguePrefs::path()).unwrap_or_default();
        let du_enabled = store.settings.duchinese.enabled;
        let du_traditional = store.settings.duchinese.traditional;
        let du_translations = store.settings.duchinese.translations;
        let du_with_audio = store.settings.duchinese.audio;
        let du_estimate_all = store.settings.duchinese.fit_all;
        let parent_for_unlisted_r = cx.entity().downgrade();
        let popup_unlisted_reading_input = cx.new(|cx| {
            TextInput::new("Custom reading (optional)…", None, cx).on_change(move |v, _, cx| {
                let s = v.to_owned();
                let _ = parent_for_unlisted_r.update(cx, |app, _| {
                    if !app.popup_unlisted_word.is_empty() {
                        let entry = app
                            .popup_unlisted_typed
                            .entry(app.popup_unlisted_word.clone())
                            .or_default();
                        entry.0 = s;
                    }
                });
            })
        });
        let parent_for_unlisted_d = cx.entity().downgrade();
        let popup_unlisted_def_input = cx.new(|cx| {
            TextInput::new("Custom definition (optional)…", None, cx).on_change(move |v, _, cx| {
                let s = v.to_owned();
                let _ = parent_for_unlisted_d.update(cx, |app, _| {
                    if !app.popup_unlisted_word.is_empty() {
                        let entry = app
                            .popup_unlisted_typed
                            .entry(app.popup_unlisted_word.clone())
                            .or_default();
                        entry.1 = s;
                    }
                });
            })
        });

        let mut app = Self {
            focus_handle,
            store,
            dark_mode,
            system_dark: dark_mode,
            reduce_motion: init_reduce_motion,
            mascot_last_shuffle: Instant::now(),
            local_date: hanstat::reading_stats::local_now().date(),
            home_snow: None,
            route: initial_route,
            progress: crate::views::progress::ProgressState::new(library_lang, cx),
            reader_return_route: Route::Home,
            route_epoch: 1,
            open_menu: None,
            active_modal: None,
            modal_return: None,
            modal_epoch: 1,
            home_hovered_cover: None,
            home_cover_menu: None,
            stats_book_menu: None,
            reset_book_confirm: None,
            duplicate_book: None,
            comic_epub: None,
            reading_dates: None,
            book_series_edit: None,
            pending_book_undo: None,
            library_tab: LibraryTab::Books,
            library_stats_sub: LibraryStatsSub::Collection,
            library_lang,
            library_all_langs: false,
            library_diff_filter: None,
            library_sort,
            library_sort_asc,
            library_read,
            lib_books_limit: 200,
            lib_columns_open: false,
            lib_filter_menu_open: false,
            lib_filter_col: None,
            lib_filter_input,
            lib_renaming_col: None,
            lib_last_deleted_col: None,
            lib_hovered_col_divider: None,
            lib_col_resize_drag: None,
            lib_new_col_input,
            lib_new_col_type: FieldType::Text,
            lib_editing_cell: None,
            lib_cell_input,
            lib_selected_ids: HashSet::new(),
            lib_search,
            plan_settings,
            plan_options_open: false,
            reading_unit: ReadingUnit::All,
            reading_measure: ReadingMeasure::Time,
            reading_anchor_day: None,
            lib_vocab_stats: None,
            computed_plan: None,
            lib_stats_loading: false,
            lib_stats_gen: 0,
            read_rule_gen: 0,
            book_tab: BookTab::Overview,
            book_word_search,
            book_char_search,
            book_sug_search,
            book_sug_selected: HashSet::new(),
            book_sim_cpm: None,
            book_opts_book_id: None,
            book_opts_lang: hanstat::extract::LanguageChoice::Auto,
            book_opts_enc: hanstat::extract::EncodingChoice::Auto,
            book_opts_seg: None,
            goal_sound_text_input,
            goal_sound_synth_busy: false,
            book_word_filter: WordFilter::All,
            book_words_limit: 250,
            book_chars_limit: 250,
            book_export_open: false,
            book_more_open: false,
            book_lookup: None,
            full_analysis: None,
            reader_knowledge: PerLang::default(),
            known_rev: 0,
            lib_word_counts: PerLang::default(),
            book_word_counts: None,
            user_names,
            book_analyzing: false,
            book_analysis_gen: 0,
            default_segmenter: init_default_segmenter,
            batch_status: None,
            batch_cancel: None,
            auto_refresh_done_key: None,
            style_auto_started: false,
            reader_theme_id,
            reader_layout,
            reader_layout_main: reader_layout,
            reader_layout_ja: reader_prefs
                .extra
                .get("layout_ja")
                .and_then(|v| v.as_str())
                .and_then(layout_from_name)
                .unwrap_or(ReaderLayoutMode::Vertical),
            reader_font_size,
            reader_line_height,
            reader_contents_open: false,
            reader_contents_tab: ContentsTab::Chapters,
            reader_aa_open: false,
            reader_aa_tab: AaTab::Layout,
            reader_more_open: false,
            reader_bar_hovered: false,
            reader_search_open: false,
            reader_search_input,
            reader_search_hits: Arc::new(Vec::new()),
            reader_search_norm_query: Arc::new(Vec::new()),
            reader_search_active_hit: None,
            reader_search_panel: Default::default(),
            reader_search_jumps: 0,
            reader_search_placed: None,
            reader_search_scrolled: 0,
            reader_search_rects: Default::default(),
            reader_search_searching: false,
            reader_search_scroll: gpui::UniformListScrollHandle::new(),
            reader_pending_search_jump: None,
            reader_search_seq: 0,
            book_open_gen: 0,
            reader_scroll_list: None,
            reader_stats_open: false,
            reader_tts_open: false,
            tts_picker: None,
            audiobook_export: None,
            audiobook_scan_task: None,
            chapter_audio: Arc::default(),
            chapter_audio_scan: None,
            reader_word_highlights,
            reader_furigana: FuriganaMode::from_pref(
                reader_prefs
                    .extra
                    .get("ja_furigana")
                    .and_then(|v| v.as_str()),
            ),
            reader_peek_return: None,
            reader_then: None,
            reader_watched: String::new(),
            reader_back_stack: Vec::new(),
            reader_saved_search_input,
            reader_note_editor: None,
            comic: None,
            comic_opening: 0,
            comics,
            comic_retired: Vec::new(),
            comic_full_screen: false,
            comic_waits: false,
            comic_later: false,
            reader_note_input,
            reader_delete_confirm: None,
            reader_font_script_override: None,
            reader_tts_playing: false,
            tts_pause_for_popup: true,
            tts: TtsController::new_deferred(),
            bookmarks: BookmarksStore::default(),
            bottom_bar,
            reader_timer: ReaderSessionTimer::new(),
            session_summary_dialog: None,
            book_sessions_expanded: false,
            reader_pages_cache_key: None,
            reader_pages_cache: Arc::new(Vec::new()),
            pending_layout_para: None,
            last_vertical_key: None,
            last_vertical_total_pages: 1,
            last_vertical_para_pages: Vec::new(),
            last_vertical_para_byte_pages: Vec::new(),
            last_tts_scroll_para: None,
            last_spoken_page: None,
            vn_auto: Default::default(),
            vn_art: Default::default(),
            vn_slides_cache_key: None,
            vn_slides_cache: Arc::new(Vec::new()),
            vn_reveal_start: None,
            vn_card_hidden: false,
            vn_backlog_open: false,
            vn_click_down_pos: None,
            vn_click_had_selection: false,
            reader_last_wheel_turn: Instant::now() - Duration::from_secs(1),
            reader_translation: None,
            reader_translation_seq: 0,
            reader_revealed_spoilers: HashSet::new(),
            dict_engine,
            dict_popup_view,
            reader_hover_targets: crate::views::reader::ReaderModifierLookupTargets::default(),
            dict_checking_updates: false,
            dict_importing: false,
            dict_updating_ids: HashSet::new(),
            dict_update_status: None,
            dict_expanded_id: None,
            pending_file_delete: None,
            dict_rank_edit_id: None,
            dict_rank_input,
            dict_tone_slot: 0,
            dict_tone_hex_input,
            anki_card_preview: None,
            vocab_all_search_input,
            vocab_learned_search_input,
            vocab_looked_search_input,
            vocab_all_scroll: gpui::UniformListScrollHandle::new(),
            active_lookup: None,
            popup_children: Vec::new(),
            popup_collapsed_overrides: std::collections::HashMap::new(),
            popup_open_folds: std::collections::HashMap::new(),
            popup_show_all_groups: false,
            popup_dismissed_at: Instant::now() - Duration::from_secs(10),
            popup_dwell_seq: 0,
            history_foreground: None,
            history_lookup: None,
            popup_lookup_seq: 0,
            popup_lookup_latest: std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0)),
            popup_child_lookup_seq: 0,
            popup_child_lookup_latest: std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0)),
            popup_lookup_rev: [0; 3],
            popup_layout_rev: [0; 3],
            popup_hover_levels: 0,
            popup_last_text_pos: None,
            popup_auto_hide_seq: 0,
            popup_auto_hide_armed: false,
            lookup_key_close: crate::dict_popup::LookupKeyCloseTracker::default(),
            popup_scan_seq: 0,
            dict_scan_delay_input,
            dict_hide_delay_input,
            rp_percent_input,
            rp_min_count_input,
            aa_font_size_input,
            aa_popup_size_input,
            aa_line_height_input,
            aa_paragraph_spacing_input,
            aa_margins_input,
            settings_scroll: gpui::ScrollHandle::new(),
            nested_list_scrolls: std::cell::RefCell::new(std::collections::HashMap::new()),
            vocab_recompute_seq: 0,
            popup_unlisted_typed: std::collections::HashMap::new(),
            popup_unlisted_word: String::new(),
            popup_unlisted_reading_input,
            popup_unlisted_def_input,
            popup_anki_dups: HashSet::new(),
            saved_words: HashSet::new(),
            saving_words: HashSet::new(),
            popup_anki_checked: HashSet::new(),
            popup_anki_adding: HashSet::new(),
            popup_anki_added: HashSet::new(),
            popup_anki_dup_seq: 0,
            anki_card_lang: Lang::Zh,
            anki_schema: AnkiSchema::Empty,
            anki_picker: None,
            anki_pending_model: PerLang::default(),
            anki_fields_open: false,
            anki_markers_open: false,
            anki_conn_open: false,
            anki_marker_picker_idx: None,
            anki_tags_input,
            anki_url_input,
            anki_key_input,
            anki_field_inputs: Vec::new(),
            chart_hovered_bar: None,
            chart_hovered_dot: None,
            chart_hovered_cov: None,
            chart_hovered_running_book: None,
            popup_resize_drag: None,
            popup_select: Default::default(),
            popup_placed: None,
            reader_fonts,
            reader_fonts_scanned: false,
            reader_font_dropdown: None,
            chinese_ui_font_dropdown_open: false,
            pending_delete_books: None,
            pending_delete_all_devices: false,
            custom_themes,
            custom_theme_draft,
            custom_theme_editing_id: None,
            custom_theme_name_input,
            custom_theme_hex_input,
            custom_theme_active_slot: 0,
            reader_selection: None,
            reader_selecting: false,
            reader_context_menu: None,
            settings_page: SettingsPage::Appearance,
            storage_usage: None,
            storage_busy: false,
            crash_report: None,
            show_crash: false,
            settings_dict_tab: DictSettingsTab::Popup,
            settings_anki_tab: AnkiSettingsTab::Cards,
            settings_about_tab: AboutTab::Updates,
            settings_tts_engine_open: false,
            settings_models_open: [true, true, true, false, true],
            settings_dict_theme_open: false,
            settings_dict_lang_open: None,
            settings_tts_lang_open: false,
            anki_deck_search,
            anki_model_search,
            backup: crate::backup::State::default(),
            saved_manager: crate::views::vocab_modal::SavedManager::new(cx),
            vocab_page: VocabPage::Overview,
            vocab_lang: library_lang,
            vocab_lang_menu_open: false,
            vocab_zh_curriculum: ZhCurriculum::Hsk3_2025,
            vocab_clear_armed: false,
            names_clear_armed: false,
            lib_diff_menu_open: false,
            du_filters_open: false,
            du_cookie_open: false,
            forget_peer_armed: None,
            book_sug_limit: 80,
            anki_connect_status: None,
            anki_info,
            anki_error: None,
            anki_path_input,
            fold_trad_simp: init_fold_trad_simp,
            goal_draft_mins,
            goal_draft_chars,
            reset_stats_armed: false,
            azure_key_input,
            azure_region_input,
            azure_live_voices: Vec::new(),
            system_voices_cache: Vec::new(),
            sleep_timer_custom_input,
            hbook_export_include_book: true,
            audio_dashboard: None,
            audio_dashboard_loading: false,
            media_controls: None,
            media_controls_attempted: false,
            goal_sound_resume_at: None,
            local_instruct_input,
            vd_name_input,
            vd_desc_input,
            vd_text_input,
            vd_lang: hanstat_reading_core::lang::Lang::Zh,
            vd_busy: false,
            vd_sample: None,
            voice_preview_stop: None,
            voice_preview_gen: 0,
            voice_preview_active: None,
            voice_preview_generating: false,
            add_word_input,
            lookup_min_count: 1,
            lookup_hide_known: false,
            model_downloading: None,
            wizard: crate::views::wizard::WizardState::default(),
            data_dir_moving: None,
            data_dir_error: None,
            update_status: None,
            pending_update: None,
            installed_update: None,
            update_checking: false,
            update_installing: false,
            update_install_stage: None,
            update_restart_after: false,
            whats_new_since: None,
            capturing_shortcut: None,
            style_rater: None,
            style_rater_status: None,
            style_recompute_at: Instant::now() - Duration::from_secs(10),
            reader_prefs,
            sync_tab: SyncTab::AndroidLan,
            sync_open: Default::default(),
            sync_dictionaries: None,
            lan_server: None,
            lan_error: None,
            dropbox_status: None,
            dropbox_ask_space: None,
            dropbox_syncing: false,
            dropbox_config: load_dropbox_config(),
            dropbox_cloud_books: Vec::new(),
            dropbox_cloud_loading: false,
            dropbox_cloud_busy_id: None,
            dropbox_last_auto_sync: Instant::now(),
            dropbox_startup_done: false,
            #[cfg(feature = "lastingtales")]
            lt: crate::lastingtales::LtState::new(cx),
            #[cfg(feature = "lastingtales")]
            lt_last_reader_pos: None,
            sync_conflicts: Vec::new(),
            catalogue_tab: if du_enabled {
                CatalogueTab::DuChinese
            } else {
                CatalogueTab::Jjwxc
            },
            du_entries: Vec::new(),
            du_imported_books: std::collections::HashMap::new(),
            du_downloading: std::collections::HashMap::new(),
            duru_hide_imported: catalogue.duru_hide_imported,
            du_audio_downloading: HashSet::new(),
            du_covers: std::collections::HashMap::new(),
            du_covers_pending: HashSet::new(),
            du_hide_imported: catalogue.hide_imported,
            du_loading: false,
            du_show_signin: false,
            du_email_input,
            du_password_input,
            du_cookie_input,
            du_search_input,
            du_level_filter: catalogue.levels,
            du_kind_filter: ["Story", "Course", "Article"]
                .into_iter()
                .find(|k| Some(*k) == catalogue.kind.as_deref()),
            du_sort: catalogue.sort,
            du_estimates: std::collections::BTreeMap::new(),
            du_estimate_key: String::new(),
            du_has_knowledge: false,
            du_estimating_ids: HashSet::new(),
            du_estimate_failed: std::collections::HashMap::new(),
            du_estimate_paused: None,
            du_estimate_remaining: None,
            du_estimate_all,
            du_estimate_gen: 0,
            du_limit: 60,
            du_traditional,
            script_saved: crate::script_view::SavedState::load(),
            du_translations,
            du_with_audio,
            slow_search,
            duru_search,
            slow_imported: Default::default(),
            slow_episodes: Vec::new(),
            slow_loading: false,
            slow_transcript_only: false,
            slow_limit: 60,
            duru_tier_filter: None,
            duru_selected: HashSet::new(),
            duru_estimates: std::collections::HashMap::new(),
            duru_estimating: HashSet::new(),
            jj_input,
            jj_show_signin: false,
            jj_email_input,
            jj_password_input,
            jj_code_input,
            jj_countdown: 0,
            jj_code_prompt: None,
            jj_auth_tx: None,
            jj_novel: None,
            jj_selected_chapters: HashSet::new(),
            jj_include_notes: catalogue.include_notes.unwrap_or(true),
            jj_loading: false,
            jj_signed_in: false,
            jj_session_checked: false,
            jj_checking_session: false,
            jj_signing_in: false,
            jj_downloading: false,
            jj_download_progress: None,
            jj_download_stop: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            jj_status_message: None,
            quote_text: String::new(),
            quote_book_title: String::new(),
            quote_chapter_label: String::new(),
            quote_title_input,
            quote_author_input,
            quote_date_input,
            quote_vertical: false,
            quote_direction_follow: true,
            quote_use_sans: false,
            quote_font_name: None,
            quote_title_font_name: None,
            quote_show_chapter: true,
            quote_show_date: true,
            quote_show_seal: true,
            quote_overflow: false,
            quote_theme_id: "catppuccin-mocha".to_owned(),
            quote_aspect: QuoteAspect::Square,
            quote_preview: None,
            quote_preview_key: String::new(),
            report_dialog: None,
            mascot_view,
            mascot_picker_lang: None,
            mascot_custom_lines,
            mascot_line_input,
            mascot_line_synth: true,
            mascot_line_busy: false,
            mascot_drag: None,
            goal_was_met,
            goal_celebrate_until: None,
            last_saved_bounds: None,
            window_bounds_save_seq: 0,
            pending_initial_maximize_until: None,
            _window_bounds_sub: None,
            toast: None,
        };
        app.load_missing_covers_async(cx);
        app.backfill_place_progress_async(cx);
        app.load_anki_info_async(cx);
        app.trigger_library_recompute(cx);
        app.trigger_read_rule_reconcile(true, 0, false, cx);
        app.startup_updates_and_whats_new(cx);
        app.init_lan_sync_async(cx);
        if is_fresh_install && !app.store.settings.first_run_completed {
            app.open_setup_wizard(crate::views::wizard::WizardMode::FirstRun, cx);
        }
        app
    }

    pub fn open_setup_wizard(
        &mut self,
        mode: crate::views::wizard::WizardMode,
        cx: &mut Context<Self>,
    ) {
        let installed_titles: Vec<String> = self
            .dict_engine
            .installed_dict_titles()
            .into_iter()
            .map(|t| t.to_lowercase())
            .collect();
        let initial_langs = if !self.store.settings.studied_languages.is_empty() {
            self.store.settings.studied_languages.clone()
        } else {
            self.store.book_langs()
        };
        self.wizard =
            crate::views::wizard::WizardState::new(mode, &initial_langs, &installed_titles);
        self.open_menu = None;
        self.modal_return = None;
        self.active_modal = Some(ActiveModal::SetupWizard);
        self.modal_epoch += 1;
        cx.notify();
    }

    pub fn maybe_prompt_new_languages(&mut self, langs: &[Lang], cx: &mut Context<Self>) {
        if matches!(self.active_modal, Some(ActiveModal::SetupWizard)) {
            return;
        }
        let mut unseen: Vec<Lang> = Vec::new();
        for &l in langs {
            if self.store.settings.needs_language_setup(l) && !unseen.contains(&l) {
                unseen.push(l);
            }
        }
        if !unseen.is_empty() {
            self.open_setup_wizard(crate::views::wizard::WizardMode::AddLanguages(unseen), cx);
        }
    }

    pub fn dismiss_setup_wizard(
        &mut self,
        commit: bool,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        let mut dirty = false;
        if !self.store.settings.first_run_completed {
            self.store.settings.first_run_completed = true;
            dirty = true;
        }
        match &self.wizard.mode {
            crate::views::wizard::WizardMode::FirstRun
            | crate::views::wizard::WizardMode::Rerun => {
                if commit && !self.wizard.selected_langs.is_empty() {
                    if self.store.settings.studied_languages != self.wizard.selected_langs {
                        self.store.settings.studied_languages = self.wizard.selected_langs.clone();
                        crate::sync_backend::touch_sync_settings(&["studied_languages"]);
                        dirty = true;
                    }
                    if let Some(&first) = self.wizard.selected_langs.first()
                        && self.store.books.is_empty()
                    {
                        self.library_lang = first;
                        self.store.settings.set_library_lang(first);
                        dirty = true;
                    }
                    dirty |= self
                        .store
                        .settings
                        .mark_languages_prompted(self.wizard.selected_langs.iter().copied());
                }
            }
            crate::views::wizard::WizardMode::AddLanguages(langs) => {
                let langs_c = langs.clone();
                if commit {
                    let mut added_any = false;
                    for l in &langs_c {
                        added_any |= self.store.settings.add_studied_language(*l);
                    }
                    if added_any {
                        crate::sync_backend::touch_sync_settings(&["studied_languages"]);
                        dirty = true;
                    }
                } else {
                    dirty |= self.store.settings.mark_languages_prompted(langs_c);
                }
            }
        }
        if dirty {
            let _ = self.store.settings.save();
        }
        self.trigger_library_recompute(cx);
        self.close_active_modal(window, cx);
    }

    pub fn start_wizard_downloads(&mut self, cx: &mut Context<Self>) {
        if self.wizard.downloads_started {
            return;
        }
        let installed_titles: Vec<String> = self
            .dict_engine
            .installed_dict_titles()
            .into_iter()
            .map(|t| t.to_lowercase())
            .collect();
        let items = self.wizard.build_download_queue(&installed_titles);
        if items.is_empty() {
            self.wizard.downloads_finished = true;
            cx.notify();
            return;
        }
        // Persist studied languages & first-run completion immediately so closing to
        // background keeps everything saved.
        self.store.settings.first_run_completed = true;
        match &self.wizard.mode {
            crate::views::wizard::WizardMode::FirstRun
            | crate::views::wizard::WizardMode::Rerun => {
                if !self.wizard.selected_langs.is_empty() {
                    self.store.settings.studied_languages = self.wizard.selected_langs.clone();
                    self.store
                        .settings
                        .mark_languages_prompted(self.wizard.selected_langs.iter().copied());
                    crate::sync_backend::touch_sync_settings(&["studied_languages"]);
                }
            }
            crate::views::wizard::WizardMode::AddLanguages(langs) => {
                let langs_c = langs.clone();
                for l in langs_c {
                    self.store.settings.add_studied_language(l);
                }
                crate::sync_backend::touch_sync_settings(&["studied_languages"]);
            }
        }
        let _ = self.store.settings.save();
        self.wizard.downloads = items;
        self.wizard.downloads_started = true;
        self.wizard.downloads_finished = false;
        self.run_wizard_download_indices((0..self.wizard.downloads.len()).collect(), cx);
    }

    pub fn retry_failed_wizard_downloads(&mut self, cx: &mut Context<Self>) {
        let failed_indices: Vec<usize> = self
            .wizard
            .downloads
            .iter()
            .enumerate()
            .filter_map(|(i, item)| {
                matches!(
                    item.status,
                    crate::views::wizard::WizardDownloadStatus::Failed(_)
                )
                .then_some(i)
            })
            .collect();
        if failed_indices.is_empty() {
            return;
        }
        for &i in &failed_indices {
            self.wizard.downloads[i].status = crate::views::wizard::WizardDownloadStatus::Queued;
        }
        self.wizard.downloads_finished = false;
        self.run_wizard_download_indices(failed_indices, cx);
    }

    fn run_wizard_download_indices(&mut self, indices: Vec<usize>, cx: &mut Context<Self>) {
        let shared_inner = self.dict_engine.shared_inner();
        let freq_sort = self.dict_engine.config.freq_sort.clone();
        let tasks: Vec<(usize, crate::views::wizard::WizardDownloadKind, String)> = indices
            .into_iter()
            .filter_map(|idx| {
                self.wizard
                    .downloads
                    .get(idx)
                    .map(|item| (idx, item.kind.clone(), item.title.clone()))
            })
            .collect();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let mut upgraded_langs: Vec<Lang> = Vec::new();
            let mut downloaded_any_font = false;
            for (idx, kind, title) in tasks {
                let _ = this.update(cx, |app, cx| {
                    if let Some(item) = app.wizard.downloads.get_mut(idx) {
                        item.status = crate::views::wizard::WizardDownloadStatus::Downloading;
                    }
                    app.model_downloading = Some(title.clone());
                    cx.notify();
                });
                match kind {
                    crate::views::wizard::WizardDownloadKind::Model(model) => {
                        let res = cx
                            .background_executor()
                            .spawn(async move { model.ensure(&|_, _| {}) })
                            .await;
                        let _ = this.update(cx, |app, cx| {
                            match res {
                                Ok(_) => {
                                    if let Some(item) = app.wizard.downloads.get_mut(idx) {
                                        item.status =
                                            crate::views::wizard::WizardDownloadStatus::Done;
                                    }
                                    if model.id == hanstat::models::LTP.id {
                                        upgraded_langs.push(Lang::Zh);
                                    } else if hanstat::models::KIWI
                                        .as_ref()
                                        .is_some_and(|k| k.id == model.id)
                                    {
                                        upgraded_langs.push(Lang::Ko);
                                    } else if model.id == hanstat::models::SUDACHI.id {
                                        upgraded_langs.push(Lang::Ja);
                                    } else if model.id == hanstat::models::STYLE_LLM.id {
                                        app.store.settings.writing_style = true;
                                        let _ = app.store.settings.save();
                                    } else if model.id == hanstat::models::QWEN_TTS_MODEL.id
                                        || model.id == hanstat::models::QWEN_TTS_DESIGN.id
                                    {
                                        app.tts.config.local_models_ready = true;
                                        if !app.tts.config.has_azure_key {
                                            app.tts.config.source =
                                                crate::tts_engine::TtsSource::Local;
                                            app.tts.config.save();
                                        }
                                    }
                                }
                                Err(e) => {
                                    if let Some(item) = app.wizard.downloads.get_mut(idx) {
                                        item.status =
                                            crate::views::wizard::WizardDownloadStatus::Failed(e);
                                    }
                                }
                            }
                            cx.notify();
                        });
                    }
                    crate::views::wizard::WizardDownloadKind::Font(model) => {
                        let res = cx
                            .background_executor()
                            .spawn(async move { model.ensure(&|_, _| {}) })
                            .await;
                        let _ = this.update(cx, |app, cx| {
                            match res {
                                Ok(_) => {
                                    downloaded_any_font = true;
                                    if let Some(item) = app.wizard.downloads.get_mut(idx) {
                                        item.status =
                                            crate::views::wizard::WizardDownloadStatus::Done;
                                    }
                                }
                                Err(e) => {
                                    if let Some(item) = app.wizard.downloads.get_mut(idx) {
                                        item.status =
                                            crate::views::wizard::WizardDownloadStatus::Failed(e);
                                    }
                                }
                            }
                            cx.notify();
                        });
                    }
                    crate::views::wizard::WizardDownloadKind::Dict { title: dt, url } => {
                        let inner_c = std::sync::Arc::clone(&shared_inner);
                        let freq_c = freq_sort.clone();
                        let (res, loaded) = cx
                            .background_executor()
                            .spawn(async move {
                                crate::dict_popup::install_dict_blocking(
                                    &inner_c,
                                    dt,
                                    url,
                                    freq_c.as_deref(),
                                    |_| {},
                                )
                            })
                            .await;
                        let _ = this.update(cx, |app, cx| {
                            if let Some(loaded) = loaded {
                                app.dict_engine.install_loaded(loaded);
                                app.notify_dict_popup(cx);
                            }
                            match res {
                                Ok(_) => {
                                    if let Some(item) = app.wizard.downloads.get_mut(idx) {
                                        item.status =
                                            crate::views::wizard::WizardDownloadStatus::Done;
                                    }
                                }
                                Err(e) => {
                                    if let Some(item) = app.wizard.downloads.get_mut(idx) {
                                        item.status =
                                            crate::views::wizard::WizardDownloadStatus::Failed(e);
                                    }
                                }
                            }
                            cx.notify();
                        });
                    }
                }
            }
            let _ = this.update(cx, |app, cx| {
                app.model_downloading = None;
                app.wizard.downloads_finished = true;
                if downloaded_any_font {
                    app.scan_reader_fonts_async(cx);
                }
                if !upgraded_langs.is_empty() {
                    crate::reader_state::invalidate_word_mark_cache();
                    if app
                        .store
                        .open_book
                        .as_ref()
                        .is_some_and(|b| upgraded_langs.contains(&b.lang))
                    {
                        app.trigger_book_analysis(cx);
                    }
                    app.trigger_library_recompute(cx);
                }
                let ok_n = app
                    .wizard
                    .downloads
                    .iter()
                    .filter(|i| {
                        matches!(i.status, crate::views::wizard::WizardDownloadStatus::Done)
                    })
                    .count();
                let fail_n = app
                    .wizard
                    .downloads
                    .iter()
                    .filter(|i| {
                        matches!(
                            i.status,
                            crate::views::wizard::WizardDownloadStatus::Failed(_)
                        )
                    })
                    .count();
                if fail_n == 0 && ok_n > 0 {
                    app.push_toast(
                        format!(
                            "Finished downloading {ok_n} {}",
                            if ok_n == 1 { "item" } else { "items" }
                        ),
                        cx,
                    );
                } else if fail_n > 0 {
                    app.push_toast(
                        format!("Setup downloads finished ({ok_n} done, {fail_n} failed)"),
                        cx,
                    );
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Decode missing book covers off the UI thread (priority Home covers first, then remaining in parallel).
    pub fn load_missing_covers_async(&mut self, cx: &mut Context<Self>) {
        let missing = self.store.missing_cover_ids();
        if missing.is_empty() {
            return;
        }
        cx.spawn(async move |this, cx| {
            let split = missing.len().min(12);
            let (first_batch, rest) = missing.split_at(split);
            let first_ids = first_batch.to_vec();
            let rest_ids = rest.to_vec();
            let decoded_first = cx
                .background_executor()
                .spawn(async move { crate::store::decode_covers_parallel(&first_ids) })
                .await;
            if !decoded_first.is_empty() {
                let _ = this.update(cx, |app, cx| {
                    for (id, asset) in decoded_first {
                        app.store.covers.entry(id).or_insert(asset);
                    }
                    cx.notify();
                });
            }
            for chunk in rest_ids.chunks(24) {
                let ids = chunk.to_vec();
                let decoded = cx
                    .background_executor()
                    .spawn(async move { crate::store::decode_covers_parallel(&ids) })
                    .await;
                if !decoded.is_empty() {
                    let ok = this
                        .update(cx, |app, cx| {
                            for (id, asset) in decoded {
                                app.store.covers.entry(id).or_insert(asset);
                            }
                            cx.notify();
                        })
                        .is_ok();
                    if !ok {
                        break;
                    }
                }
            }
        })
        .detach();
    }

    /// Load Anki collection metadata off the UI thread so delta-copy/SQLite open never blocks startup or clicks.
    pub fn load_anki_info_async(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let res: (
                Option<hanstat::anki::CollectionInfo>,
                Option<String>,
                String,
            ) = cx
                .background_executor()
                .spawn(async {
                    let (mut anki_s, _) = hanstat::anki::Settings::load();
                    let path_str = anki_s
                        .collection
                        .as_ref()
                        .map(|p| p.display().to_string())
                        .unwrap_or_default();
                    let Some(col_path) = anki_s.collection.clone() else {
                        return (None, None, path_str);
                    };
                    if !anki_s.enabled {
                        return (None, None, path_str);
                    }
                    match hanstat::anki::Collection::open(&col_path) {
                        Ok(c) => {
                            // Before the choice of decks is shown.
                            c.sort_sources(&mut anki_s);
                            crate::views::vocab_modal::invalidate_anki_view_cache();
                            (Some((*c.info).clone()), None, path_str)
                        }
                        Err(e) => (None, Some(e), path_str),
                    }
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                let (info, err, path_str) = res;
                app.anki_info = info;
                app.anki_error = err;
                if !path_str.is_empty() && app.anki_path_input.read(cx).value.trim().is_empty() {
                    app.anki_path_input.update(cx, |inp, cx| {
                        inp.set_value(path_str);
                        cx.notify();
                    });
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Initialize LAN sync (interface scan, TLS cert/peers, persistent server) off the UI thread.
    pub fn init_lan_sync_async(&mut self, cx: &mut Context<Self>) {
        if self.lan_server.is_some() {
            return;
        }
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async { LanSyncServer::start_background() })
                .await;
            let _ = this.update(cx, |app, _| {
                if app.lan_server.is_none() {
                    match res {
                        Ok(srv) => {
                            app.lan_error = None;
                            app.lan_server = Some(srv);
                        }
                        Err(e) => {
                            app.lan_error = Some(e);
                        }
                    }
                }
            });
        })
        .detach();
    }

    /// Observe native move/resize/maximize/restore events so user-chosen window geometry
    /// (including maximized state and its restored normal size) always persists accurately.
    pub fn attach_window_observers(
        &mut self,
        window: &mut Window,
        expect_maximized: bool,
        cx: &mut Context<Self>,
    ) {
        if expect_maximized {
            self.pending_initial_maximize_until = Some(Instant::now() + Duration::from_millis(600));
        }
        let sub = cx.observe_window_bounds(window, |this, window, cx| {
            this.record_window_bounds(window, cx);
            cx.notify();
        });
        self._window_bounds_sub = Some(sub);
        cx.observe_window_appearance(window, |this, window, cx| {
            this.sync_system_appearance(window);
            cx.notify();
        })
        .detach();
    }

    pub fn sync_system_appearance(&mut self, window: &Window) {
        let sys_dark = matches!(
            window.appearance(),
            gpui::WindowAppearance::Dark | gpui::WindowAppearance::VibrantDark
        );
        self.system_dark = sys_dark;
        if self.dark_mode != self.store.settings.theme.is_dark(sys_dark) {
            self.apply_appearance();
        }
    }

    pub fn record_window_bounds(&mut self, window: &Window, cx: &mut Context<Self>) {
        let snap = crate::store::window_bounds_snapshot(window);
        if snap.2 < 300 || snap.3 < 240 {
            return;
        }
        if let Some(deadline) = self.pending_initial_maximize_until {
            if snap.4 {
                self.pending_initial_maximize_until = None;
            } else if Instant::now() < deadline {
                // Ignore the transient pre-SW_MAXIMIZE normal placement on startup so we don't
                // clobber `maximized: true` before Windows finishes maximizing asynchronously.
                return;
            } else {
                self.pending_initial_maximize_until = None;
            }
        }
        if self.last_saved_bounds != Some(snap) {
            self.last_saved_bounds = Some(snap);
            if let Some(saved) = crate::store::compute_window_bounds(window) {
                self.window_bounds_save_seq = self.window_bounds_save_seq.wrapping_add(1);
                let seq = self.window_bounds_save_seq;
                cx.spawn(async move |this, cx| {
                    cx.background_executor()
                        .timer(Duration::from_millis(300))
                        .await;
                    let still_latest = this
                        .read_with(cx, |app, _| app.window_bounds_save_seq == seq)
                        .unwrap_or(false);
                    if still_latest {
                        crate::store::save_window_geometry(saved);
                    }
                })
                .detach();
            }
        }
    }

    #[allow(dead_code)]
    pub fn init_lan_sync_background(&mut self) {
        if self.lan_server.is_some() {
            return;
        }
        match LanSyncServer::start_background() {
            Ok(srv) => {
                self.lan_error = None;
                self.lan_server = Some(srv);
            }
            Err(e) => {
                self.lan_error = Some(e);
            }
        }
    }

    pub fn poll_lan_sync(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(mut srv) = self.lan_server.take() else {
            return false;
        };
        // Not the open book's own layout.
        let layout = self.reader_layout_main;
        let theme_id = &self.reader_theme_id;
        let font_size = self.reader_font_size;
        let line_height = self.reader_line_height;
        let prefs = &self.reader_prefs;
        let outcome = srv.poll(&mut self.store, || LanReaderState {
            layout,
            theme_id: theme_id.clone(),
            font_size,
            line_height,
            prefs: prefs.clone(),
        });
        self.lan_server = Some(srv);
        if !outcome.changed {
            return false;
        }
        if !outcome.resolved_conflict_ids.is_empty() {
            self.sync_conflicts
                .retain(|c| !outcome.resolved_conflict_ids.contains(&c.book_id));
        }
        for c in outcome.new_conflicts {
            if let Some(existing) = self.sync_conflicts.iter_mut().find(|x| {
                x.book_id == c.book_id
                    && (x.source_device == c.source_device
                        || x.remote_place.revision == c.remote_place.revision)
            }) {
                *existing = c;
            } else {
                self.sync_conflicts.push(c);
            }
        }
        for (old_id, new_id) in outcome.rekeyed_books {
            self.store.rekey_book(&old_id, &new_id, &[]);
        }
        if outcome.need_custom_themes_reload {
            self.custom_themes = crate::theme::load_custom_themes();
        }
        if outcome.need_saved_words_reload {
            self.saved_words = crate::saved_words::words().unwrap_or_default();
        }
        if let Some((ps, choice)) = outcome.applied_reader_settings {
            self.apply_synced_reader_settings(&ps, choice, cx);
        }
        if outcome.need_dict_reload {
            self.dict_engine.reload();
        }
        if outcome.need_tts_reload {
            self.tts.config =
                crate::tts_engine::TtsConfig::load_for_slot(self.tts.config.active_slot);
        }
        self.apply_appearance();
        #[cfg(feature = "lastingtales")]
        if outcome.need_lt_reload {
            self.lt.store = hanstat::lastingtales::store::Store::load();
        }
        if !outcome.import_paths.is_empty() {
            self.enqueue_synced_import_paths(outcome.import_paths, cx);
        }
        self.apply_remote_sync_tombstones(
            outcome.deleted_book_ids,
            outcome.reset_book_ids,
            outcome.need_bookmarks_reload,
            cx,
        );
        if outcome.need_recompute {
            self.auto_refresh_done_key = None;
            let rule_changed = self.reload_synced_plan_settings(cx);
            self.trigger_read_rule_reconcile(rule_changed, 0, true, cx);
        }
        if let Some(msg) = outcome.toast {
            self.push_toast(msg, cx);
        }
        self.backfill_place_progress_async(cx);
        true
    }

    fn startup_updates_and_whats_new(&mut self, cx: &mut Context<Self>) {
        // Capture our exe path before any self-update can rename it, then clean up
        // leftover `.hanstat-old` / `.hanstat-new` files off the UI thread (cleanup
        // retries for up to 10s while a just-restarted predecessor exits).
        let _ = hanstat::update::exe_path();
        if hanstat::update::disabled_reason().is_none() {
            std::thread::spawn(hanstat::update::clean_up_here);
        }

        // Check if the user just updated to a newer version and show What's New.
        let mut upd_settings = hanstat::update::Settings::load();
        let current = hanstat::update::current_version();
        let (since, record) = crate::views::extra_modals::whats_new_at_start(
            upd_settings.last_version.as_deref(),
            current,
        );
        if record {
            upd_settings.last_version = Some(hanstat::update::format_version(current));
            let _ = upd_settings.save();
        }
        if let Some(since_ver) = since {
            self.whats_new_since = Some(since_ver);
            self.push_modal(ActiveModal::WhatsNew);
        }

        // Silent background update check at startup when auto-update is enabled.
        if upd_settings.auto_update && hanstat::update::disabled_reason().is_none() {
            self.check_for_updates_inner(true, cx);
        }
    }

    pub fn trigger_library_recompute(&mut self, cx: &mut Context<Self>) {
        self.lib_stats_gen = self.lib_stats_gen.wrapping_add(1);
        let run_gen = self.lib_stats_gen;
        self.lib_stats_loading = true;
        let known_rev = self.known_rev;
        self.load_missing_covers_async(cx);

        let lang = self.library_lang;
        let entries = self.store.history.rows(lang).to_vec();
        let settings = self.store.settings.clone();
        let known_settings = self.store.known.clone();
        let left_out = self.store.left_out.clone();
        let marked_read: HashSet<String> = self
            .store
            .books
            .iter()
            .filter(|b| b.marked_read)
            .map(|b| b.id.clone())
            .collect();
        let plan_settings = self.plan_settings.clone();

        let all_books_for_counts: Vec<(String, Lang)> = self
            .store
            .books
            .iter()
            .map(|b| (b.id.clone(), b.lang))
            .collect();

        cx.spawn(async move |this, cx| {
            let known_for_reader = known_settings.clone();
            let (stats, plan, know, counts, fresh_names) = cx
                .background_executor()
                .spawn(async move {
                    let (stats, plan, active_k, active_counts) = compute_library_stats_and_plan(
                        entries,
                        lang,
                        settings,
                        known_settings,
                        left_out,
                        marked_read,
                        plan_settings,
                    );
                    let hist_path = hanstat::history::History::path();
                    let mut know: PerLang<Option<Arc<hanstat::anki::Knowledge>>> =
                        PerLang::default();
                    let mut counts: PerLang<Option<Arc<crate::dict_popup::WordCounts>>> =
                        PerLang::default();
                    // The other languages' knowledge and counts, for books
                    // opened from outside this Library list.
                    for other in Lang::ALL.into_iter().filter(|&l| l != lang) {
                        let paths: Vec<std::path::PathBuf> = all_books_for_counts
                            .iter()
                            .filter(|(_, l)| *l == other)
                            .map(|(id, _)| hanstat::profile::path_in(&hist_path, id))
                            .collect();
                        let (k, c) = if paths.is_empty() {
                            (
                                Arc::new(hanstat::anki::Knowledge::empty(other.is_zh())),
                                crate::dict_popup::WordCounts::default(),
                            )
                        } else {
                            let (k, _) = crate::stats_engine::load_combined_knowledge(
                                &known_for_reader,
                                other,
                            );
                            (k, crate::dict_popup::WordCounts::of_profiles(&paths))
                        };
                        know[other] = Some(k);
                        counts[other] = Some(Arc::new(c));
                    }
                    know[lang] = Some(active_k);
                    counts[lang] = Some(Arc::new(active_counts));
                    let names: HashSet<String> = hanstat::load_user_dict().0.into_iter().collect();
                    (stats, plan, know, counts, names)
                })
                .await;

            let _ = this.update(cx, |app, cx| {
                if app.lib_stats_gen == run_gen {
                    app.store.known_words_total = stats.knowledge_summary.total_words;
                    app.lib_vocab_stats = Some(stats);
                    app.computed_plan = Some(plan);
                    // A word marked meanwhile isn't in it; its own recompute
                    // is on the way.
                    for (l, k) in Lang::ALL.into_iter().zip(know.0) {
                        if app.known_rev == known_rev || app.reader_knowledge[l].is_none() {
                            app.reader_knowledge[l] = k;
                        }
                    }
                    app.lib_word_counts = counts;
                    app.user_names = fresh_names;
                    crate::reader_state::invalidate_word_mark_cache();
                    app.lib_stats_loading = false;
                    crate::views::progress::vocabulary::path_ready(app, cx);
                    app.start_auto_refresh_if_needed(cx);
                    if !app.style_auto_started
                        && app.store.settings.writing_style
                        && hanstat::style::download_size() == 0
                    {
                        app.style_auto_started = true;
                        app.start_style_rating_bg_inner(true, cx);
                    }
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    pub fn trigger_book_analysis(&mut self, cx: &mut Context<Self>) {
        self.analyse_import(None, cx);
    }

    fn analyse_import(&mut self, replace: Option<String>, cx: &mut Context<Self>) {
        let Some(open) = self.store.open_book.clone() else {
            return;
        };
        self.book_analysis_gen = self.book_analysis_gen.wrapping_add(1);
        let run_gen = self.book_analysis_gen;
        self.book_analyzing = true;
        self.full_analysis = None;
        let known_rev = self.known_rev;

        let id = open.id;
        let path = open.path;
        let saved_sections = self
            .store
            .history
            .find(&id)
            .and_then(|e| e.sections.clone());
        let seg_kind = self.default_segmenter;
        let settings = self.store.settings.clone();
        let known_settings = self.store.known.clone();

        let had_cover = self.store.covers.contains_key(&id);
        cx.spawn(async move |this, cx| {
            let orig_id = id.clone();
            let orig_id_bg = orig_id.clone();
            let orig_path = path.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    let large_existed = hanstat::history::large_cover_path(&id).is_file();
                    let res = analyze_book_full(
                        Some(id),
                        &path,
                        saved_sections,
                        seg_kind,
                        &settings,
                        &known_settings,
                    );
                    res.map(|(full, entry)| {
                        let need_reload = !had_cover
                            || full.id != orig_id_bg
                            || (!large_existed
                                && hanstat::history::large_cover_path(&full.id).is_file());
                        let cover = need_reload
                            .then(|| crate::store::load_cover_from_disk(&full.id))
                            .flatten();
                        (full, entry, cover)
                    })
                })
                .await;

            let _ = this.update(cx, |app, cx| {
                if app.book_analysis_gen == run_gen {
                    app.book_analyzing = false;
                    match result {
                        Ok((full, entry, cover)) => {
                            let canonical_id = full.id.clone();
                            let canonical_path = full.path.clone();
                            if let Some(ob) = &mut app.store.open_book
                                && (ob.id == orig_id || ob.path == orig_path)
                            {
                                ob.id = canonical_id.clone();
                                ob.path = canonical_path;
                            }
                            let was_absent = app.store.history.find(&canonical_id).is_none();
                            if replace.is_some()
                                && (canonical_id != orig_id
                                    || !hanstat::books::is_own_in(
                                        &hanstat::models::app_dir(),
                                        &full.path,
                                    ))
                            {
                                app.push_toast(
                                    "Could not verify the new Library copy. Original kept.",
                                    cx,
                                );
                                return;
                            }
                            if let Err(e) = app.store.history.record(entry, false) {
                                app.push_toast(e, cx);
                                return;
                            }
                            if let Some(old) = replace
                                && old != canonical_id
                            {
                                app.replace_edition(&old, &canonical_id, cx);
                            }
                            if was_absent {
                                record_manual_book_addition(&canonical_id);
                            }
                            if let Some(asset) = cover {
                                app.store.covers.insert(canonical_id.clone(), asset);
                            }
                            if orig_id != canonical_id && app.store.history.find(&orig_id).is_none()
                            {
                                app.store.covers.remove(&orig_id);
                            }
                            app.store.rebuild_books_from_history();
                            let mut wc = crate::dict_popup::WordCounts::default();
                            let pairs: Vec<(String, u32)> = full
                                .report
                                .word_freq
                                .iter()
                                .map(|(w, n)| (w.clone(), *n))
                                .collect();
                            wc.add(&pairs);
                            app.book_word_counts = Some(std::sync::Arc::new(wc));
                            let detected_id = full.id.clone();
                            app.full_analysis = Some(full);
                            app.auto_detect_library_series(Some(&detected_id), cx);
                            app.trigger_library_recompute(cx);
                            if app.known_rev != known_rev {
                                // Words were marked while it ran.
                                app.schedule_vocab_recompute(true, cx);
                            }
                        }
                        Err(e) => {
                            app.push_toast(format!("Analysis failed: {e}"), cx);
                        }
                    }
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// Check every book in the Library against the current analysis & coverage
    /// fingerprint (`HANSTAT_LIBRARY_FINGERPRINT`, `HANSTAT_COVERAGE_FINGERPRINT`,
    /// user dict, Anki/known words, and analysis settings) and silently queue
    /// any stale books for background re-analysis — matching pre-GPUI behavior.
    /// Each language's knowledge: the reader's, else loaded now.
    fn lang_knowledge(&self) -> PerLang<Arc<hanstat::anki::Knowledge>> {
        PerLang::from_fn(|l| {
            self.reader_knowledge[l].clone().unwrap_or_else(|| {
                crate::stats_engine::load_combined_knowledge(&self.store.known, l).0
            })
        })
    }

    /// Each language's analysis and coverage inputs.
    fn lang_digests(&self) -> PerLang<InputsDigest> {
        let know = self.lang_knowledge();
        PerLang::from_fn(|l| {
            lang_inputs_digest(l, &self.store.settings, &self.store.known, &know[l])
        })
    }

    pub fn start_auto_refresh_if_needed(&mut self, cx: &mut Context<Self>) {
        if self.reader_knowledge.iter().any(|(_, k)| k.is_none()) {
            return;
        }
        if self.batch_cancel.is_some() {
            return;
        }
        let digests = self.lang_digests();
        let combined_key = digests
            .iter()
            .map(|(_, d)| d.joined())
            .collect::<Vec<_>>()
            .join("|");
        if self.auto_refresh_done_key.as_deref() == Some(combined_key.as_str()) {
            return;
        }
        self.auto_refresh_done_key = Some(combined_key);

        let hist_path = hanstat::history::History::path();
        let books_dir = hanstat::books::dir_in(&hist_path);
        let mut jobs: Vec<BatchJob> = Vec::new();
        for e in self.store.history.all() {
            let d = &digests[e.stats.language.lang()];
            let joined = d.joined();
            let has_profile = self.store.history.profile(&e.id).is_file();
            let has_positions = self.store.history.positions(&e.id).is_file();
            let book_exists = hanstat::books::stored(&books_dir, &e.id)
                .unwrap_or_else(|| e.path.clone())
                .is_file();
            let needs_full = !has_profile
                || !has_positions
                || InputsDigest::analysis_of(&e.inputs) != Some(d.analysis.as_str());
            if needs_full && book_exists {
                jobs.push(BatchJob::Full {
                    entry: e.clone(),
                    inputs_joined: joined,
                });
            } else if has_profile && e.inputs != joined {
                jobs.push(BatchJob::CoverageOnly {
                    entry: e.clone(),
                    inputs_joined: joined,
                });
            }
        }
        if !jobs.is_empty() {
            self.run_batch_jobs("Updating the Library", jobs, cx);
        }
    }

    /// Manually re-analyse selected Library books, or all books in the active
    /// language tab when `ids` is `None`.
    pub fn start_reanalyse_books(&mut self, ids: Option<HashSet<String>>, cx: &mut Context<Self>) {
        if self.batch_cancel.is_some() {
            self.push_toast("A Library analysis batch is already running", cx);
            return;
        }
        let digests = self.lang_digests();
        let entries: Vec<hanstat::history::Entry> = match ids {
            Some(ref set) => self
                .store
                .history
                .all()
                .filter(|e| set.contains(&e.id))
                .cloned()
                .collect(),
            None => self.store.history.rows(self.library_lang).to_vec(),
        };
        let jobs: Vec<BatchJob> = entries
            .into_iter()
            .map(|entry| {
                let joined = digests[entry.stats.language.lang()].joined();
                BatchJob::Full {
                    entry,
                    inputs_joined: joined,
                }
            })
            .collect();
        if jobs.is_empty() {
            self.push_toast("No books to re-analyse", cx);
            return;
        }
        let n = jobs.len();
        self.push_toast(format!("Re-analysing {n} book(s) in background…"), cx);
        self.run_batch_jobs("Re-analysing", jobs, cx);
    }

    /// Import and analyse a list of local book files in the background, adding
    /// each one to the Library as it completes.
    pub fn enqueue_import_paths(&mut self, paths: Vec<std::path::PathBuf>, cx: &mut Context<Self>) {
        self.enqueue_import_paths_inner(paths, true, cx);
    }

    pub fn enqueue_synced_import_paths(
        &mut self,
        paths: Vec<std::path::PathBuf>,
        cx: &mut Context<Self>,
    ) {
        self.enqueue_import_paths_inner(paths, false, cx);
    }

    fn enqueue_import_paths_inner(
        &mut self,
        paths: Vec<std::path::PathBuf>,
        manual: bool,
        cx: &mut Context<Self>,
    ) {
        if paths.is_empty() {
            return;
        }
        let jobs: Vec<BatchJob> = paths
            .into_iter()
            .map(|path| BatchJob::Import { path, manual })
            .collect();
        if self.batch_cancel.is_none() {
            self.run_batch_jobs("Importing books", jobs, cx);
            return;
        }
        // If another batch (e.g. auto-refresh) is active, still import these
        // user-selected files sequentially without cancelling the first batch.
        let seg_kind = self.default_segmenter;
        let settings = self.store.settings.clone();
        let known_settings = self.store.known.clone();
        cx.spawn(async move |this, cx| {
            let mut added = 0usize;
            let mut manual_langs: Vec<Lang> = Vec::new();
            let mut last_rebuild = Instant::now() - Duration::from_secs(1);
            for job in jobs {
                let BatchJob::Import { path, manual } = job else {
                    continue;
                };
                let s = settings.clone();
                let k = known_settings.clone();
                let res = cx
                    .background_executor()
                    .spawn(async move {
                        analyze_book_full(None, &path, None, seg_kind, &s, &k).map(|(_, entry)| {
                            let cover = crate::store::load_cover_from_disk(&entry.id);
                            (entry, cover)
                        })
                    })
                    .await;
                if let Ok((entry, cover)) = res {
                    added += 1;
                    let eid = entry.id.clone();
                    if manual {
                        record_manual_book_addition(&eid);
                        let l = entry.stats.language.lang();
                        if !manual_langs.contains(&l) {
                            manual_langs.push(l);
                        }
                    }
                    let do_rebuild = last_rebuild.elapsed() >= Duration::from_millis(500);
                    if do_rebuild {
                        last_rebuild = Instant::now();
                    }
                    let _ = this.update(cx, |app, cx| {
                        let _ = app.store.history.record(entry, false);
                        if let Some(asset) = cover {
                            app.store.covers.insert(eid, asset);
                        }
                        if do_rebuild {
                            app.store.rebuild_books_from_history();
                        }
                        cx.notify();
                    });
                }
            }
            if added > 0 {
                let _ = this.update(cx, |app, cx| {
                    app.store.rebuild_books_from_history();
                    app.trigger_library_recompute(cx);
                    app.push_toast(format!("Imported & analysed {added} book(s)"), cx);
                    if !manual_langs.is_empty() {
                        app.maybe_prompt_new_languages(&manual_langs, cx);
                    }
                });
            }
        })
        .detach();
    }

    pub fn stop_batch_analysis(&mut self, cx: &mut Context<Self>) {
        if let Some(cancel) = self.batch_cancel.take() {
            cancel.store(true, Ordering::Relaxed);
        }
        self.batch_status = None;
        self.push_toast("Stopped background book analysis", cx);
    }

    fn run_batch_jobs(&mut self, label: &'static str, jobs: Vec<BatchJob>, cx: &mut Context<Self>) {
        let total = jobs.len();
        if total == 0 {
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        self.batch_cancel = Some(cancel.clone());
        let seg_kind = self.default_segmenter;
        let settings = self.store.settings.clone();
        let known_settings = self.store.known.clone();
        let know = self.lang_knowledge();

        self.batch_status = Some(format!("{label}: 1 of {total}…"));
        cx.notify();

        cx.spawn(async move |this, cx| {
            let mut updated_any = false;
            let mut manual_langs: Vec<Lang> = Vec::new();
            let mut last_rebuild = Instant::now() - Duration::from_secs(1);
            let mut failed = 0usize;
            for (idx, job) in jobs.into_iter().enumerate() {
                if cancel.load(Ordering::Relaxed) {
                    break;
                }
                let title = match &job {
                    BatchJob::CoverageOnly { entry, .. } | BatchJob::Full { entry, .. } => {
                        entry.title.clone()
                    }
                    BatchJob::Import { path, .. } => path
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or("book")
                        .to_owned(),
                };
                let status_line = format!("{label}: {} of {total}: {title}", idx + 1);
                let alive = this
                    .update(cx, |app, cx| {
                        app.batch_status = Some(status_line);
                        cx.notify();
                    })
                    .is_ok();
                if !alive {
                    break;
                }

                let s = settings.clone();
                let k = known_settings.clone();
                let kn = know.clone();
                let c = cancel.clone();
                type BatchOutcome = (
                    hanstat::history::Entry,
                    bool,
                    bool,
                    Option<String>,
                    Option<crate::store::CoverAsset>,
                );
                let outcome: Option<BatchOutcome> = cx
                    .background_executor()
                    .spawn(async move {
                        if c.load(Ordering::Relaxed) {
                            return None;
                        }
                        match job {
                            BatchJob::CoverageOnly {
                                entry,
                                inputs_joined,
                            } => {
                                let know = &kn[entry.stats.language.lang()];
                                coverage_only_refresh(&entry, &s, know, &inputs_joined)
                                    .map(|e| (e, false, false, None, None))
                            }
                            BatchJob::Full {
                                entry,
                                inputs_joined,
                            } => {
                                let know = &kn[entry.stats.language.lang()];
                                let orig_id = entry.id.clone();
                                let had_large =
                                    hanstat::history::large_cover_path(&orig_id).is_file();
                                let had_small = hanstat::history::cover_path(&orig_id).is_file();
                                match reanalyse_library_entry(
                                    &entry,
                                    seg_kind,
                                    &s,
                                    &k,
                                    know,
                                    &inputs_joined,
                                    &c,
                                ) {
                                    Ok(e) => {
                                        let id_changed = e.id != orig_id;
                                        let cover_added = id_changed
                                            || (!had_large
                                                && hanstat::history::large_cover_path(&e.id)
                                                    .is_file())
                                            || (!had_small
                                                && hanstat::history::cover_path(&e.id).is_file());
                                        let new_cover = cover_added
                                            .then(|| crate::store::load_cover_from_disk(&e.id))
                                            .flatten();
                                        let replaced_old_id = id_changed.then_some(orig_id);
                                        Some((e, false, false, replaced_old_id, new_cover))
                                    }
                                    Err(_) => None,
                                }
                            }
                            BatchJob::Import { path, manual } => {
                                match analyze_book_full(None, &path, None, seg_kind, &s, &k) {
                                    Ok((_, e)) => {
                                        if manual {
                                            record_manual_book_addition(&e.id);
                                        }
                                        let new_cover = crate::store::load_cover_from_disk(&e.id);
                                        Some((e, true, manual, None, new_cover))
                                    }
                                    Err(_) => None,
                                }
                            }
                        }
                    })
                    .await;

                if cancel.load(Ordering::Relaxed) {
                    break;
                }
                match outcome {
                    Some((entry, is_import, is_manual, replaced_old_id, new_cover)) => {
                        updated_any = true;
                        if is_import && is_manual {
                            let l = entry.stats.language.lang();
                            if !manual_langs.contains(&l) {
                                manual_langs.push(l);
                            }
                        }
                        let eid = entry.id.clone();
                        let do_rebuild = last_rebuild.elapsed() >= Duration::from_millis(500);
                        if do_rebuild {
                            last_rebuild = Instant::now();
                        }
                        let _ = this.update(cx, |app, cx| {
                            if is_import {
                                let _ = app.store.history.record(entry, false);
                            } else {
                                let _ = app.store.history.refresh(entry);
                            }
                            if let Some(asset) = new_cover {
                                app.store.covers.insert(eid, asset);
                            }
                            if let Some(old_id) = replaced_old_id
                                && app.store.history.find(&old_id).is_none()
                            {
                                app.store.covers.remove(&old_id);
                            }
                            if do_rebuild {
                                app.store.rebuild_books_from_history();
                            }
                            cx.notify();
                        });
                    }
                    None => {
                        failed += 1;
                    }
                }
            }

            let cancelled = cancel.load(Ordering::Relaxed);
            let _ = this.update(cx, |app, cx| {
                if app
                    .batch_cancel
                    .as_ref()
                    .is_some_and(|cur| Arc::ptr_eq(cur, &cancel))
                {
                    app.batch_cancel = None;
                    app.batch_status = None;
                }
                if updated_any {
                    app.store.rebuild_books_from_history();
                    app.trigger_library_recompute(cx);
                }
                if !cancelled && !manual_langs.is_empty() {
                    app.maybe_prompt_new_languages(&manual_langs, cx);
                }
                if !cancelled && failed > 0 && label != "Updating the Library" {
                    app.push_toast(
                        format!("{label} finished ({failed} file(s) could not be analysed)"),
                        cx,
                    );
                } else if !cancelled && label != "Updating the Library" && updated_any {
                    app.push_toast(format!("{label} complete ({total} book(s))"), cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn step_reading_period(&mut self, dir: i32, cx: &mut Context<Self>) {
        let anchor = self.reading_anchor_day.unwrap_or(self.store.summary.today);
        let (y, m, _) = rs::civil(anchor as i64);
        let next = match self.reading_unit {
            ReadingUnit::All => anchor,
            ReadingUnit::Day => anchor + dir,
            ReadingUnit::Week => anchor + 7 * dir,
            ReadingUnit::Month => {
                let total_m = m as i64 - 1 + dir as i64;
                let ny = y + total_m.div_euclid(12);
                let nm = total_m.rem_euclid(12) + 1;
                rs::days_from_civil(ny, nm, 1) as i32
            }
            ReadingUnit::Year => rs::days_from_civil(y + dir as i64, 1, 1) as i32,
        };
        self.reading_anchor_day = Some(next);
        cx.notify();
    }

    pub fn edit_reading_dates(&mut self, id: &str, cx: &mut Context<Self>) {
        self.open_reading_dates(vec![id.to_owned()], false, false, cx);
    }

    pub fn edit_book_series(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(title) = self
            .store
            .books
            .iter()
            .find(|b| b.id == id)
            .map(|b| b.title.clone())
            .or_else(|| {
                self.store
                    .open_book
                    .as_ref()
                    .filter(|o| o.id == id)
                    .map(|o| o.title.clone())
            })
        else {
            return;
        };
        let existing = self.store.settings.book_series.get(id).cloned();
        let cur_name = existing
            .as_ref()
            .and_then(|o| o.series.clone())
            .unwrap_or_default();
        let cur_vol = existing
            .as_ref()
            .and_then(|o| o.series_index_tenths)
            .filter(|&t| t > 0)
            .map(|t| {
                if t % 10 == 0 {
                    format!("{}", t / 10)
                } else {
                    format!("{}.{}", t / 10, t % 10)
                }
            })
            .unwrap_or_default();
        let has_existing = existing.as_ref().is_some_and(|o| o.series.is_some());
        let series_in = cx.new(|cx| {
            let mut field = TextInput::new("Series name (e.g. 三体)", None, cx);
            field.set_value(cur_name);
            field
        });
        let vol_in = cx.new(|cx| {
            let mut field = TextInput::new("Volume # (e.g. 1 or 2.5)", None, cx);
            field.set_value(cur_vol);
            field
        });
        self.book_series_edit = Some(BookSeriesEdit {
            book_id: id.to_owned(),
            title,
            has_existing,
            series: series_in,
            volume: vol_in,
            error: None,
        });
        self.push_modal(ActiveModal::EditSeries);
        cx.notify();
    }

    pub fn save_book_series(&mut self, clear: bool, cx: &mut Context<Self>) {
        let Some(form) = self.book_series_edit.clone() else {
            return;
        };
        let now_ms = crate::sync_backend::now_unix_ms();
        if clear {
            self.store.settings.book_series.insert(
                form.book_id.clone(),
                hanstat::settings::BookSeriesOverride {
                    series: None,
                    series_index_tenths: None,
                    updated_at: now_ms,
                },
            );
        } else {
            let name = form.series.read(cx).value.trim().to_owned();
            let vol_raw = form.volume.read(cx).value.trim().to_owned();
            if name.is_empty() {
                self.store.settings.book_series.insert(
                    form.book_id.clone(),
                    hanstat::settings::BookSeriesOverride {
                        series: None,
                        series_index_tenths: None,
                        updated_at: now_ms,
                    },
                );
            } else {
                let tenths = if vol_raw.is_empty() {
                    Some(10)
                } else {
                    match vol_raw.parse::<f64>() {
                        Ok(v) if v.is_finite() && v > 0.0 && v <= 10_000.0 => {
                            Some((v * 10.0).round().max(1.0) as u32)
                        }
                        _ => {
                            if let Some(f) = self.book_series_edit.as_mut() {
                                f.error = Some(
                                    "Volume must be a positive number (e.g. 1 or 2.5)".to_owned(),
                                );
                            }
                            cx.notify();
                            return;
                        }
                    }
                };
                self.store.settings.book_series.insert(
                    form.book_id.clone(),
                    hanstat::settings::BookSeriesOverride {
                        series: Some(name),
                        series_index_tenths: tenths,
                        updated_at: now_ms,
                    },
                );
            }
        }
        let _ = self.store.settings.save();
        self.store.books_rev = self.store.books_rev.wrapping_add(1);
        self.book_series_edit = None;
        self.active_modal = None;
        self.auto_refresh_done_key = None;
        self.trigger_library_recompute(cx);
        self.push_toast(
            if clear {
                "Series override cleared"
            } else {
                "Series updated"
            },
            cx,
        );
        cx.notify();
    }

    pub fn open_reading_dates(
        &mut self,
        ids: Vec<String>,
        bulk: bool,
        finishing: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(id) = ids.first() else {
            self.push_toast("No unread books selected".to_owned(), cx);
            return;
        };
        let existing = self.store.known.read_book(id);
        let title = if ids.len() > 1 {
            format!("Apply the same dates to {} books", ids.len())
        } else if let Some(m) = existing {
            m.title.clone()
        } else if let Some(b) = self.store.books.iter().find(|b| b.id == *id) {
            b.title.clone()
        } else {
            return;
        };
        let (start, end) = rs::with(|st| {
            let today = rs::day_of(crate::store::now_unix(), &st.settings);
            if let Some(m) = existing {
                (
                    m.started,
                    m.finished.unwrap_or_else(|| {
                        if m.read == 0 {
                            today
                        } else {
                            rs::day_of(m.read, &st.settings)
                        }
                    }),
                )
            } else {
                let first = (ids.len() == 1)
                    .then(|| st.books.get(id)?.days.keys().next().copied())
                    .flatten();
                (first, today)
            }
        });
        let input = |day: Option<i32>, cx: &mut Context<Self>| {
            cx.new(|cx| {
                let mut field = TextInput::new("YYYY-MM-DD", None, cx);
                field.set_value(day.map(rs::date).unwrap_or_default());
                field
            })
        };
        self.reading_dates = Some(ReadingDates {
            ids,
            title,
            editing: existing.is_some(),
            finishing,
            bulk,
            start: input(start, cx),
            end: input(Some(end), cx),
            error: None,
        });
        self.push_modal(ActiveModal::ReadingDates);
        cx.notify();
    }

    pub fn save_reading_dates(&mut self, unmark: bool, cx: &mut Context<Self>) {
        let Some(form) = self.reading_dates.as_mut() else {
            return;
        };
        let result = if unmark {
            Ok(None)
        } else {
            modals::parse_reading_dates(
                &form.start.read(cx).value,
                &form.end.read(cx).value,
                rs::with(|st| rs::day_of(crate::store::now_unix(), &st.settings)),
            )
            .map(Some)
        };
        let result = result.and_then(|dates| {
            self.store.save_read_marks(
                &form.ids,
                dates,
                self.plan_settings.read_percent,
                self.plan_settings.read_min_count,
                self.fold_trad_simp,
            )
        });
        if let Err(message) = result {
            form.error = Some(message);
            cx.notify();
            return;
        }
        if form.finishing && !unmark {
            let id = &form.ids[0];
            if let Some(book) = self.store.books.iter().find(|b| b.id == *id) {
                rs::edit(|st| {
                    let b = st.books.entry(id.clone()).or_default();
                    b.title.clone_from(&book.title);
                    b.lang = book.lang;
                    b.finished = Some(crate::store::now_unix());
                });
                rs::book_changed(id);
                let _ = rs::save();
                self.store.refresh_reading_summary();
            }
        }
        if form.bulk {
            self.lib_selected_ids.clear();
        }
        let message = if unmark {
            "Unmarked as read"
        } else if form.editing {
            "Reading dates saved"
        } else {
            "Marked as read"
        };
        self.reading_dates = None;
        self.active_modal = None;
        self.trigger_library_recompute(cx);
        if self.route == Route::Book {
            self.trigger_book_analysis(cx);
        }
        self.push_toast(message.to_owned(), cx);
    }

    pub fn unmark_book_read(&mut self, id: &str) {
        let _ = self.store.save_read_marks(
            &[id.to_owned()],
            None,
            self.plan_settings.read_percent,
            self.plan_settings.read_min_count,
            self.fold_trad_simp,
        );
    }

    fn reload_synced_plan_settings(&mut self, cx: &mut Context<Self>) -> bool {
        let (fresh, _) = plan_core::Settings::load();
        let rule_changed = fresh.read_percent != self.plan_settings.read_percent
            || fresh.read_min_count != self.plan_settings.read_min_count;
        if fresh != self.plan_settings {
            self.plan_settings = fresh;
            self.sync_numeric_inputs(cx);
        }
        rule_changed
    }

    /// Re-apply `(read_percent, read_min_count)` to already-marked-read books
    /// (when `reselect_books` is true) and recompute cross-book learned words
    /// (`known::across_books`) off the UI thread, then merge into live `known.json`.
    pub fn trigger_read_rule_reconcile(
        &mut self,
        reselect_books: bool,
        debounce_ms: u64,
        always_recompute: bool,
        cx: &mut Context<Self>,
    ) {
        self.read_rule_gen = self.read_rule_gen.wrapping_add(1);
        let run_gen = self.read_rule_gen;
        let snapshots = self.store.read_book_snapshots();
        let has_active_read = snapshots.iter().any(|b| !b.no_words);
        let has_any_across = Lang::ALL
            .into_iter()
            .any(|l| !self.store.known.across_for(l).is_empty());
        if !has_active_read && !has_any_across {
            if always_recompute {
                self.trigger_library_recompute(cx);
                if self.route == Route::Book {
                    self.trigger_book_analysis(cx);
                }
            }
            return;
        }
        let percent = self.plan_settings.read_percent;
        let min_count = self.plan_settings.read_min_count;
        let fold_zh = self.fold_trad_simp;
        let hist_path = hanstat::history::History::path();
        cx.spawn(async move |this, cx| {
            if debounce_ms > 0 {
                cx.background_executor()
                    .timer(Duration::from_millis(debounce_ms))
                    .await;
                let still_current = this
                    .update(cx, |app, _| app.read_rule_gen == run_gen)
                    .unwrap_or(false);
                if !still_current {
                    return;
                }
            }
            let update = cx
                .background_executor()
                .spawn(async move {
                    crate::store::compute_read_rule_update(
                        &hist_path,
                        &snapshots,
                        percent,
                        min_count,
                        fold_zh,
                        reselect_books,
                    )
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.read_rule_gen != run_gen {
                    return;
                }
                let changed = app.store.apply_read_rule_update(update).unwrap_or(false);
                if changed || always_recompute {
                    app.trigger_library_recompute(cx);
                    if app.route == Route::Book {
                        app.trigger_book_analysis(cx);
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Persist a change to `plan_settings.read_percent` or `read_min_count`,
    /// re-apply it to already-marked books and across-books vocabulary, and
    /// refresh the Library & Reading Path.
    pub fn on_read_rule_changed(&mut self, debounce_ms: u64, cx: &mut Context<Self>) {
        let _ = self.plan_settings.save();
        crate::sync_backend::touch_sync_settings(&["reading_plan"]);
        self.trigger_read_rule_reconcile(true, debounce_ms, true, cx);
    }

    pub fn save_left_out(&mut self) {
        self.store.save_left_out(&mut self.plan_settings);
    }

    pub fn mark_word_known_for(&mut self, word: &str, lang: Lang, cx: &mut Context<Self>) {
        if !lang.is_zh() {
            self.store.known.set_lang_known_by_hand(lang, word, true);
        } else {
            self.store
                .known
                .set_known_by_hand(word, true, self.fold_trad_simp);
        }
        let _ = self.store.known.save();
        // A form marked on its own makes its dictionary form known too, as
        // the recompute will have it.
        let forms = self.store.known.dictionary_forms(lang, [word]);
        self.edit_knowledge(lang, |k| {
            k.add_listed(
                forms.iter().map(String::as_str).chain([word]),
                "Known".to_owned(),
            );
        });
        self.schedule_vocab_recompute(self.full_analysis.is_some(), cx);
        self.push_toast(format!("Marked “{word}” known"), cx);
    }

    /// Force `word` as a name in `lang`: Chinese in the user dictionary file,
    /// other languages in their own list in `known.json`.
    fn save_forced_name(&mut self, lang: Lang, word: &str) {
        if let Some(lw) = self.store.known.lang_words_mut(lang) {
            if !lw.names.iter().any(|w| w == word) {
                lw.names.push(word.to_owned());
                let _ = self.store.known.save();
            }
        } else {
            let (mut words, _) = hanstat::load_user_dict();
            if !words.iter().any(|w| w == word) {
                words.push(word.to_owned());
                let _ = hanstat::save_user_dict(&words);
                crate::views::vocab_modal::invalidate_user_dict_cache();
            }
        }
    }

    pub fn add_user_name(&mut self, word: &str, cx: &mut Context<Self>) {
        let lang = self
            .full_analysis
            .as_ref()
            .map_or(Lang::Zh, |a| a.book.lang);
        self.save_forced_name(lang, word);
        self.user_names.insert(word.to_owned());
        self.auto_refresh_done_key = None;
        crate::reader_state::invalidate_word_mark_cache();
        if let Some(a) = &mut self.full_analysis {
            std::sync::Arc::make_mut(&mut a.suggestions).retain(|c| c.word != word);
        }
        self.push_toast(
            format!("Added “{word}” to Names & terms — re-analysing…"),
            cx,
        );
        if self.store.open_book.is_some() {
            self.trigger_book_analysis(cx);
        } else {
            self.trigger_library_recompute(cx);
        }
    }

    pub fn toggle_book_section(&mut self, idx: usize, cx: &mut Context<Self>) {
        if let Some(a) = &mut self.full_analysis
            && let Some(slot) = a.included.get_mut(idx)
        {
            *slot = !*slot;
            let mut analysis_clone = a.clone();
            let settings = self.store.settings.clone();
            let known = self.store.known.clone();
            self.book_analysis_gen = self.book_analysis_gen.wrapping_add(1);
            let run_gen = self.book_analysis_gen;
            let known_rev = self.known_rev;
            self.book_analyzing = true;
            cx.notify();
            cx.spawn(async move |this, cx| {
                let (updated, entry) = cx
                    .background_executor()
                    .spawn(async move {
                        let entry = rebuild_book_report(&mut analysis_clone, &settings, &known);
                        (analysis_clone, entry)
                    })
                    .await;
                let _ = this.update(cx, |app, cx| {
                    if app.book_analysis_gen == run_gen {
                        app.book_analyzing = false;
                        let _ = app.store.history.refresh(entry);
                        app.store.rebuild_books_from_history();
                        app.full_analysis = Some(updated);
                        app.trigger_library_recompute(cx);
                        if app.known_rev != known_rev {
                            app.schedule_vocab_recompute(true, cx);
                        }
                        cx.notify();
                    }
                });
            })
            .detach();
        }
    }

    pub fn export_book_report_png(&mut self, cx: &mut Context<Self>) {
        let Some(analysis) = self.full_analysis.clone() else {
            return;
        };
        let title = analysis
            .report
            .title
            .clone()
            .or_else(|| self.store.open_book.as_ref().map(|b| b.title.clone()))
            .unwrap_or_else(|| "Untitled book".to_owned());
        self.close_all_popups();
        let theme = if self.theme().dark {
            THEMES[0]
        } else {
            THEMES[3]
        };
        self.report_dialog = Some(ReportDialog {
            analysis,
            title,
            theme,
            personal: false,
            general_data: ReportState::Idle,
            personal_data: ReportState::Idle,
            preview: None,
            cancel: Arc::default(),
        });
        self.push_modal(ActiveModal::BookReport);
        self.refresh_report_preview(cx);
    }

    pub fn refresh_report_preview(&mut self, cx: &mut Context<Self>) {
        let Some(dialog) = &mut self.report_dialog else {
            return;
        };
        dialog.preview = None;
        cx.notify();
        let epoch = self.modal_epoch;
        let theme = dialog.theme;
        let personal = dialog.personal;
        if let Some(data) = dialog.data().cloned() {
            cx.spawn(async move |this, cx| {
                let preview = cx
                    .background_executor()
                    .spawn(async move {
                        rgba_to_render_image(book_report_export::render(&data, theme, 1))
                    })
                    .await;
                let _ = this.update(cx, |app, cx| {
                    if let Some(dialog) = &mut app.report_dialog
                        && app.modal_epoch == epoch
                        && dialog.personal == personal
                        && dialog.theme == theme
                    {
                        dialog.preview = Some(preview);
                        cx.notify();
                    }
                });
            })
            .detach();
            return;
        }
        // Segmentation is independent of the selected palette. Prepare each
        // edition only once, including when switching while a job is pending.
        if !matches!(dialog.state(), ReportState::Idle) {
            return;
        }
        if personal {
            dialog.personal_data = ReportState::Preparing;
        } else {
            dialog.general_data = ReportState::Preparing;
        }
        let analysis = dialog.analysis.clone();
        let title = dialog.title.clone();
        let cancel = dialog.cancel.clone();
        let settings = &self.store.settings;
        let reader = personal.then(|| {
            let lang = analysis.book.lang;
            let style_offset = if settings.writing_style && lang.is_zh() {
                analysis.style_score.map_or(0., |score| {
                    hanstat::style::target_offset(score, settings.style_weight)
                })
            } else {
                0.
            };
            Personal {
                cpm: settings.effective_cpm_of(lang, rs::measured_now_of(lang)),
                style_offset,
                status_counts: analysis.overview.status_counts,
            }
        });
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { BookReportData::prepare(&analysis, title, reader, &cancel) })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.active_modal != Some(ActiveModal::BookReport) || epoch != app.modal_epoch {
                    return;
                }
                let Some(dialog) = &mut app.report_dialog else {
                    return;
                };
                let state = match result {
                    Ok(data) => ReportState::Ready(Arc::new(data)),
                    Err(e) => ReportState::Failed(e),
                };
                if personal {
                    dialog.personal_data = state;
                } else {
                    dialog.general_data = state;
                }
                if dialog.personal == personal {
                    app.refresh_report_preview(cx);
                }
            });
        })
        .detach();
    }

    pub fn save_book_report_png(&mut self, cx: &mut Context<Self>) {
        let Some(dialog) = self.report_dialog.as_ref().filter(|d| d.preview.is_some()) else {
            return;
        };
        let Some(data) = dialog.data().cloned() else {
            return;
        };
        let theme = dialog.theme;
        let mode = if dialog.personal {
            "personal"
        } else {
            "general"
        };
        let default_name = format!("{}-{mode}.png", data.title);
        cx.spawn(async move |this, cx| {
            let Some(handle) = rfd::AsyncFileDialog::new()
                .set_file_name(&default_name)
                .add_filter("PNG Image", &["png"])
                .save_file()
                .await
            else {
                return;
            };
            let path = handle.path().to_path_buf();
            let disp = path.display().to_string();
            let result = cx
                .background_executor()
                .spawn(async move {
                    book_report_export::render(&data, theme, book_report_export::PRINT_SCALE)
                        .save_with_format(path, image::ImageFormat::Png)
                })
                .await;
            let _ = this.update(cx, |app, cx| match result {
                Ok(()) => app.push_toast(format!("Saved {mode} report to {disp}"), cx),
                Err(e) => app.push_toast(format!("PNG save failed: {e}"), cx),
            });
        })
        .detach();
    }

    pub fn open_quote_modal(
        &mut self,
        quote: String,
        book_title: String,
        chapter_label: String,
        cx: &mut Context<Self>,
    ) {
        self.close_all_popups();
        self.quote_text = quote;
        self.quote_book_title = book_title.clone();
        self.quote_chapter_label = chapter_label;
        self.quote_title_input
            .update(cx, |i, _| i.value = book_title);
        self.quote_author_input.update(cx, |i, _| i.value.clear());
        let today = hanstat::reading_stats::local_now()
            .strftime("%Y-%m-%d")
            .to_string();
        self.quote_date_input.update(cx, |i, _| i.value = today);
        self.quote_theme_id = if let Some(ref qp) = self.reader_prefs.quote_prefs {
            self.quote_aspect = match qp.ratio.as_str() {
                "square" => crate::quote_export::QuoteAspect::Square,
                "horizontal" => crate::quote_export::QuoteAspect::Horizontal,
                _ => crate::quote_export::QuoteAspect::Vertical,
            };
            self.quote_direction_follow = qp.direction == "follow";
            self.quote_vertical = if self.quote_direction_follow {
                self.reader_layout == ReaderLayoutMode::Vertical
            } else {
                qp.direction == "vertical"
            };
            self.quote_font_name = qp.quote_font.clone();
            self.quote_title_font_name = qp.title_font.clone();
            self.quote_show_chapter = qp.show_chapter;
            self.quote_show_date = qp.show_date;
            self.quote_show_seal = qp.show_seal;
            if qp.theme == "follow" || qp.theme.is_empty() {
                self.reader_theme_id.clone()
            } else {
                qp.theme.clone()
            }
        } else {
            self.quote_direction_follow = true;
            self.quote_vertical = self.reader_layout == ReaderLayoutMode::Vertical;
            self.reader_theme_id.clone()
        };
        self.quote_overflow = false;
        self.quote_preview = None;
        self.quote_preview_key.clear();
        self.push_modal(ActiveModal::QuoteCard);
        cx.notify();
    }

    pub fn save_quote_prefs(&mut self) {
        let ratio = match self.quote_aspect {
            crate::quote_export::QuoteAspect::Square => "square",
            crate::quote_export::QuoteAspect::Horizontal => "horizontal",
            crate::quote_export::QuoteAspect::Vertical => "portrait",
        }
        .to_owned();
        let direction = if self.quote_direction_follow {
            "follow"
        } else if self.quote_vertical {
            "vertical"
        } else {
            "horizontal"
        }
        .to_owned();
        self.reader_prefs.quote_prefs = Some(crate::reader_state::SavedQuotePrefs {
            theme: if self.quote_theme_id == self.reader_theme_id {
                "follow".to_owned()
            } else {
                self.quote_theme_id.clone()
            },
            direction,
            ratio,
            style: "classic".to_owned(),
            quote_font: self.quote_font_name.clone(),
            title_font: self.quote_title_font_name.clone(),
            show_chapter: self.quote_show_chapter,
            show_date: self.quote_show_date,
            show_seal: self.quote_show_seal,
        });
        self.save_reader_prefs();
    }

    fn resolve_quote_font_path(&self, family_name: Option<&str>) -> Option<std::path::PathBuf> {
        let name = family_name?.trim();
        if name.is_empty() {
            return None;
        }
        self.reader_fonts
            .iter()
            .find(|f| f.name.eq_ignore_ascii_case(name))
            .and_then(|f| f.paths.first().cloned())
    }

    pub fn quote_options(&self, cx: &Context<Self>) -> QuoteOptions {
        let vertical = if self.quote_direction_follow {
            self.reader_layout == ReaderLayoutMode::Vertical
        } else {
            self.quote_vertical
        };
        QuoteOptions {
            vertical,
            author: self.quote_author_input.read(cx).value.trim().to_owned(),
            date: self.quote_date_input.read(cx).value.trim().to_owned(),
            use_sans: self.quote_use_sans,
            quote_font_path: self.resolve_quote_font_path(self.quote_font_name.as_deref()),
            title_font_path: self.resolve_quote_font_path(self.quote_title_font_name.as_deref()),
            show_chapter: self.quote_show_chapter,
            show_date: self.quote_show_date,
            show_seal: self.quote_show_seal,
        }
    }

    pub fn copy_quote_card_to_clipboard(&mut self, cx: &mut Context<Self>) {
        let rth = crate::theme::resolve_reader_theme(&self.quote_theme_id, &self.custom_themes);
        let opts = self.quote_options(cx);
        let quote_text = self.quote_text.clone();
        let book_title = self.quote_book_title.clone();
        let ch_label = self.quote_chapter_label.clone();
        let aspect = self.quote_aspect;
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    crate::quote_export::encode_quote_card_png_bytes(
                        &quote_text,
                        &book_title,
                        &ch_label,
                        aspect,
                        &opts,
                        &rth,
                    )
                })
                .await;
            let _ = this.update(cx, |app, cx| match res {
                Ok(png_bytes) => {
                    let img = gpui::Image::from_bytes(gpui::ImageFormat::Png, png_bytes);
                    cx.write_to_clipboard(gpui::ClipboardItem::new_image(&img));
                    app.push_toast("Copied quote card image to clipboard", cx);
                }
                Err(e) => app.push_toast(e, cx),
            });
        })
        .detach();
    }

    pub fn save_quote_card_dialog(&mut self, cx: &mut Context<Self>) {
        let default_name = format!("{}-quote.png", self.quote_book_title);
        let rth = crate::theme::resolve_reader_theme(&self.quote_theme_id, &self.custom_themes);
        let opts = self.quote_options(cx);
        let quote_text = self.quote_text.clone();
        let book_title = self.quote_book_title.clone();
        let ch_label = self.quote_chapter_label.clone();
        let aspect = self.quote_aspect;
        cx.spawn(async move |this, cx| {
            let picked = rfd::AsyncFileDialog::new()
                .set_file_name(&default_name)
                .add_filter("PNG Image", &["png"])
                .save_file()
                .await;
            let Some(handle) = picked else {
                return;
            };
            let path = handle.path().to_path_buf();
            let disp = path.display().to_string();
            let res = cx
                .background_executor()
                .spawn(async move {
                    save_quote_card_png(
                        &path,
                        &quote_text,
                        &book_title,
                        &ch_label,
                        aspect,
                        &opts,
                        &rth,
                    )
                })
                .await;
            let _ = this.update(cx, |app, cx| match res {
                Ok(()) => app.push_toast(format!("Saved quote card to {disp}"), cx),
                Err(e) => app.push_toast(e, cx),
            });
        })
        .detach();
    }

    pub fn open_sync_modal(&mut self, tab: SyncTab, cx: &mut Context<Self>) {
        self.open_menu = None;
        self.sync_tab = tab;
        if self.lan_server.is_none() {
            match LanSyncServer::start_background() {
                Ok(srv) => {
                    self.lan_error = None;
                    self.lan_server = Some(srv);
                }
                Err(e) => self.lan_error = Some(e),
            }
        }
        if tab == SyncTab::AndroidLan
            && let Some(srv) = self.lan_server.as_mut()
            && srv.pairing.is_none()
            && let Err(e) = srv.start_pairing(None)
        {
            self.lan_error = Some(e);
        }
        cx.spawn(async move |this, cx| {
            let sizes = cx
                .background_executor()
                .spawn(async { hanstat::dict::bundle::list(&hanstat::dict::root()) })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.sync_dictionaries = Some((sizes.len(), sizes.iter().map(|d| d.bytes).sum()));
                cx.notify();
            });
        })
        .detach();
        self.push_modal(ActiveModal::Sync);
        cx.notify();
    }

    /// A phone or Dropbox can't sync until the user does something, or it has
    /// failed several times.
    pub fn sync_needs_attention(&self) -> bool {
        let phones = self.lan_server.as_ref().map(|s| s.paired_peers());
        let phones = phones.unwrap_or_default();
        let mut keys: Vec<&str> = phones.iter().map(|p| p.id.as_str()).collect();
        if is_dropbox_connected() {
            keys.push(crate::sync_status::DROPBOX);
        }
        crate::sync_status::needs_attention(keys.into_iter())
    }

    pub fn connect_dropbox_pkce(&mut self, cx: &mut Context<Self>) {
        match start_dropbox_pkce_oauth() {
            Ok((url, rx)) => {
                cx.open_url(&url);
                self.dropbox_status = Some("Waiting for Dropbox browser authorization…".to_owned());
                self.push_toast("Opened Dropbox PKCE authorization in your browser", cx);
                cx.spawn(async move |this, cx| {
                    let res = cx
                        .background_executor()
                        .spawn(async move {
                            rx.recv()
                                .unwrap_or_else(|_| Err("Dropbox OAuth listener closed".to_owned()))
                        })
                        .await;
                    let _ = this.update(cx, |app, cx| {
                        match res {
                            Ok(msg) => {
                                app.dropbox_config = load_dropbox_config();
                                app.dropbox_status = Some(msg.clone());
                                app.push_toast(msg, cx);
                                app.sync_dropbox_now(cx);
                            }
                            Err(e) => {
                                app.dropbox_status = Some(e.clone());
                                app.push_toast(e, cx);
                            }
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
            Err(e) => {
                self.dropbox_status = Some(e.clone());
                self.push_toast(e, cx);
            }
        }
    }

    pub fn save_catalogue_prefs(&self) {
        let prefs = CataloguePrefs {
            levels: self.du_level_filter.clone(),
            kind: self.du_kind_filter.map(str::to_owned),
            sort: self.du_sort,
            hide_imported: self.du_hide_imported,
            include_notes: Some(self.jj_include_notes),
            duru_hide_imported: self.duru_hide_imported,
        };
        if let Ok(bytes) = serde_json::to_vec(&prefs) {
            let _ = hanstat::saver::write(&CataloguePrefs::path(), bytes);
        }
    }

    pub fn set_duchinese_enabled(&mut self, enabled: bool, cx: &mut Context<Self>) {
        self.store.settings.duchinese.enabled = enabled;
        if !enabled {
            if self.catalogue_tab == CatalogueTab::DuChinese {
                self.catalogue_tab = CatalogueTab::Jjwxc;
            }
            self.du_entries.clear();
            self.du_loading = false;
            self.du_show_signin = false;
            self.du_estimate_gen = self.du_estimate_gen.wrapping_add(1);
            self.du_estimate_remaining = None;
            self.du_estimate_paused = None;
        }
        let _ = self.store.settings.save();
        cx.notify();
    }

    pub fn refresh_duchinese_imported(&mut self, cx: &mut Context<Self>) {
        let books: Vec<(String, std::path::PathBuf)> = self
            .store
            .books
            .iter()
            .map(|b| (b.id.clone(), b.path.clone()))
            .collect();
        cx.spawn(async move |this, cx| {
            let map = cx
                .background_executor()
                .spawn(async move { scan_imported_duchinese_books(&books) })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.du_imported_books = map;
                cx.notify();
            });
        })
        .detach();
    }

    pub fn load_duchinese_catalogue(&mut self, cx: &mut Context<Self>) {
        if !self.store.settings.duchinese.enabled || self.du_loading {
            return;
        }
        self.refresh_duchinese_imported(cx);
        self.du_loading = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { fetch_duchinese_catalogue() })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.du_loading = false;
                if !app.store.settings.duchinese.enabled {
                    cx.notify();
                    return;
                }
                match res {
                    Ok(list) => {
                        app.push_toast(format!("Loaded {} DuChinese titles", list.len()), cx);
                        app.du_entries = list;
                        app.fetch_duchinese_covers_batch(cx);
                        app.refresh_duchinese_estimates(cx);
                    }
                    Err(e) => app.push_toast(e, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn load_slow_chinese_catalogue(&mut self, cx: &mut Context<Self>) {
        if self.slow_loading {
            return;
        }
        self.slow_loading = true;
        let books: Vec<_> = self
            .store
            .books
            .iter()
            .filter(|b| {
                b.path
                    .extension()
                    .is_some_and(|x| x.eq_ignore_ascii_case("epub"))
            })
            .map(|b| (b.id.clone(), b.path.clone()))
            .collect();
        cx.spawn(async move |this, cx| {
            let (cached, imported) = cx
                .background_executor()
                .spawn(async move {
                    let cached = crate::catalogues_backend::cached_slow_archive();
                    let imported = books
                        .into_iter()
                        .filter_map(|(id, path)| {
                            crate::catalogues_backend::slow_episode_key(&path).map(|key| (key, id))
                        })
                        .collect::<Vec<_>>();
                    (cached, imported)
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.slow_episodes.is_empty() {
                    app.slow_episodes = cached;
                }
                for (key, id) in imported {
                    app.slow_imported.entry(key).or_insert(id);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { fetch_slow_chinese_catalogue() })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.slow_loading = false;
                match res {
                    Ok(list) => {
                        app.push_toast(format!("Loaded {} Slow Chinese episodes", list.len()), cx);
                        app.slow_episodes = list;
                    }
                    Err(e) => app.push_toast(e, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn import_slow_chinese_ep(&mut self, ep: SlowEpisode, cx: &mut Context<Self>) {
        let with_audio = !self.slow_transcript_only;
        self.push_toast(
            format!(
                "Downloading “{}”{}…",
                ep.title,
                if with_audio {
                    " (with audio)"
                } else {
                    " (transcript)"
                }
            ),
            cx,
        );
        cx.spawn(async move |this, cx| {
            let title = ep.title.clone();
            let key = ep.path.clone();
            let res = cx
                .background_executor()
                .spawn(async move { download_slow_chinese_episode_opts(&ep, with_audio) })
                .await;
            let _ = this.update(cx, |app, cx| match res {
                Ok(path) => {
                    app.active_modal = None;
                    match app.open_path_in_reader(&path, Some(&title), true, cx) {
                        Ok(()) => {
                            if let Some(book) = app.store.open_book.as_ref() {
                                app.slow_imported.insert(key, book.id.clone());
                            }
                            app.push_toast(format!("Imported “{title}”"), cx);
                            app.maybe_prompt_new_languages(&[Lang::Zh], cx);
                        }
                        Err(e) => app.push_toast(e, cx),
                    }
                }
                Err(e) => app.push_toast(e, cx),
            });
        })
        .detach();
    }

    pub fn sign_in_duchinese_email(&mut self, cx: &mut Context<Self>) {
        if !self.store.settings.duchinese.enabled {
            return;
        }
        let email = self.du_email_input.read(cx).value.trim().to_owned();
        let pass = self.du_password_input.read(cx).value.clone();
        if email.is_empty() || pass.is_empty() {
            self.push_toast("Enter both DuChinese email and password", cx);
            return;
        }
        self.push_toast("Signing in to DuChinese…", cx);
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { duchinese_sign_in(&email, &pass) })
                .await;
            let _ = this.update(cx, |app, cx| {
                if !app.store.settings.duchinese.enabled {
                    return;
                }
                match res {
                    Ok(msg) => {
                        app.du_show_signin = false;
                        app.du_estimate_paused = None;
                        app.du_estimate_failed.clear();
                        release_duchinese_hold();
                        app.push_toast(msg, cx);
                        app.load_duchinese_catalogue(cx);
                    }
                    Err(e) => app.push_toast(format!("DuChinese sign-in failed: {e}"), cx),
                }
            });
        })
        .detach();
    }

    pub fn sign_in_duchinese_cookie(&mut self, cx: &mut Context<Self>) {
        if !self.store.settings.duchinese.enabled {
            return;
        }
        let raw = self.du_cookie_input.read(cx).value.trim().to_owned();
        if raw.is_empty() {
            self.push_toast("Paste a DuChinese Cookie header first", cx);
            return;
        }
        self.push_toast("Verifying DuChinese session cookie…", cx);
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { duchinese_sign_in_cookie(&raw) })
                .await;
            let _ = this.update(cx, |app, cx| {
                if !app.store.settings.duchinese.enabled {
                    return;
                }
                match res {
                    Ok(msg) => {
                        app.du_show_signin = false;
                        app.du_estimate_paused = None;
                        app.du_estimate_failed.clear();
                        release_duchinese_hold();
                        app.push_toast(msg, cx);
                        app.load_duchinese_catalogue(cx);
                    }
                    Err(e) => app.push_toast(e, cx),
                }
            });
        })
        .detach();
    }

    pub fn sign_out_duchinese(&mut self, cx: &mut Context<Self>) {
        match duchinese_sign_out() {
            Ok(()) => {
                self.du_entries.clear();
                self.du_estimate_gen = self.du_estimate_gen.wrapping_add(1);
                self.du_estimate_remaining = None;
                self.du_estimate_paused = None;
                self.du_estimate_failed.clear();
                self.push_toast("Signed out of DuChinese", cx);
                cx.notify();
            }
            Err(e) => self.push_toast(format!("Sign-out failed: {e}"), cx),
        }
    }

    /// Best available coverage percentage and source note for a DuChinese title:
    /// full Library stats if already imported and analysed, otherwise the cached/computed
    /// first-chapter (or full-article) fit estimate for the current vocabulary snapshot.
    pub fn du_effective_coverage(
        &self,
        course: &hanstat::duchinese_core::data::Course,
    ) -> Option<(f64, String)> {
        let imported_id = self
            .du_imported_books
            .get(&(course.id, self.du_traditional))
            .or_else(|| {
                self.du_imported_books
                    .get(&(course.id, !self.du_traditional))
            });
        if let Some(bid) = imported_id
            && let Some(row) = self.store.books.iter().find(|b| b.id == *bid)
            && let Some(pct) = row.known_pct
        {
            return Some((pct, "whole book".to_owned()));
        }
        let est = self.du_estimates.get(&course.id)?;
        if !duchinese_estimate_matches(est, &self.du_estimate_key) {
            return None;
        }
        let note = if course.article.is_some() {
            "whole article".to_owned()
        } else {
            format!("ch. {}", est.chapter)
        };
        Some((est.percent, note))
    }

    /// Indices into `self.du_entries` matching the active DuChinese filters and sort order.
    pub fn filtered_du_indices(&self, search_q: &str) -> Vec<usize> {
        let mut out: Vec<usize> = self
            .du_entries
            .iter()
            .enumerate()
            .filter(|(_, item)| {
                let lv_ok = self.du_level_filter.is_empty()
                    || self.du_level_filter.iter().any(|lv| {
                        item.level.eq_ignore_ascii_case(lv)
                            || item.course.levels.iter().any(|raw| {
                                hanstat::duchinese_core::data::Level::parse(raw)
                                    .is_some_and(|l| l.label().eq_ignore_ascii_case(lv))
                            })
                    });
                let kind_ok = match self.du_kind_filter {
                    None => true,
                    Some("Story") => item.kind == "Story",
                    Some("Course") => item.kind == "Course" || item.kind == "Collection",
                    Some("Article") => item.kind == "Article" || item.course.article.is_some(),
                    Some(_) => true,
                };
                let q_ok = search_q.is_empty()
                    || item.title.to_lowercase().contains(search_q)
                    || item.course.description.to_lowercase().contains(search_q)
                    || item.level.to_lowercase().contains(search_q)
                    || item.kind.to_lowercase().contains(search_q);
                let imp_ok = !self.du_hide_imported
                    || !self
                        .du_imported_books
                        .contains_key(&(item.course.id, self.du_traditional));
                lv_ok && kind_ok && q_ok && imp_ok
            })
            .map(|(idx, _)| idx)
            .collect();

        match self.du_sort {
            DuSort::BestFit => {
                out.sort_by(|&a, &b| {
                    let ea = &self.du_entries[a];
                    let eb = &self.du_entries[b];
                    let ca = self.du_effective_coverage(&ea.course).map(|(p, _)| p);
                    let cb = self.du_effective_coverage(&eb.course).map(|(p, _)| p);
                    match (ca, cb) {
                        (Some(pa), Some(pb)) => {
                            pb.partial_cmp(&pa).unwrap_or(std::cmp::Ordering::Equal)
                        }
                        (Some(_), None) => std::cmp::Ordering::Less,
                        (None, Some(_)) => std::cmp::Ordering::Greater,
                        (None, None) => std::cmp::Ordering::Equal,
                    }
                    .then_with(|| ea.level_rank.cmp(&eb.level_rank))
                    .then_with(|| ea.title.to_lowercase().cmp(&eb.title.to_lowercase()))
                });
            }
            DuSort::Level => {
                out.sort_by(|&a, &b| {
                    let ea = &self.du_entries[a];
                    let eb = &self.du_entries[b];
                    ea.level_rank
                        .cmp(&eb.level_rank)
                        .then_with(|| ea.title.to_lowercase().cmp(&eb.title.to_lowercase()))
                });
            }
            DuSort::Newest => {
                out.sort_by(|&a, &b| {
                    let ea = &self.du_entries[a];
                    let eb = &self.du_entries[b];
                    eb.course
                        .release_at
                        .as_deref()
                        .unwrap_or("")
                        .cmp(ea.course.release_at.as_deref().unwrap_or(""))
                        .then_with(|| eb.course.id.cmp(&ea.course.id))
                });
            }
            DuSort::Title => {
                out.sort_by(|&a, &b| {
                    self.du_entries[a]
                        .title
                        .to_lowercase()
                        .cmp(&self.du_entries[b].title.to_lowercase())
                });
            }
            DuSort::Chapters => {
                out.sort_by(|&a, &b| {
                    let ea = &self.du_entries[a];
                    let eb = &self.du_entries[b];
                    eb.chapters
                        .cmp(&ea.chapters)
                        .then_with(|| ea.title.to_lowercase().cmp(&eb.title.to_lowercase()))
                });
            }
        }
        out
    }

    /// Recompute cached DuChinese fit estimates locally (zero network) and then
    /// gently fetch first chapters in the background for currently shown rows
    /// (or the entire catalogue when `du_estimate_all` is enabled).
    pub fn refresh_duchinese_estimates(&mut self, cx: &mut Context<Self>) {
        if !self.store.settings.duchinese.enabled || self.du_entries.is_empty() {
            self.du_estimate_remaining = None;
            return;
        }
        self.du_estimate_gen = self.du_estimate_gen.wrapping_add(1);
        let est_gen = self.du_estimate_gen;

        let search_q = self.du_search_input.read(cx).value.trim().to_lowercase();
        let shown_indices = self.filtered_du_indices(&search_q);
        let known_snap = self.store.known.clone();
        let settings_snap = self.store.settings.clone();
        let segmenter = self.default_segmenter;
        let traditional = self.du_traditional;
        let fit_all = self.du_estimate_all;
        let signed_in = duchinese_signed_in();

        let library_has_pct: HashSet<u64> = self
            .du_imported_books
            .iter()
            .filter_map(|(&(cid, _), bid)| {
                self.store
                    .books
                    .iter()
                    .find(|b| b.id == *bid && b.known_pct.is_some())
                    .map(|_| cid)
            })
            .collect();

        let all_courses: Vec<hanstat::duchinese_core::data::Course> =
            self.du_entries.iter().map(|e| e.course.clone()).collect();

        // Build prioritized background fetch queue: visible rows first (excluding
        // premium articles so mere scrolling never downloads whole paid articles),
        // then optionally the rest of the catalogue when "Estimate all" is active.
        let mut queue: Vec<hanstat::duchinese_core::data::Course> = Vec::new();
        let mut queued: HashSet<u64> = HashSet::new();
        for idx in shown_indices {
            let c = &self.du_entries[idx].course;
            let premium_article = c.article.as_ref().is_some_and(|a| !a.free);
            if !library_has_pct.contains(&c.id) && !premium_article && queued.insert(c.id) {
                queue.push(c.clone());
                if queue.len() >= self.du_limit {
                    break;
                }
            }
        }
        if fit_all {
            for e in &self.du_entries {
                let c = &e.course;
                let premium_article = c.article.as_ref().is_some_and(|a| !a.free);
                if !library_has_pct.contains(&c.id)
                    && (!premium_article || signed_in)
                    && queued.insert(c.id)
                {
                    queue.push(c.clone());
                }
            }
        }

        cx.spawn(async move |this, cx| {
            // Phase 1: load knowledge, load estimates.json, and recompute any stale
            // entries whose `.crd` is already cached on disk (zero network traffic).
            let (inputs, has_knowledge, disk_estimates) = cx
                .background_executor()
                .spawn(async move {
                    let (inputs, has_knowledge) = build_duchinese_estimate_inputs(
                        &known_snap,
                        &settings_snap,
                        segmenter,
                        traditional,
                    );
                    let mut cache = load_cached_duchinese_estimates();
                    if has_knowledge {
                        let mut changed = false;
                        for course in &all_courses {
                            if cache
                                .get(&course.id)
                                .is_some_and(|e| duchinese_estimate_matches(e, &inputs.key))
                            {
                                continue;
                            }
                            if let Ok(DuEstimateResult::Ready(est)) = estimate_duchinese_course(
                                course,
                                &inputs,
                                cache.get(&course.id),
                                false,
                                true,
                            ) {
                                cache.insert(course.id, est);
                                changed = true;
                            }
                        }
                        if changed {
                            save_cached_duchinese_estimates(&cache);
                        }
                    }
                    (inputs, has_knowledge, cache)
                })
                .await;

            let should_continue = this
                .update(cx, |app, cx| {
                    if app.du_estimate_gen != est_gen {
                        return false;
                    }
                    app.du_estimate_key = inputs.key.clone();
                    app.du_has_knowledge = has_knowledge;
                    app.du_estimates = disk_estimates;
                    if !has_knowledge || app.du_estimate_paused.is_some() {
                        app.du_estimate_remaining = None;
                        cx.notify();
                        return false;
                    }
                    cx.notify();
                    true
                })
                .unwrap_or(false);

            if !should_continue {
                return;
            }

            // Filter queue to courses still missing a current estimate.
            let pending: Vec<hanstat::duchinese_core::data::Course> = this
                .update(cx, |app, _| {
                    queue
                        .into_iter()
                        .filter(|c| {
                            !app.du_estimates
                                .get(&c.id)
                                .is_some_and(|e| duchinese_estimate_matches(e, &inputs.key))
                        })
                        .collect()
                })
                .unwrap_or_default();

            if pending.is_empty() {
                let _ = this.update(cx, |app, cx| {
                    if app.du_estimate_gen == est_gen {
                        app.du_estimate_remaining = None;
                        cx.notify();
                    }
                });
                return;
            }

            let total_pending = pending.len();
            let mut unsaved = 0usize;
            for (pos, course) in pending.into_iter().enumerate() {
                let left = total_pending.saturating_sub(pos);
                let existing = this
                    .update(cx, |app, cx| {
                        let open = app.active_modal == Some(ActiveModal::Catalogues)
                            && app.catalogue_tab == CatalogueTab::DuChinese;
                        if app.du_estimate_gen != est_gen
                            || !app.store.settings.duchinese.enabled
                            || !open
                            || app.du_estimate_paused.is_some()
                        {
                            return None;
                        }
                        if app
                            .du_estimates
                            .get(&course.id)
                            .is_some_and(|e| duchinese_estimate_matches(e, &inputs.key))
                        {
                            return Some(None);
                        }
                        app.du_estimate_remaining = Some(left);
                        cx.notify();
                        Some(Some(app.du_estimates.get(&course.id).cloned()))
                    })
                    .ok()
                    .flatten();

                let Some(maybe_existing) = existing else {
                    break;
                };
                let Some(existing_opt) = maybe_existing else {
                    continue;
                };

                let inputs_c = inputs.clone();
                let course_c = course.clone();
                let res = cx
                    .background_executor()
                    .spawn(async move {
                        estimate_duchinese_course(
                            &course_c,
                            &inputs_c,
                            existing_opt.as_ref(),
                            true,
                            true,
                        )
                    })
                    .await;

                let mut pause_now = false;
                let mut flush_snapshot = None;
                let _ = this.update(cx, |app, cx| {
                    if app.du_estimate_gen != est_gen {
                        pause_now = true;
                        return;
                    }
                    match res {
                        Ok(DuEstimateResult::Ready(est)) => {
                            app.du_estimates.insert(course.id, est);
                            app.du_estimate_failed.remove(&course.id);
                            unsaved += 1;
                            if unsaved >= 5 {
                                flush_snapshot = Some(app.du_estimates.clone());
                                unsaved = 0;
                            }
                            cx.notify();
                        }
                        Ok(DuEstimateResult::Unavailable) => {}
                        Err(e) => {
                            if duchinese_error_pauses_background(&e) {
                                app.du_estimate_paused = Some(e.to_string());
                                app.du_estimate_remaining = None;
                                if unsaved > 0 {
                                    flush_snapshot = Some(app.du_estimates.clone());
                                    unsaved = 0;
                                }
                                pause_now = true;
                                cx.notify();
                            }
                        }
                    }
                });

                if let Some(snap) = flush_snapshot {
                    cx.background_executor()
                        .spawn(async move { save_cached_duchinese_estimates(&snap) })
                        .await;
                }
                if pause_now {
                    break;
                }
            }

            let final_snap = this
                .update(cx, |app, cx| {
                    if app.du_estimate_gen == est_gen {
                        app.du_estimate_remaining = None;
                        cx.notify();
                    }
                    (unsaved > 0).then(|| app.du_estimates.clone())
                })
                .ok()
                .flatten();
            if let Some(snap) = final_snap {
                cx.background_executor()
                    .spawn(async move { save_cached_duchinese_estimates(&snap) })
                    .await;
            }
        })
        .detach();
    }

    /// Estimate vocabulary coverage for a single DuChinese title on demand
    /// (foreground pacing; works for premium articles when signed in).
    pub fn estimate_duchinese_single(
        &mut self,
        course: hanstat::duchinese_core::data::Course,
        cx: &mut Context<Self>,
    ) {
        let cid = course.id;
        if !self.store.settings.duchinese.enabled || !self.du_estimating_ids.insert(cid) {
            return;
        }
        self.du_estimate_failed.remove(&cid);
        release_duchinese_hold();
        let known_snap = self.store.known.clone();
        let settings_snap = self.store.settings.clone();
        let segmenter = self.default_segmenter;
        let traditional = self.du_traditional;
        let existing = self.du_estimates.get(&cid).cloned();
        cx.notify();

        cx.spawn(async move |this, cx| {
            let res =
                cx.background_executor()
                    .spawn(async move {
                        let (inputs, has_knowledge) = build_duchinese_estimate_inputs(
                            &known_snap,
                            &settings_snap,
                            segmenter,
                            traditional,
                        );
                        if !has_knowledge {
                            return Err("Set up known words or Anki first to estimate difficulty"
                                .to_owned());
                        }
                        match estimate_duchinese_course(
                            &course,
                            &inputs,
                            existing.as_ref(),
                            true,
                            false,
                        ) {
                            Ok(DuEstimateResult::Ready(est)) => {
                                let mut all = load_cached_duchinese_estimates();
                                all.insert(cid, est.clone());
                                save_cached_duchinese_estimates(&all);
                                Ok((inputs.key, est))
                            }
                            Ok(DuEstimateResult::Unavailable) => {
                                Err("Its text requires a DuChinese subscription".to_owned())
                            }
                            Err(e) => Err(e.to_string()),
                        }
                    })
                    .await;

            let _ = this.update(cx, |app, cx| {
                app.du_estimating_ids.remove(&cid);
                match res {
                    Ok((key, est)) => {
                        app.du_estimate_key = key;
                        app.du_has_knowledge = true;
                        app.du_estimates.insert(cid, est);
                    }
                    Err(msg) => {
                        app.du_estimate_failed.insert(cid, msg.clone());
                        app.push_toast(msg, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn toggle_duchinese_estimate_all(&mut self, cx: &mut Context<Self>) {
        self.du_estimate_all = !self.du_estimate_all;
        self.store.settings.duchinese.fit_all = self.du_estimate_all;
        let _ = self.store.settings.save();
        if self.du_estimate_all {
            self.du_estimate_paused = None;
            release_duchinese_hold();
            self.refresh_duchinese_estimates(cx);
        } else {
            self.du_estimate_gen = self.du_estimate_gen.wrapping_add(1);
            self.du_estimate_remaining = None;
        }
        cx.notify();
    }

    pub fn resume_duchinese_estimates(&mut self, cx: &mut Context<Self>) {
        self.du_estimate_paused = None;
        release_duchinese_hold();
        self.refresh_duchinese_estimates(cx);
        cx.notify();
    }

    pub fn import_duchinese_entry(&mut self, entry: DuEntry, cx: &mut Context<Self>) {
        let edition = (entry.course.id, self.du_traditional);
        if !self.store.settings.duchinese.enabled || self.du_downloading.contains_key(&edition) {
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        self.du_downloading.insert(edition, cancel.clone());
        let previous = self.du_imported_books.get(&edition).cloned();
        let trad = self.du_traditional;
        let trans = self.du_translations;
        let audio = self.du_with_audio;
        let title = entry.title.clone();
        let settings = self.store.settings.clone();
        let known = self.store.known.clone();
        let segmenter = self.default_segmenter;
        self.push_toast(format!("Downloading “{title}”…"), cx);
        cx.spawn(async move |this, cx| {
            let course = entry.course;
            let res = cx
                .background_executor()
                .spawn(async move {
                    let path = import_duchinese_course(&course, trad, trans, audio, &cancel)?;
                    analyze_book_full(None, &path, None, segmenter, &settings, &known)
                        .map(|(_, entry)| entry)
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.du_downloading.remove(&edition);
                // A download must not replace the current reader or close the catalogue.
                match res.and_then(|entry| {
                    let id = entry.id.clone();
                    app.store.history.record(entry, false)?;
                    Ok(id)
                }) {
                    Ok(id) => {
                        record_manual_book_addition(&id);
                        if let Some(old) = previous
                            && old != id
                        {
                            app.replace_edition(&old, &id, cx);
                        }
                        app.du_imported_books.insert(edition, id);
                        app.store.rebuild_books_from_history();
                        app.trigger_library_recompute(cx);
                        app.maybe_prompt_new_languages(&[Lang::Zh], cx);
                        app.push_toast(format!("Downloaded “{title}” to the Library"), cx);
                    }
                    Err(e) => app.push_toast(e, cx),
                }
            });
        })
        .detach();
    }

    pub fn fetch_duchinese_covers_batch(&mut self, cx: &mut Context<Self>) {
        let search_q = self.du_search_input.read(cx).value.trim().to_lowercase();
        let mut to_fetch = Vec::new();
        for idx in self
            .filtered_du_indices(&search_q)
            .into_iter()
            .take(self.du_limit)
        {
            let e = &self.du_entries[idx];
            if !self.du_covers.contains_key(&e.course.id)
                && self.du_covers_pending.insert(e.course.id)
            {
                to_fetch.push(e.course.clone());
                if to_fetch.len() >= 24 {
                    break;
                }
            }
        }
        if to_fetch.is_empty() {
            return;
        }
        cx.spawn(async move |this, cx| {
            let decoded = cx
                .background_executor()
                .spawn(async move {
                    let mut out: Vec<(u64, Arc<RenderImage>)> = Vec::new();
                    for course in to_fetch {
                        if let Some(bytes) = fetch_duchinese_cover_bytes(&course)
                            && let Ok(img) = image::load_from_memory(&bytes)
                        {
                            let thumb =
                                img.resize_to_fill(72, 96, image::imageops::FilterType::Triangle);
                            let mut bgra = thumb.to_rgba8();
                            for px in bgra.as_chunks_mut::<4>().0 {
                                px.swap(0, 2);
                            }
                            let frame = image::Frame::new(bgra);
                            out.push((course.id, Arc::new(RenderImage::new(vec![frame]))));
                        }
                    }
                    out
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                for (id, rimg) in decoded {
                    app.du_covers.insert(id, rimg);
                    app.du_covers_pending.remove(&id);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn download_duchinese_audio_for_entry(&mut self, entry: DuEntry, cx: &mut Context<Self>) {
        let cid = entry.course.id;
        if !self.du_audio_downloading.insert(cid) {
            return;
        }
        let trad = self.du_traditional;
        let title = entry.title.clone();
        self.push_toast(format!("Downloading audio for “{title}”…"), cx);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let course = entry.course;
            let res = cx
                .background_executor()
                .spawn(async move { download_duchinese_missing_audio(&course, trad) })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.du_audio_downloading.remove(&cid);
                match res {
                    Ok(0) => app.push_toast(format!("Audio for “{title}” is already cached"), cx),
                    Ok(n) => {
                        app.push_toast(format!("Downloaded {n} audio chapter(s) for “{title}”"), cx)
                    }
                    Err(e) => app.push_toast(e, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn estimate_duru_book_coverage(&mut self, ed: DuruEdition, cx: &mut Context<Self>) {
        let ed_id = ed.id;
        if !self.duru_estimating.insert(ed_id) {
            return;
        }
        let known_snap = self.store.known.clone();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    let (anki, _) = crate::stats_engine::load_combined_knowledge(
                        &known_snap,
                        hanstat_reading_core::lang::Lang::Ko,
                    );
                    estimate_duru_coverage(&ed, &anki)
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.duru_estimating.remove(&ed_id);
                match res {
                    Ok(est) => {
                        app.duru_estimates.insert(ed_id, est);
                    }
                    Err(e) => app.push_toast(format!("Coverage estimate failed: {e}"), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn disconnect_dropbox_ui(&mut self, cx: &mut Context<Self>) {
        match disconnect_dropbox() {
            Ok(()) => {
                self.dropbox_config = load_dropbox_config();
                self.dropbox_ask_space = None;
                self.sync_conflicts.retain(|c| !c.dropbox);
                self.dropbox_cloud_books.clear();
                self.dropbox_status = Some("Disconnected from Dropbox".to_owned());
                self.push_toast("Dropbox disconnected", cx);
                cx.notify();
            }
            Err(e) => self.push_toast(format!("Disconnect failed: {e}"), cx),
        }
    }

    pub fn refresh_dropbox_cloud_books(&mut self, cx: &mut Context<Self>) {
        if self.dropbox_cloud_loading {
            return;
        }
        self.dropbox_cloud_loading = true;
        cx.notify();
        let local_titles: std::collections::HashMap<String, String> = self
            .store
            .books
            .iter()
            .map(|b| (b.id.clone(), b.title.clone()))
            .collect();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { list_dropbox_cloud_books_blocking(&local_titles) })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.dropbox_cloud_loading = false;
                match res {
                    Ok((account_label, books)) => {
                        if let Some(lbl) = account_label {
                            app.dropbox_config.account_label = lbl;
                        }
                        let n = books.len();
                        app.dropbox_cloud_books = books;
                        app.dropbox_status = Some(format!(
                            "{} in Dropbox",
                            crate::sync_status::count(n, "book", "books")
                        ));
                    }
                    Err(e) => {
                        app.dropbox_status = Some(e.clone());
                        app.push_toast(e, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn download_dropbox_cloud_book(&mut self, entry: CloudBookEntry, cx: &mut Context<Self>) {
        if self.dropbox_cloud_busy_id.is_some() {
            return;
        }
        let bid = entry.book_id.clone();
        let title = entry.title.clone();
        self.dropbox_cloud_busy_id = Some(bid.clone());
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { download_dropbox_book_blocking(&entry) })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.dropbox_cloud_busy_id = None;
                match res {
                    Ok(path) => {
                        if let Some(item) = app
                            .dropbox_cloud_books
                            .iter_mut()
                            .find(|c| c.book_id == bid)
                        {
                            item.local_present = true;
                        }
                        app.push_toast(format!("Downloaded “{title}” from Dropbox"), cx);
                        app.enqueue_synced_import_paths(vec![path], cx);
                    }
                    Err(e) => {
                        app.dropbox_status = Some(e.clone());
                        app.push_toast(e, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn upload_local_book_to_dropbox(&mut self, book_id: String, cx: &mut Context<Self>) {
        if self.dropbox_cloud_busy_id.is_some() {
            return;
        }
        let Some(row) = self.store.books.iter().find(|b| b.id == book_id).cloned() else {
            return;
        };
        let title = row.title.clone();
        let path = row.path.clone();
        let fmt = row.format.clone();
        let size_bytes = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        self.dropbox_cloud_busy_id = Some(book_id.clone());
        cx.notify();
        cx.spawn(async move |this, cx| {
            let (bid_c, title_c) = (book_id.clone(), title.clone());
            let res = cx
                .background_executor()
                .spawn(async move { upload_dropbox_book_blocking(&bid_c, &title_c, &path) })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.dropbox_cloud_busy_id = None;
                match res {
                    Ok(file) => {
                        if !app.dropbox_cloud_books.iter().any(|c| c.book_id == book_id) {
                            app.dropbox_cloud_books.push(CloudBookEntry {
                                book_id,
                                file,
                                title: title.clone(),
                                format: fmt,
                                size_bytes,
                                local_present: true,
                            });
                        }
                        app.push_toast(format!("Uploaded “{title}” to Dropbox"), cx);
                    }
                    Err(e) => {
                        app.dropbox_status = Some(e.clone());
                        app.push_toast(e, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn refresh_lan_qr(&mut self, cx: &mut Context<Self>) {
        if let Some(srv) = &mut self.lan_server {
            match srv.start_pairing(None) {
                Ok(()) => {
                    self.lan_error = None;
                    self.push_toast("New code", cx);
                    cx.notify();
                }
                Err(e) => {
                    self.lan_error = Some(e.clone());
                    self.push_toast(format!("No new code: {e}"), cx);
                }
            }
        }
    }

    pub fn select_lan_ip(&mut self, ip: std::net::Ipv4Addr, cx: &mut Context<Self>) {
        if let Some(srv) = &mut self.lan_server {
            match srv.start_pairing(Some(ip)) {
                Ok(()) => {
                    self.lan_error = None;
                    self.push_toast(format!("The code now uses {ip}"), cx);
                    cx.notify();
                }
                Err(e) => {
                    self.lan_error = Some(e.clone());
                    self.push_toast(format!("Couldn’t use this network: {e}"), cx);
                }
            }
        }
    }

    pub fn forget_lan_peer(&mut self, peer_id: String, cx: &mut Context<Self>) {
        if let Some(srv) = &mut self.lan_server {
            match srv.forget_peer(&peer_id) {
                Ok(()) => {
                    self.push_toast("Unpaired", cx);
                    cx.notify();
                }
                Err(e) => self.push_toast(format!("Couldn’t unpair: {e}"), cx),
            }
        }
    }

    pub fn update_lan_peer_prefs(
        &mut self,
        peer_id: String,
        prefs: hanstat_reading_core::lan::PeerSyncPrefs,
        cx: &mut Context<Self>,
    ) {
        if let Some(srv) = &self.lan_server {
            if let Err(e) = srv.set_peer_prefs(&peer_id, prefs) {
                self.push_toast(format!("Could not save sync preference: {e}"), cx);
            } else {
                cx.notify();
            }
        }
    }

    pub fn import_duru_book(&mut self, ed: DuruEdition, cx: &mut Context<Self>) {
        self.push_toast(format!("Downloading “{}”…", ed.title), cx);
        cx.spawn(async move |this, cx| {
            let title = ed.title.to_owned();
            let res = cx
                .background_executor()
                .spawn(async move { download_duru_edition(&ed) })
                .await;
            let _ = this.update(cx, |app, cx| match res {
                Ok(path) => {
                    app.active_modal = None;
                    match app.open_path_in_reader(&path, Some(&title), true, cx) {
                        Ok(()) => {
                            app.push_toast(format!("Downloaded “{title}”"), cx);
                            app.maybe_prompt_new_languages(&[Lang::Ko], cx);
                        }
                        Err(e) => app.push_toast(e, cx),
                    }
                }
                Err(e) => app.push_toast(e, cx),
            });
        })
        .detach();
    }

    pub fn check_jjwxc_session_status(&mut self, cx: &mut Context<Self>) {
        if self.jj_checking_session || self.jj_signing_in || self.jj_downloading {
            return;
        }
        self.jj_checking_session = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { check_jjwxc_session() })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.jj_checking_session = false;
                app.jj_session_checked = true;
                if let Ok(signed) = res {
                    app.jj_signed_in = signed;
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn lookup_jjwxc_novel_id(&mut self, novel_id: String, cx: &mut Context<Self>) {
        self.jj_input.update(cx, |inp, cx| {
            inp.set_value(novel_id);
            cx.notify();
        });
        self.lookup_jjwxc_input(cx);
    }

    pub fn lookup_jjwxc_input(&mut self, cx: &mut Context<Self>) {
        let raw = self.jj_input.read(cx).value.clone();
        let Some(id) = parse_jjwxc_novel_id(&raw) else {
            self.push_toast(
                "Enter a JJWXC novel ID or URL (e.g. onebook.php?novelid=…)",
                cx,
            );
            return;
        };
        if !self.jj_session_checked {
            self.check_jjwxc_session_status(cx);
        }
        self.jj_loading = true;
        self.jj_status_message = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { fetch_jjwxc_novel(&id) })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.jj_loading = false;
                match res {
                    Ok(novel) => {
                        app.jj_selected_chapters.clear();
                        if let Some(saved_notes) = novel.saved_notes {
                            app.jj_include_notes = saved_notes;
                        }
                        app.push_toast(format!("Found “{}”", novel.title), cx);
                        app.jj_novel = Some(novel);
                    }
                    Err(e) => app.push_toast(e, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn download_jjwxc_selected(&mut self, cx: &mut Context<Self>) {
        if self.jj_downloading || self.jj_signing_in {
            return;
        }
        let Some(preview) = self.jj_novel.clone() else {
            return;
        };
        let selected: Vec<u32> = self.jj_selected_chapters.iter().copied().collect();
        let notes = self.jj_include_notes;
        let previous = hanstat::jjwxc_core::store::Store::new()
            .state(&preview.id)
            .filter(|st| {
                self.store.books.iter().any(|b| {
                    b.id == st.book_id
                        || hanstat::duchinese_core::store::same_file(&b.path, &st.path)
                })
            });
        let notes_changed = previous.as_ref().is_some_and(|p| p.notes != notes);
        if selected.is_empty() && !notes_changed {
            self.push_toast("Select at least one chapter to download", cx);
            return;
        }
        let needs_vip = selected.iter().any(|num| {
            preview
                .novel
                .chapters
                .iter()
                .any(|c| c.number == *num && c.vip)
        });
        if needs_vip && !self.jj_signed_in {
            self.push_toast("Sign in to JJWXC first to download VIP chapters", cx);
            return;
        }

        let stop = self.jj_download_stop.clone();
        stop.store(false, std::sync::atomic::Ordering::Relaxed);
        self.jj_downloading = true;
        self.jj_status_message = None;
        self.jj_download_progress = Some((0, selected.len(), "Preparing download…".to_owned()));
        cx.notify();

        enum JjDlMsg {
            Progress(usize, usize, String),
            Done(JjwxcDownloadOutcome),
        }

        let (tx, rx) = std::sync::mpsc::channel::<JjDlMsg>();
        let novel_for_bg = preview.novel.clone();
        let novel_id = preview.id.clone();
        let title = preview.title.clone();
        std::thread::Builder::new()
            .name("jjwxc-dl".into())
            .spawn(move || {
                let outcome = download_jjwxc_chapters(
                    &novel_for_bg,
                    &selected,
                    previous.as_ref(),
                    notes,
                    &stop,
                    |done, total, label| {
                        let _ = tx.send(JjDlMsg::Progress(done, total, label));
                    },
                );
                let _ = tx.send(JjDlMsg::Done(outcome));
            })
            .expect("spawn jjwxc download thread");

        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(80))
                    .await;
                let mut progress: Option<(usize, usize, String)> = None;
                let mut done: Option<JjwxcDownloadOutcome> = None;
                let mut disconnected = false;
                loop {
                    match rx.try_recv() {
                        Ok(JjDlMsg::Progress(d, t, l)) => progress = Some((d, t, l)),
                        Ok(JjDlMsg::Done(o)) => {
                            done = Some(o);
                            break;
                        }
                        Err(std::sync::mpsc::TryRecvError::Empty) => break,
                        Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                            disconnected = true;
                            break;
                        }
                    }
                }
                if let Some(p) = progress {
                    let _ = this.update(cx, |app, cx| {
                        app.jj_download_progress = Some(p);
                        cx.notify();
                    });
                }
                if let Some(outcome) = done {
                    let _ = this.update(cx, |app, cx| {
                        app.jj_downloading = false;
                        app.jj_download_progress = None;
                        if outcome.signed_out {
                            app.jj_signed_in = false;
                        }
                        if let Some(st) = hanstat::jjwxc_core::store::Store::new().state(&novel_id)
                        {
                            for ch in &st.chapters {
                                app.jj_selected_chapters.remove(ch);
                            }
                            if let Some(cur) = app.jj_novel.as_mut()
                                && cur.id == novel_id
                            {
                                cur.saved_chapters = st.chapters;
                                cur.saved_notes = Some(st.notes);
                            }
                        }
                        app.jj_status_message = Some((outcome.message.clone(), outcome.problem));
                        app.push_toast(outcome.message.clone(), cx);
                        if let Some(path) = outcome.path {
                            if let (Some(new_id), Some((old_id, spine_map))) =
                                (outcome.book_id.as_deref(), outcome.before.as_ref())
                            {
                                app.store.rekey_book(old_id, new_id, spine_map);
                                app.lt_rekey(old_id, new_id);
                            }
                            let nav = !outcome.problem;
                            match app.open_path_in_reader(&path, Some(&title), nav, cx) {
                                Ok(()) => {
                                    if nav {
                                        app.active_modal = None;
                                    }
                                    app.maybe_prompt_new_languages(&[Lang::Zh], cx);
                                }
                                Err(e) => app.push_toast(e, cx),
                            }
                        }
                        cx.notify();
                    });
                    break;
                }
                if disconnected {
                    let _ = this.update(cx, |app, cx| {
                        app.jj_downloading = false;
                        app.jj_download_progress = None;
                        cx.notify();
                    });
                    break;
                }
            }
        })
        .detach();
    }

    pub fn cancel_jjwxc_download(&mut self, cx: &mut Context<Self>) {
        self.jj_download_stop
            .store(true, std::sync::atomic::Ordering::Relaxed);
        cx.notify();
    }

    pub fn launch_jjwxc_vip_signin(&mut self, cx: &mut Context<Self>) {
        if self.jj_signing_in || self.jj_downloading {
            return;
        }
        if let Some(tx) = self.jj_auth_tx.take() {
            let _ = tx.send(JjwxcAuthCmd::Close);
        }
        self.jj_code_prompt = None;
        self.jj_show_signin = false;
        self.jj_signing_in = true;
        self.jj_status_message = None;
        self.push_toast("Opening JJWXC sign-in window…", cx);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { open_jjwxc_signin_webview() })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.jj_signing_in = false;
                app.jj_session_checked = true;
                match res {
                    Ok(true) => {
                        app.jj_signed_in = true;
                        app.push_toast("Signed in to JJWXC — VIP chapters unlocked", cx);
                    }
                    Ok(false) => {
                        app.jj_signed_in = false;
                        app.push_toast("JJWXC sign-in was not completed", cx);
                    }
                    Err(e) => app.push_toast(format!("JJWXC sign-in: {e}"), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn submit_jjwxc_native_signin(&mut self, cx: &mut Context<Self>) {
        if self.jj_signing_in || self.jj_downloading {
            return;
        }
        let email = self.jj_email_input.read(cx).value.trim().to_owned();
        let password = self.jj_password_input.read(cx).value.clone();
        if email.is_empty() || password.is_empty() {
            self.push_toast("Enter your JJWXC username/email and password", cx);
            return;
        }
        if let Some(tx) = self.jj_auth_tx.take() {
            let _ = tx.send(JjwxcAuthCmd::Close);
        }
        self.jj_signing_in = true;
        self.jj_code_prompt = None;
        self.jj_status_message = Some(("Signing in to JJWXC…".to_owned(), false));
        cx.notify();
        cx.spawn(async move |this, cx| {
            let (outcome, tx_opt) = cx
                .background_executor()
                .spawn(async move { start_jjwxc_native_signin(email, password) })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.jj_signing_in = false;
                app.jj_session_checked = true;
                match outcome {
                    JjwxcNativeAuthOutcome::Success => {
                        app.jj_signed_in = true;
                        app.jj_show_signin = false;
                        app.jj_code_prompt = None;
                        app.jj_status_message = None;
                        app.jj_password_input.update(cx, |inp, cx| {
                            inp.set_value("");
                            cx.notify();
                        });
                        app.push_toast("Signed in to JJWXC — VIP chapters unlocked", cx);
                    }
                    JjwxcNativeAuthOutcome::CodeRequired {
                        target,
                        via_phone,
                        error,
                    } => {
                        app.jj_countdown = 0;
                        if let Some(tx) = tx_opt.clone() {
                            cx.spawn(async move |this, cx| {
                                let (reply, updates) =
                                    std::sync::mpsc::channel::<(u64, Option<String>)>();
                                loop {
                                    cx.background_executor()
                                        .timer(Duration::from_millis(750))
                                        .await;
                                    let Ok(active) = this.update(cx, |app, cx| {
                                        app.jj_code_prompt.as_ref()?;
                                        for (seconds, alert) in updates.try_iter() {
                                            if app.jj_countdown != seconds {
                                                app.jj_countdown = seconds;
                                                cx.notify();
                                            }
                                            if let Some(msg) = alert {
                                                let failed = !msg.contains("成功");
                                                app.jj_status_message = Some((msg, failed));
                                                cx.notify();
                                            }
                                        }
                                        Some(!app.jj_signing_in)
                                    }) else {
                                        break;
                                    };
                                    match active {
                                        None => break,
                                        Some(false) => continue,
                                        Some(true) => {}
                                    }
                                    if tx.send(JjwxcAuthCmd::CodeStatus(reply.clone())).is_err() {
                                        break;
                                    }
                                }
                            })
                            .detach();
                        }
                        app.jj_auth_tx = tx_opt;
                        app.jj_code_prompt = Some((target, via_phone, error));
                        app.jj_status_message = None;
                    }
                    JjwxcNativeAuthOutcome::Failed(msg) => {
                        app.jj_status_message = Some((msg.clone(), true));
                        app.push_toast(msg, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn send_jjwxc_device_code(&mut self, cx: &mut Context<Self>) {
        if self.jj_countdown > 0 || self.jj_signing_in {
            return;
        }
        let Some(tx) = self.jj_auth_tx.clone() else {
            return;
        };
        self.jj_signing_in = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    let (rtx, rrx) = std::sync::mpsc::channel();
                    tx.send(JjwxcAuthCmd::SendCode(rtx))
                        .map_err(|_| "JJWXC verification session closed".to_owned())?;
                    rrx.recv()
                        .map_err(|_| "JJWXC verification session closed".to_owned())?
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.jj_signing_in = false;
                match res {
                    Ok(msg) => {
                        app.jj_status_message = Some((msg.clone(), false));
                        app.push_toast(msg, cx);
                    }
                    Err(e) => {
                        app.jj_status_message = Some((e.clone(), true));
                        app.push_toast(e, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn verify_jjwxc_device_code(&mut self, cx: &mut Context<Self>) {
        let Some(tx) = self.jj_auth_tx.clone() else {
            return;
        };
        let code = self.jj_code_input.read(cx).value.trim().to_owned();
        if code.is_empty() {
            self.push_toast("Enter the verification code from JJWXC", cx);
            return;
        }
        self.jj_signing_in = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let outcome = cx
                .background_executor()
                .spawn(async move {
                    let (rtx, rrx) = std::sync::mpsc::channel();
                    if tx
                        .send(JjwxcAuthCmd::VerifyCode { code, reply: rtx })
                        .is_err()
                    {
                        return JjwxcNativeAuthOutcome::Failed(
                            "JJWXC verification session closed".to_owned(),
                        );
                    }
                    rrx.recv().unwrap_or_else(|_| {
                        JjwxcNativeAuthOutcome::Failed(
                            "JJWXC verification session closed".to_owned(),
                        )
                    })
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.jj_signing_in = false;
                match outcome {
                    JjwxcNativeAuthOutcome::Success => {
                        app.jj_signed_in = true;
                        app.jj_show_signin = false;
                        app.jj_code_prompt = None;
                        app.jj_auth_tx = None;
                        app.jj_status_message = None;
                        app.jj_code_input.update(cx, |inp, cx| {
                            inp.set_value("");
                            cx.notify();
                        });
                        app.jj_password_input.update(cx, |inp, cx| {
                            inp.set_value("");
                            cx.notify();
                        });
                        app.push_toast("Verified & signed in to JJWXC!", cx);
                    }
                    JjwxcNativeAuthOutcome::CodeRequired {
                        target,
                        via_phone,
                        error,
                    } => {
                        app.jj_code_prompt = Some((
                            target,
                            via_phone,
                            error.or_else(|| {
                                Some(
                                    "JJWXC didn’t accept that code. Check it or send a new one."
                                        .to_owned(),
                                )
                            }),
                        ));
                    }
                    JjwxcNativeAuthOutcome::Failed(msg) => {
                        app.jj_status_message = Some((msg.clone(), true));
                        app.push_toast(msg, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn cancel_jjwxc_native_signin(&mut self, cx: &mut Context<Self>) {
        if let Some(tx) = self.jj_auth_tx.take() {
            let _ = tx.send(JjwxcAuthCmd::Close);
        }
        self.jj_show_signin = false;
        self.jj_code_prompt = None;
        cx.notify();
    }

    pub fn sign_out_jjwxc_account(&mut self, cx: &mut Context<Self>) {
        if self.jj_signing_in || self.jj_downloading {
            return;
        }
        self.jj_signing_in = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let _ = cx
                .background_executor()
                .spawn(async move { sign_out_jjwxc() })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.jj_signing_in = false;
                app.jj_signed_in = false;
                app.jj_session_checked = true;
                if let Some(novel) = &app.jj_novel {
                    let vip_nums: HashSet<u32> = novel
                        .novel
                        .chapters
                        .iter()
                        .filter(|c| c.vip)
                        .map(|c| c.number)
                        .collect();
                    app.jj_selected_chapters.retain(|n| !vip_nums.contains(n));
                }
                app.push_toast("Signed out of JJWXC", cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub fn import_duru_batch(&mut self, cx: &mut Context<Self>) {
        let ids: HashSet<u16> = self.duru_selected.clone();
        if ids.is_empty() {
            return;
        }
        let editions: Vec<DuruEdition> = crate::catalogues_backend::duru_catalogue()
            .into_iter()
            .filter(|e| ids.contains(&e.id))
            .collect();
        let count = editions.len();
        self.duru_selected.clear();
        self.push_toast(format!("Downloading {count} 두루책방 books…"), cx);
        cx.spawn(async move |this, cx| {
            let results = cx
                .background_executor()
                .spawn(async move {
                    let mut paths = Vec::new();
                    for ed in editions {
                        if let Ok(p) = download_duru_edition(&ed) {
                            paths.push((ed.title.to_owned(), p));
                        }
                    }
                    paths
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                let mut paths: Vec<std::path::PathBuf> =
                    results.into_iter().map(|(_, p)| p).collect();
                let n = paths.len();
                if n == 0 {
                    app.push_toast("Could not download selected 두루책방 books", cx);
                } else {
                    let first = paths.remove(0);
                    let _ = app.open_path_in_reader(&first, None, false, cx);
                    if !paths.is_empty() {
                        app.enqueue_import_paths(paths, cx);
                    } else {
                        app.maybe_prompt_new_languages(&[Lang::Ko], cx);
                    }
                    app.push_toast(format!("Downloaded {n} 두루책방 book(s) — analysing…"), cx);
                }
            });
        })
        .detach();
    }

    pub(crate) fn apply_synced_reader_settings(
        &mut self,
        ps: &hanstat_reading_core::lan::PortableSettings,
        choice: hanstat_reading_core::lan::SettingsChoice,
        cx: &mut Context<Self>,
    ) {
        let mut prefs_dirty = false;
        if choice.direction
            && let Some(dir) = ps.direction
        {
            self.reader_layout_main = if dir.vertical {
                ReaderLayoutMode::Vertical
            } else if dir.continuous_scroll {
                ReaderLayoutMode::ContinuousScroll
            } else if dir.spread {
                ReaderLayoutMode::TwoPageSpread
            } else {
                ReaderLayoutMode::SinglePage
            };
            self.apply_layout_for_open_book();
            prefs_dirty = true;
        }
        if choice.typography
            && let Some(typo) = ps.typography
        {
            self.reader_prefs.sans_default = typo.sans_default;
            self.reader_font_size = f32::from(typo.font_size).clamp(12.0, 48.0);
            self.reader_line_height =
                (f32::from(typo.line_spacing_hundredths) / 100.0).clamp(1.2, 2.4);
            self.reader_prefs.paragraph_spacing = typo
                .paragraph_spacing_hundredths
                .map(|p| (f32::from(p) / 100.0).clamp(0.0, 2.5));
            self.reader_prefs.margins =
                (f32::from(typo.margins_hundredths) / 100.0).clamp(0.5, 1.8);
            prefs_dirty = true;
        }
        if (choice.direction || choice.typography)
            && let Some(dl) = ps.layout_by_form.get("desktop")
        {
            if choice.direction && self.reader_layout_main != ReaderLayoutMode::Vertical {
                self.reader_layout_main = if dl.continuous_scroll {
                    ReaderLayoutMode::ContinuousScroll
                } else if dl.spread {
                    ReaderLayoutMode::TwoPageSpread
                } else {
                    ReaderLayoutMode::SinglePage
                };
                self.apply_layout_for_open_book();
            }
            if choice.typography {
                self.reader_font_size = f32::from(dl.font_size).clamp(12.0, 48.0);
                self.reader_line_height =
                    (f32::from(dl.line_spacing_hundredths) / 100.0).clamp(1.2, 2.4);
                self.reader_prefs.paragraph_spacing = dl
                    .paragraph_spacing_hundredths
                    .map(|p| (f32::from(p) / 100.0).clamp(0.0, 2.5));
                self.reader_prefs.margins =
                    (f32::from(dl.margins_hundredths) / 100.0).clamp(0.5, 1.8);
            }
            prefs_dirty = true;
        }
        if choice.theme
            && let Some(th) = &ps.theme
            && !th.id.is_empty()
        {
            if let Some(builtin) = hanstat_reading_core::theme::reader_theme_by_id_opt(&th.id) {
                self.reader_theme_id = builtin.id.to_owned();
            } else {
                // Ensure a synced custom theme from another device exists locally with its (paper, ink) colors.
                let mut customs = crate::theme::load_custom_themes();
                if !customs.iter().any(|c| c.id == th.id) {
                    let base = if th.dark {
                        crate::theme::reader_theme_by_id("catppuccin-mocha")
                    } else {
                        crate::theme::reader_theme_by_id("catppuccin-latte")
                    };
                    let mut spec =
                        crate::theme::CustomThemeSpec::from_reader_theme(base, &th.id, &th.id);
                    if hanstat_reading_core::lan::is_hex_color(&th.paper) {
                        spec.page = th.paper.clone();
                    }
                    if hanstat_reading_core::lan::is_hex_color(&th.ink) {
                        spec.ink = th.ink.clone();
                        spec.text = th.ink.clone();
                    }
                    customs.push(spec);
                    let _ = crate::theme::save_custom_themes(&customs);
                    self.custom_themes = customs;
                }
                self.reader_theme_id = th.id.clone();
            }
            prefs_dirty = true;
        }
        if choice.reader_prefs
            && let Some(rp) = &ps.reader_prefs
        {
            crate::sync_backend::apply_reader_learning_to_prefs(&mut self.reader_prefs, rp);
            if !rp.ja_furigana.trim().is_empty() {
                self.reader_furigana =
                    hanstat::japanese::FuriganaMode::from_pref(Some(&rp.ja_furigana));
            }
            if !rp.word_highlights.trim().is_empty() {
                self.reader_word_highlights =
                    resolve_saved_word_highlights(&self.reader_prefs.extra);
            }
            if !rp.layout_ja.trim().is_empty()
                && let Some(mode) = layout_from_name(&rp.layout_ja)
            {
                self.reader_layout_ja = mode;
            }
            self.bottom_bar = self.reader_prefs.bottom_bar;
            prefs_dirty = true;
        }
        if prefs_dirty {
            self.reader_pages_cache_key = None;
            self.save_reader_prefs_inner(false);
            self.sync_numeric_inputs(cx);
        }
    }

    fn change_dropbox_config(
        &mut self,
        change: impl FnOnce(&mut DropboxDesktopConfig),
        cx: &mut Context<Self>,
    ) {
        match update_dropbox_config(change) {
            Ok(cfg) => self.dropbox_config = cfg,
            Err(e) => self.push_toast(format!("Could not save the Dropbox settings: {e}"), cx),
        }
        cx.notify();
    }

    pub fn set_dropbox_auto_sync(&mut self, enabled: bool, cx: &mut Context<Self>) {
        self.change_dropbox_config(|cfg| cfg.auto_sync = enabled, cx);
    }

    pub fn update_dropbox_prefs(
        &mut self,
        prefs: hanstat_reading_core::lan::PeerSyncPrefs,
        cx: &mut Context<Self>,
    ) {
        self.change_dropbox_config(|cfg| cfg.prefs = prefs, cx);
    }

    /// The answer to [`Self::dropbox_ask_space`].
    pub fn answer_dropbox_space(&mut self, upload: bool, cx: &mut Context<Self>) {
        let Some(ask) = self.dropbox_ask_space.take() else {
            return;
        };
        self.change_dropbox_config(
            |cfg| {
                if upload {
                    // Some room for what is added before the next sync.
                    cfg.dict_bytes_allowed = ask.need + ask.need / 10;
                } else {
                    cfg.prefs.dict_bundles = false;
                }
            },
            cx,
        );
        self.sync_dropbox_internal(true, cx);
    }

    pub fn maybe_auto_sync_dropbox(&mut self, cx: &mut Context<Self>) {
        if self.data_dir_moving.is_some()
            || self.dropbox_syncing
            || !self.dropbox_config.auto_sync
            || !is_dropbox_connected()
        {
            return;
        }
        let elapsed = self.dropbox_last_auto_sync.elapsed();
        let due = if !self.dropbox_startup_done {
            elapsed >= Duration::from_secs(4)
        } else {
            elapsed >= Duration::from_secs(180)
        };
        if due {
            self.dropbox_startup_done = true;
            self.dropbox_last_auto_sync = Instant::now();
            self.sync_dropbox_internal(false, cx);
        }
    }

    pub fn sync_dropbox_now(&mut self, cx: &mut Context<Self>) {
        self.dropbox_startup_done = true;
        self.dropbox_last_auto_sync = Instant::now();
        self.sync_dropbox_internal(true, cx);
    }

    fn sync_dropbox_internal(&mut self, manual: bool, cx: &mut Context<Self>) {
        if self.dropbox_syncing {
            return;
        }
        self.dropbox_syncing = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            // What to sync is taken once no other sync can change it, and the
            // next one starts after this one's result is in the window.
            let turn = cx
                .background_executor()
                .spawn(async { wait_dropbox_turn() })
                .await;
            let (turn, res) = match turn {
                Ok(turn) => {
                    let Ok(input) = this.update(cx, |app, _| app.dropbox_input(manual)) else {
                        return;
                    };
                    cx.background_executor()
                        .spawn(async move {
                            let res = sync_dropbox_now_blocking(input, &turn);
                            (Some(turn), res)
                        })
                        .await
                }
                Err(e) => (None, Err(e.into())),
            };
            let _ = this.update(cx, |app, cx| {
                app.dropbox_syncing = false;
                match res {
                    Ok(outcome) => app.apply_dropbox_outcome(outcome, manual, cx),
                    Err(e) => app.note_dropbox_failure(e, manual, cx),
                }
                cx.notify();
            });
            drop(turn);
        })
        .detach();
    }

    fn note_dropbox_failure(
        &mut self,
        e: crate::sync_backend::SyncFailure,
        manual: bool,
        cx: &mut Context<Self>,
    ) {
        use hanstat::dict::dropbox_client::End;
        if e.end != Some(End::Cancelled) && is_dropbox_connected() {
            // A computer that is just offline needs no attention.
            let quiet = !manual && e.end == Some(End::Offline);
            crate::sync_status::failed(
                crate::sync_status::DROPBOX,
                e.text.clone(),
                e.end == Some(End::SignIn),
                quiet,
            );
        }
        self.dropbox_status = None;
        if manual {
            self.push_toast(e.text, cx);
        }
    }

    fn dropbox_input(&mut self, manual: bool) -> DropboxSyncInput {
        let books: Vec<(String, String, std::path::PathBuf)> = self
            .store
            .books
            .iter()
            .map(|b| (b.id.clone(), b.title.clone(), b.path.clone()))
            .chain(crate::sync_backend::arriving_books(|id| {
                self.store.history.find(id).is_some()
            }))
            .collect();
        let expected_places: std::collections::BTreeMap<
            String,
            Option<hanstat::reading_stats::LeftAt>,
        > = books
            .iter()
            .map(|(id, _, _)| (id.clone(), hanstat::reading_stats::left_at(id)))
            .collect();
        let mut pending_delete_ids: HashSet<String> = HashSet::new();
        if let Some(ref undo) = self.pending_book_undo {
            for (_, entry) in &undo.taken {
                pending_delete_ids.insert(entry.id.clone());
            }
        }
        if let Some(ref targets) = self.pending_delete_books {
            for (id, _) in targets {
                pending_delete_ids.insert(id.clone());
            }
        }
        let active_reader_book_id = (self.route == Route::Reader)
            .then(|| self.store.open_book.as_ref().map(|b| b.id.clone()))
            .flatten();
        DropboxSyncInput {
            books,
            reader: LanReaderState {
                layout: self.reader_layout_main,
                theme_id: self.reader_theme_id.clone(),
                font_size: self.reader_font_size,
                line_height: self.reader_line_height,
                prefs: self.reader_prefs.clone(),
            },
            known: self.store.known.clone(),
            columns: self.store.columns.clone(),
            settings: self.store.settings.clone(),
            prefs: self.dropbox_config.prefs,
            manual,
            active_reader_book_id,
            expected_places,
            pending_delete_ids,
        }
    }

    fn apply_dropbox_outcome(
        &mut self,
        mut outcome: DropboxSyncOutcome,
        manual: bool,
        cx: &mut Context<Self>,
    ) {
        outcome.keep_newer_settings(&crate::sync_backend::SettingsSyncTimestamps::load());
        self.dropbox_config = load_dropbox_config();
        self.dropbox_status = None;
        self.dropbox_ask_space = outcome.ask_space;
        crate::sync_status::good(
            crate::sync_status::DROPBOX,
            outcome.summary.clone(),
            outcome.warnings.clone(),
            outcome.ask_space.is_some(),
        );
        if manual {
            let toast = match outcome.warnings.as_slice() {
                [] => outcome.summary.clone(),
                [one] => one.clone(),
                [one, more @ ..] => format!("{one} And {} more, see Sync.", more.len()),
            };
            self.push_toast(toast, cx);
        }
        for (old_id, new_id) in outcome.rekeyed_books {
            self.store.rekey_book(&old_id, &new_id, &[]);
        }
        // The whole list. One that a phone also reported over LAN is kept once.
        self.sync_conflicts.retain(|c| !c.dropbox);
        for conf in outcome.conflicts {
            let same = |c: &SyncConflict| {
                c.book_id == conf.book_id && c.remote_place.revision == conf.remote_place.revision
            };
            if !self.sync_conflicts.iter().any(same) {
                self.sync_conflicts.push(conf);
            }
        }

        let mut settings_dirty = false;
        for (id, opts) in outcome.applied_book_options {
            let inp = hanstat::extract::InputOptions {
                encoding: opts.encoding,
                language: opts.language,
            };
            if self
                .store
                .settings
                .book_inputs
                .get(&id)
                .copied()
                .unwrap_or_default()
                != inp
            {
                self.store.settings.set_inputs_for(&id, inp);
                settings_dirty = true;
            }
            if opts.updated_at > 0 {
                self.store
                    .settings
                    .book_inputs_updated
                    .insert(id, opts.updated_at);
                settings_dirty = true;
            }
        }
        if let Some(skip) = outcome.applied_skip_hapax
            && self.store.settings.skip_hapax != skip
        {
            self.store.settings.skip_hapax = skip;
            settings_dirty = true;
        }
        if let Some(langs) = outcome.applied_studied_languages
            && self.store.settings.studied_languages != langs
        {
            self.store.settings.studied_languages = langs.clone();
            self.store.settings.mark_languages_prompted(langs);
            settings_dirty = true;
        }
        if let Some(rs_sync) = outcome.applied_reading_speeds {
            if crate::sync_backend::apply_desktop_word_forms(&mut self.store.known, &rs_sync) {
                crate::reader_state::invalidate_word_mark_cache();
            }
            if crate::sync_backend::apply_desktop_reading_speeds(&mut self.store.settings, &rs_sync)
            {
                settings_dirty = true;
            }
        }
        if let Some(ms) = outcome.applied_mascot_sound
            && crate::sync_backend::apply_desktop_mascot_sound(&mut self.store.settings, &ms)
        {
            settings_dirty = true;
        }
        if let Some(sc) = outcome.applied_shortcuts
            && crate::sync_backend::apply_desktop_shortcuts(&mut self.store.settings, &sc)
        {
            settings_dirty = true;
        }
        if let Some(aa) = outcome.applied_app_appearance
            && crate::sync_backend::apply_desktop_app_appearance(&mut self.store.settings, &aa)
        {
            settings_dirty = true;
        }
        if outcome.need_tts_reload {
            self.tts.config =
                crate::tts_engine::TtsConfig::load_for_slot(self.tts.config.active_slot);
        }
        #[cfg(feature = "lastingtales")]
        if let Some((mode_opt, fetch_opt)) = outcome.applied_lt_settings {
            if let Some(mode_str) = mode_opt {
                let mode = match mode_str.as_str() {
                    "on_book_close" => hanstat::settings::LastingTalesPostMode::OnBookClose,
                    "on_chapter_finish" => hanstat::settings::LastingTalesPostMode::OnChapterFinish,
                    _ => hanstat::settings::LastingTalesPostMode::Manual,
                };
                if self.store.settings.lastingtales.post_mode != mode {
                    self.store.settings.lastingtales.post_mode = mode;
                    settings_dirty = true;
                }
            }
            if let Some(fetch) = fetch_opt
                && self.store.settings.lastingtales.fetch_journeys_on_start != fetch
            {
                self.store.settings.lastingtales.fetch_journeys_on_start = fetch;
                settings_dirty = true;
            }
        }
        if settings_dirty {
            let _ = self.store.settings.save();
        }

        let mut known_dirty = false;
        for vcfg in &outcome.applied_vocab {
            merge_vocabulary_config(&mut self.store.known, vcfg);
            known_dirty = true;
        }
        // Saved by the sync just before; read marks taken away anywhere stay away.
        let sync_tombstones = hanstat::android_lan_core::tombstones::LocalSyncTombstones::load();
        let unmarked = |id: &str| sync_tombstones.synced.unmarked_read.contains_key(id);
        let now_secs = crate::store::now_unix();
        for (id, meta) in outcome.applied_shelf {
            if let Some(mark) = meta.script {
                crate::script_view::SavedState::merge(&id, mark);
            }
            // Merge timestamped manual series override into settings.book_series (Decision D6).
            if meta.series.is_some() || meta.series_cleared {
                let local_ser_ts = self
                    .store
                    .settings
                    .book_series
                    .get(&id)
                    .map_or(0, |s| s.updated_at);
                let missing = !self.store.settings.book_series.contains_key(&id);
                if hanstat_reading_core::lan::should_apply_book_setting(
                    missing,
                    local_ser_ts,
                    meta.series_at,
                ) {
                    self.store.settings.book_series.insert(
                        id.clone(),
                        hanstat::settings::BookSeriesOverride {
                            series: if meta.series_cleared {
                                None
                            } else {
                                meta.series.clone()
                            },
                            series_index_tenths: if meta.series_cleared {
                                None
                            } else {
                                meta.series_index_tenths
                            },
                            updated_at: meta.series_at,
                        },
                    );
                    settings_dirty = true;
                }
            }
            if let Some(mut entry) = self.store.history.find(&id).cloned() {
                if let Some(title) = meta
                    .title
                    .as_deref()
                    .map(str::trim)
                    .filter(|t| !t.is_empty())
                    && entry.title != title
                {
                    let local_title_ts = self
                        .store
                        .settings
                        .book_titles_updated
                        .get(&id)
                        .copied()
                        .unwrap_or(0);
                    if hanstat_reading_core::lan::should_apply_scalar_setting(
                        local_title_ts,
                        meta.title_at,
                    ) {
                        entry.title = title.to_owned();
                        let _ = self.store.history.record(entry.clone(), false);
                        if meta.title_at > 0 {
                            self.store
                                .settings
                                .book_titles_updated
                                .insert(id.clone(), meta.title_at);
                            settings_dirty = true;
                        }
                    }
                }
                if let Some(read) = meta.read {
                    // `read = Some(false)` MUST NEVER unset a local read mark (unmarking
                    // propagates exclusively via `unmarked_read` tombstones).
                    if read && self.store.known.read_book(&id).is_none() && !unmarked(&id) {
                        let mut rb = hanstat::known::ReadBook {
                            id: id.clone(),
                            title: entry.title.clone(),
                            read: now_secs,
                            no_words: true,
                            ..Default::default()
                        };
                        rb.set_lang(entry.stats.language.lang());
                        self.store.known.set_read(rb);
                        known_dirty = true;
                    }
                }
            } else if let Some(true) = meta.read
                && self.store.known.read_book(&id).is_none()
                && !unmarked(&id)
            {
                self.store.known.set_read(hanstat::known::ReadBook {
                    id: id.clone(),
                    korean: false,
                    title: meta.title.clone().unwrap_or_default(),
                    read: now_secs,
                    no_words: true,
                    ..Default::default()
                });
                known_dirty = true;
            }
        }
        if settings_dirty {
            let _ = self.store.settings.save();
        }
        if sync_tombstones.prune_unmarked_read(&mut self.store.known) {
            known_dirty = true;
        }
        if known_dirty {
            let _ = self.store.known.save();
        }

        let mut cols_dirty = false;
        for cols_sync in &outcome.applied_columns {
            if merge_custom_columns_sync(&mut self.store.columns, cols_sync) {
                cols_dirty = true;
            }
        }
        if let Some(cl) = outcome.applied_column_layout
            && crate::sync_backend::apply_desktop_column_layout(&mut self.store.columns, &cl)
        {
            cols_dirty = true;
        }
        if cols_dirty {
            let _ = self.store.columns.save();
        }
        if outcome.need_custom_themes_reload {
            self.custom_themes = crate::theme::load_custom_themes();
        }
        if outcome.need_saved_words_reload {
            self.saved_words = crate::saved_words::words().unwrap_or_default();
        }

        if let Some((ps, choice)) = outcome.applied_reader_settings {
            self.apply_synced_reader_settings(&ps, choice, cx);
        }
        if outcome.need_dict_reload {
            self.dict_engine.reload();
        }
        if outcome.need_tts_reload {
            self.tts.config =
                crate::tts_engine::TtsConfig::load_for_slot(self.tts.config.active_slot);
        }
        self.apply_appearance();
        #[cfg(feature = "lastingtales")]
        if outcome.need_lt_reload {
            self.lt.store = hanstat::lastingtales::store::Store::load();
        }
        if outcome.need_voices_reload {
            self.tts.config.saved_local_voices = crate::tts_engine::load_saved_local_voices();
            if let Some(ref sel) = self.tts.config.local_designed
                && !self
                    .tts
                    .config
                    .saved_local_voices
                    .iter()
                    .any(|v| &v.id == sel)
            {
                self.tts.config.local_designed = None;
                self.tts.config.save();
            }
        }
        if !outcome.import_paths.is_empty() {
            self.enqueue_synced_import_paths(outcome.import_paths, cx);
        }
        self.apply_remote_sync_tombstones(
            outcome.deleted_book_ids,
            outcome.reset_book_ids,
            outcome.need_bookmarks_reload,
            cx,
        );
        self.store.rebuild_books_from_history();
        self.store.refresh_reading_summary();
        if outcome.need_recompute || known_dirty {
            self.auto_refresh_done_key = None;
            let rule_changed = self.reload_synced_plan_settings(cx);
            self.trigger_read_rule_reconcile(rule_changed, 0, true, cx);
        }
        self.backfill_place_progress_async(cx);
    }

    pub fn resolve_sync_conflict(
        &mut self,
        book_id: String,
        source_device: String,
        use_remote: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(pos) = self.sync_conflicts.iter().position(|c| {
            c.book_id == book_id && (source_device.is_empty() || c.source_device == source_device)
        }) else {
            return;
        };
        let conflict = self.sync_conflicts[pos].clone();
        let book_path = self
            .store
            .books
            .iter()
            .find(|b| b.id == conflict.book_id)
            .map(|b| b.path.clone());
        let settled = conflict.remote_place.revision.clone();
        let res = if use_remote {
            resolve_conflict_use_remote(
                &conflict.book_id,
                book_path.as_deref(),
                conflict.remote_place,
            )
        } else {
            resolve_conflict_keep_desktop(&conflict.book_id, &conflict.remote_place.revision)
        };
        match res {
            Ok(()) => {
                self.sync_conflicts.retain(|c| {
                    c.book_id != conflict.book_id
                        || !use_remote && c.remote_place.revision != settled
                });
                self.store.refresh_reading_summary();
                if use_remote {
                    self.backfill_place_progress_async(cx);
                }
                if is_dropbox_connected() {
                    self.sync_dropbox_internal(false, cx);
                }
                self.push_toast(
                    if use_remote {
                        format!(
                            "“{}” is now at the position from {}",
                            conflict.title, conflict.source_device
                        )
                    } else {
                        format!(
                            "Kept the position on this computer for “{}”",
                            conflict.title
                        )
                    },
                    cx,
                );
            }
            Err(e) => self.push_toast(format!("The position was not changed: {e}"), cx),
        }
    }

    pub fn open_catalogue_modal(&mut self, tab: CatalogueTab, cx: &mut Context<Self>) {
        self.open_menu = None;
        let tab = if tab == CatalogueTab::DuChinese && !self.store.settings.duchinese.enabled {
            CatalogueTab::Jjwxc
        } else {
            tab
        };
        self.catalogue_tab = tab;
        self.push_modal(ActiveModal::Catalogues);
        if tab == CatalogueTab::DuChinese {
            self.refresh_duchinese_imported(cx);
            if self.du_entries.is_empty() {
                self.load_duchinese_catalogue(cx);
            } else {
                self.refresh_duchinese_estimates(cx);
            }
        } else if tab == CatalogueTab::Jjwxc && !self.jj_session_checked {
            self.check_jjwxc_session_status(cx);
        } else if tab == CatalogueTab::SlowChinese && self.slow_episodes.is_empty() {
            self.load_slow_chinese_catalogue(cx);
        }
        cx.notify();
    }

    pub fn open_reset_book_modal(&mut self, book_id: &str, cx: &mut Context<Self>) {
        self.open_book_stats_reset_modal(book_id, false, cx);
    }

    pub fn open_delete_book_stats_modal(&mut self, book_id: &str, cx: &mut Context<Self>) {
        self.open_book_stats_reset_modal(book_id, true, cx);
    }

    fn open_book_stats_reset_modal(
        &mut self,
        book_id: &str,
        from_stats_delete: bool,
        cx: &mut Context<Self>,
    ) {
        self.home_cover_menu = None;
        self.stats_book_menu = None;
        let lib_title = self
            .store
            .books
            .iter()
            .find(|b| b.id == book_id)
            .map(|b| b.title.clone());
        let in_library = lib_title.is_some();
        let (stats_title, read_secs, read_chars, listen_secs, finished) = rs::with(|st| {
            st.books
                .get(book_id)
                .map(|b| {
                    let t = b.totals();
                    (
                        (!b.title.trim().is_empty()).then(|| b.title.clone()),
                        t.read_secs,
                        t.read_chars,
                        t.listen_secs,
                        b.finished.is_some(),
                    )
                })
                .unwrap_or((None, 0.0, 0, 0.0, false))
        });
        let title = lib_title
            .or(stats_title)
            .unwrap_or_else(|| "this book".to_owned());
        self.reset_book_confirm = Some(ResetBookConfirm {
            id: book_id.to_owned(),
            title,
            read_secs,
            read_chars,
            listen_secs,
            finished,
            in_library,
            from_stats_delete,
        });
        self.push_modal(ActiveModal::ResetBookConfirm);
        cx.notify();
    }

    /// Delete a dictionary, font, background or goal sound, after asking where
    /// if that kind of file is synced.
    pub fn ask_delete_file(
        &mut self,
        kind: &'static str,
        id: String,
        title: String,
        cx: &mut Context<Self>,
    ) {
        self.pending_file_delete = Some(FileDelete {
            kind,
            id,
            title,
            everywhere: false,
        });
        if kind == "dict" || crate::sync_files::is_synced(kind) {
            self.push_modal(ActiveModal::DeleteFileConfirm);
            cx.notify();
        } else {
            self.confirm_delete_file(cx);
        }
    }

    pub fn confirm_delete_file(&mut self, cx: &mut Context<Self>) {
        let Some(f) = self.pending_file_delete.take() else {
            return;
        };
        if self.active_modal == Some(ActiveModal::DeleteFileConfirm) {
            self.active_modal = self.modal_return.take();
        }
        let done = match f.kind {
            "dict" => self
                .dict_engine
                .delete_dict(&f.id, f.everywhere)
                .map(|()| format!("Deleted dictionary “{}”", f.title)),
            "font" => self.remove_user_font(&f.id, f.everywhere, cx),
            "vn_bg" => self.remove_vn_background(&f.id, f.everywhere, cx),
            _ => {
                self.reset_custom_goal_sound(f.everywhere, cx);
                Ok("Reset daily-goal sound to built-in cheer".to_owned())
            }
        };
        if f.everywhere && done.is_ok() {
            self.trigger_dropbox_sync_soon(cx);
        }
        self.push_toast(done.unwrap_or_else(|e| e), cx);
        cx.notify();
    }

    pub fn is_sync_active(&self) -> bool {
        is_dropbox_connected()
            || self
                .lan_server
                .as_ref()
                .is_some_and(|srv| !srv.paired_peers().is_empty())
    }

    /// Kick off an automatic background Dropbox sync soon after a destructive local sync event
    /// (global book delete, book reset, or stats reset) so peers converge quickly.
    pub fn trigger_dropbox_sync_soon(&mut self, cx: &mut Context<Self>) {
        if !self.dropbox_syncing && self.dropbox_config.auto_sync && is_dropbox_connected() {
            self.dropbox_startup_done = true;
            self.dropbox_last_auto_sync = Instant::now();
            self.sync_dropbox_internal(false, cx);
        }
    }

    fn apply_remote_sync_tombstones(
        &mut self,
        deleted_book_ids: Vec<String>,
        reset_book_ids: Vec<String>,
        need_bookmarks_reload: bool,
        cx: &mut Context<Self>,
    ) {
        if need_bookmarks_reload {
            self.bookmarks = crate::reader_state::BookmarksStore::load();
        }
        // A 简/繁 switch synced in for the open book.
        self.script_saved = crate::script_view::SavedState::load();
        self.restore_reader_script(cx);
        if !reset_book_ids.is_empty() {
            let reset_set: HashSet<String> = reset_book_ids.into_iter().collect();
            let mut prefs_dirty = false;
            if let Some(pos_map) = self
                .reader_prefs
                .extra
                .get_mut("positions")
                .and_then(|v| v.as_object_mut())
            {
                for bid in &reset_set {
                    if pos_map.remove(bid).is_some() {
                        prefs_dirty = true;
                    }
                }
            }
            if prefs_dirty {
                self.reader_prefs.save();
            }
            if let Some(ob) = &mut self.store.open_book
                && reset_set.contains(&ob.id)
            {
                ob.current_chapter = 0;
                ob.current_page = 0;
                ob.pending_restore_offset = None;
            }
            self.store.refresh_reading_summary();
        }
        if !deleted_book_ids.is_empty() {
            let del_set: HashSet<String> = deleted_book_ids.into_iter().collect();
            if let Ok(taken) = self
                .store
                .history
                .take_matching(|e| del_set.contains(&e.id))
                && !taken.is_empty()
            {
                let mut cols_changed = false;
                let mut left_out_changed = false;
                for (_, entry) in &taken {
                    self.store.history.forget(&entry.id);
                    self.store.covers.remove(&entry.id);
                    cols_changed |= self.store.columns.forget(&entry.id);
                    left_out_changed |= self.store.left_out.remove(&entry.id);
                }
                if cols_changed {
                    let _ = self.store.columns.save();
                }
                if left_out_changed {
                    self.save_left_out();
                }
                self.store.books.retain(|b| !del_set.contains(&b.id));
                self.lib_selected_ids.retain(|id| !del_set.contains(id));
                if self
                    .full_analysis
                    .as_ref()
                    .is_some_and(|a| del_set.contains(&a.id))
                {
                    self.full_analysis = None;
                }
                if self
                    .store
                    .open_book
                    .as_ref()
                    .is_some_and(|b| del_set.contains(&b.id))
                {
                    self.store.open_book = None;
                    if self.route == Route::Book {
                        self.route = Route::Library;
                    } else if self.route == Route::Reader {
                        self.route = Route::Home;
                    }
                }
                self.store.refresh_reading_summary();
                let n = taken.len();
                let msg = if n == 1 {
                    format!("Removed “{}” (deleted on another device)", taken[0].1.title)
                } else {
                    format!("Removed {n} books deleted on another device")
                };
                self.push_toast(msg, cx);
            }
        }
    }

    pub fn confirm_reset_book(&mut self, cx: &mut Context<Self>) {
        let Some(info) = self.reset_book_confirm.take() else {
            return;
        };
        self.active_modal = None;
        self.stats_book_menu = None;
        let reset_ts_ms = hanstat::android_lan_core::tombstones::now_unix_ms()
            .max(rs::max_book_timestamp_ms(&info.id));
        rs::reset_book(&info.id);
        let _ = rs::save();
        let _ = hanstat::android_lan_core::revisions::Revisions::update(|r| r.forget(&info.id));
        let _ = hanstat::android_lan_core::tombstones::LocalSyncTombstones::update(|ts| {
            ts.record_book_reset(&info.id, reset_ts_ms)
        });
        // Clear any legacy position saved in `reader.json`.
        if let Some(pos_map) = self
            .reader_prefs
            .extra
            .get_mut("positions")
            .and_then(|v| v.as_object_mut())
            && pos_map.remove(&info.id).is_some()
        {
            self.reader_prefs.save();
        }
        if let Some(ob) = &mut self.store.open_book
            && ob.id == info.id
        {
            ob.current_chapter = 0;
            ob.current_page = 0;
            ob.pending_restore_offset = None;
        }
        self.store.refresh_reading_summary();
        self.trigger_library_recompute(cx);
        self.trigger_dropbox_sync_soon(cx);
        let toast = if info.from_stats_delete {
            format!("Deleted reading stats for “{}”", info.title)
        } else {
            format!("Reset reading data for “{}”", info.title)
        };
        self.push_toast(toast, cx);
    }

    fn finalize_pending_book_undo(&mut self, cx: &mut Context<Self>) {
        let Some(PendingBookUndo {
            taken,
            delete_all_devices,
            ..
        }) = self.pending_book_undo.take()
        else {
            return;
        };
        let sync_active = self.is_sync_active();
        let now_ms = hanstat::android_lan_core::tombstones::now_unix_ms();
        let mut cols_changed = false;
        let mut left_out_changed = false;
        let taken_ids: Vec<String> = taken.iter().map(|(_, e)| e.id.clone()).collect();
        let _ = hanstat::android_lan_core::tombstones::LocalSyncTombstones::update(|tombstones| {
            for id in &taken_ids {
                if delete_all_devices || !sync_active {
                    // Always record global delete tombstone unless user explicitly chose "this device only" while sync is active.
                    tombstones.record_book_deleted_all(id, now_ms);
                } else {
                    tombstones.record_book_deleted_local(id);
                }
            }
        });
        for (_, entry) in taken {
            self.store.history.forget(&entry.id);
            self.store.covers.remove(&entry.id);
            cols_changed |= self.store.columns.forget(&entry.id);
            left_out_changed |= self.store.left_out.remove(&entry.id);
        }
        if cols_changed {
            let _ = self.store.columns.save();
        }
        if left_out_changed {
            self.save_left_out();
        }
        if delete_all_devices {
            self.trigger_dropbox_sync_soon(cx);
        }
    }

    pub fn request_remove_book_from_library(&mut self, book_id: &str, cx: &mut Context<Self>) {
        let mut ids = HashSet::with_capacity(1);
        ids.insert(book_id.to_owned());
        self.request_remove_books_from_library(&ids, cx);
    }

    pub fn request_remove_books_from_library(
        &mut self,
        book_ids: &HashSet<String>,
        cx: &mut Context<Self>,
    ) {
        if book_ids.is_empty() {
            return;
        }
        self.home_cover_menu = None;
        self.book_export_open = false;
        let mut targets: Vec<(String, String)> = self
            .store
            .books
            .iter()
            .filter(|b| book_ids.contains(&b.id))
            .map(|b| (b.id.clone(), b.title.clone()))
            .collect();
        if targets.is_empty() {
            for id in book_ids {
                let title = self
                    .store
                    .open_book
                    .as_ref()
                    .filter(|b| &b.id == id)
                    .map(|b| b.title.clone())
                    .unwrap_or_else(|| id.clone());
                targets.push((id.clone(), title));
            }
        }
        self.pending_delete_all_devices = self.is_sync_active();
        self.pending_delete_books = Some(targets);
        self.push_modal(ActiveModal::DeleteBooksConfirm);
        cx.notify();
    }

    pub fn confirm_pending_delete_books(&mut self, cx: &mut Context<Self>) {
        let Some(targets) = self.pending_delete_books.take() else {
            return;
        };
        if self.active_modal == Some(ActiveModal::DeleteBooksConfirm) {
            self.active_modal = self.modal_return.take();
        }
        let delete_all = self.is_sync_active() && self.pending_delete_all_devices;
        let ids: HashSet<String> = targets.into_iter().map(|(id, _)| id).collect();
        self.remove_books_from_library(&ids, delete_all, cx);
    }

    pub fn remove_books_from_library(
        &mut self,
        book_ids: &HashSet<String>,
        delete_all_devices: bool,
        cx: &mut Context<Self>,
    ) {
        if book_ids.is_empty() {
            return;
        }
        self.home_cover_menu = None;
        self.book_export_open = false;
        // Finalize any prior pending undo first.
        self.finalize_pending_book_undo(cx);
        match self
            .store
            .history
            .take_matching(|e| book_ids.contains(&e.id))
        {
            Ok(taken) if !taken.is_empty() => {
                let removed_ids: HashSet<String> =
                    taken.iter().map(|(_, e)| e.id.clone()).collect();
                let toast = if taken.len() == 1 {
                    if delete_all_devices {
                        format!(
                            "Removed “{}” (will delete on all devices)",
                            taken[0].1.title
                        )
                    } else {
                        format!("Removed “{}” from this device", taken[0].1.title)
                    }
                } else if delete_all_devices {
                    format!("Removed {} books (will delete on all devices)", taken.len())
                } else {
                    format!("Removed {} books from this device", taken.len())
                };
                self.store.books.retain(|b| !removed_ids.contains(&b.id));
                self.lib_selected_ids.retain(|id| !removed_ids.contains(id));
                if self
                    .full_analysis
                    .as_ref()
                    .is_some_and(|a| removed_ids.contains(&a.id))
                {
                    self.full_analysis = None;
                }
                if self
                    .store
                    .open_book
                    .as_ref()
                    .is_some_and(|b| removed_ids.contains(&b.id))
                {
                    self.store.open_book = None;
                    if self.route == Route::Book {
                        self.route = Route::Library;
                    } else if self.route == Route::Reader {
                        self.route = Route::Home;
                    }
                }
                self.pending_book_undo = Some(PendingBookUndo {
                    taken,
                    delete_all_devices,
                    until: Instant::now() + Duration::from_secs(8),
                });
                self.store.refresh_reading_summary();
                self.trigger_library_recompute(cx);
                self.push_toast(toast, cx);
            }
            Ok(_) => {}
            Err(e) => self.push_toast(format!("Remove failed: {e}"), cx),
        }
    }

    pub fn undo_remove_book(&mut self, cx: &mut Context<Self>) {
        let Some(PendingBookUndo { taken, .. }) = self.pending_book_undo.take() else {
            return;
        };
        let toast = if taken.len() == 1 {
            format!("Restored “{}”", taken[0].1.title)
        } else {
            format!("Restored {} books", taken.len())
        };
        if let Err(e) = self.store.history.restore_taken(&taken) {
            self.push_toast(format!("Undo failed: {e}"), cx);
            return;
        }
        self.store.rebuild_books_from_history();
        self.trigger_library_recompute(cx);
        self.push_toast(toast, cx);
    }

    pub fn open_whats_new(&mut self, cx: &mut Context<Self>) {
        self.whats_new_since = None;
        self.push_modal(ActiveModal::WhatsNew);
        cx.notify();
    }

    pub fn save_reader_prefs(&mut self) {
        self.save_reader_prefs_inner(true);
    }

    fn save_reader_prefs_inner(&mut self, touch_sync_ts: bool) {
        let prev_theme = self.reader_prefs.theme.clone();
        let prev_size = self.reader_prefs.size;
        let prev_line = self.reader_prefs.line_spacing;
        let prev_spread = self.reader_prefs.spread;
        let prev_vertical = self.reader_prefs.vertical;
        let new_spread = matches!(self.reader_layout_main, ReaderLayoutMode::TwoPageSpread);
        let new_vertical = matches!(self.reader_layout_main, ReaderLayoutMode::Vertical);

        self.reader_prefs.theme = self.reader_theme_id.clone();
        self.reader_prefs.size = self.reader_font_size;
        self.reader_prefs.line_spacing = self.reader_line_height;
        self.reader_prefs.spread = new_spread;
        self.reader_prefs.vertical = new_vertical;
        self.reader_prefs.extra.insert(
            "layout_ja".to_owned(),
            serde_json::Value::String(layout_name(self.reader_layout_ja).to_owned()),
        );
        self.reader_prefs.extra.insert(
            "ja_furigana".to_owned(),
            serde_json::Value::String(self.reader_furigana.pref_str().to_owned()),
        );
        let vm = match self.reader_layout_main {
            ReaderLayoutMode::ContinuousScroll => "Scroll",
            ReaderLayoutMode::VisualNovel => "VisualNovel",
            _ => "Pages",
        };
        self.reader_prefs.extra.insert(
            "view_mode".to_owned(),
            serde_json::Value::String(vm.to_owned()),
        );
        let marks_mode = match self.reader_word_highlights {
            WordHighlightMode::Off => "Off",
            WordHighlightMode::UnknownOnly => "Unknown",
            WordHighlightMode::ByAnkiStatus => "Anki",
        };
        let marks_obj = self
            .reader_prefs
            .extra
            .entry("marks".to_owned())
            .or_insert_with(|| serde_json::Value::Object(serde_json::Map::new()));
        if let serde_json::Value::Object(map) = marks_obj {
            map.insert(
                "mode".to_owned(),
                serde_json::Value::String(marks_mode.to_owned()),
            );
        }
        self.reader_prefs.bottom_bar = self.bottom_bar;
        self.reader_prefs.save();
        if touch_sync_ts {
            let mut keys: Vec<&str> = Vec::new();
            if prev_theme != self.reader_theme_id {
                keys.push("theme");
            }
            if prev_vertical != new_vertical || prev_spread != new_spread {
                keys.push("direction");
                keys.push("layout:desktop");
            }
            if (prev_size - self.reader_font_size).abs() > 0.01
                || (prev_line - self.reader_line_height).abs() > 0.001
            {
                keys.push("typography");
                keys.push("layout:desktop");
            }
            if keys.is_empty() {
                // Non-size/theme reader preference (e.g. margins, sans_default, paragraph_spacing, furigana, VN, fonts).
                keys.push("typography");
                keys.push("layout:desktop");
                keys.push("reader_prefs");
            }
            touch_sync_settings(&keys);
        }
    }

    pub fn import_hbook_dialog(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let picked = rfd::AsyncFileDialog::new()
                .add_filter("夜读 Audio Package (.hbook)", &["hbook", "zip"])
                .pick_file()
                .await;
            let Some(handle) = picked else {
                return;
            };
            let path = handle.path().to_path_buf();
            let _ = this.update(cx, |app, cx| {
                app.import_hbook_path(path, cx);
            });
        })
        .detach();
    }

    pub fn import_hbook_path(&mut self, path: std::path::PathBuf, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    hanstat_reading_core::audio::inspect_hbook(&path).map(|info| {
                        IncomingBook::Package {
                            title: package_title(&path, &info.filename),
                            path,
                            id: info.book_id,
                        }
                    })
                })
                .await;
            let _ = this.update(cx, |app, cx| match result {
                Ok(incoming) => app.check_duplicate(incoming, cx),
                Err(e) => app.push_toast(e, cx),
            });
        })
        .detach();
    }

    fn install_hbook(
        &mut self,
        path: std::path::PathBuf,
        expected_id: String,
        replace: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let library_books: Vec<(String, std::path::PathBuf)> = self
            .store
            .books
            .iter()
            .map(|b| (b.id.clone(), b.path.clone()))
            .collect();
        cx.spawn(async move |this, cx| {
            let extracted = cx
                .background_executor()
                .spawn(async move {
                    let info = hanstat_reading_core::audio::inspect_hbook(&path)?;
                    if info.book_id != expected_id { return Err("The selected audio package changed.".to_owned()); }
                    let existing_path = if info.includes_book {
                        None
                    } else {
                        library_books
                            .iter()
                            .find(|(id, p)| id == &info.book_id && p.is_file())
                            .map(|(_, p)| p.clone())
                    };
                    let audio_root = hanstat::models::cache_dir().join("tts");
                    let books_dir = hanstat::models::app_dir().join("books").join(&info.book_id);
                    let res = hanstat_reading_core::audio::import_hbook(
                        &path,
                        &audio_root,
                        &books_dir,
                        existing_path.as_deref(),
                    )?;
                    let book_dest = res
                        .extracted_book_path
                        .or(existing_path)
                        .ok_or_else(|| {
                            format!(
                                "This audio package does not include the book file ({}). Import the matching book first.",
                                res.filename
                            )
                        })?;
                    let (open, cover) = crate::store::load_open_book_blocking(
                        &book_dest,
                        None,
                        None,
                        true,
                    )?;
                    let stem = open.title.clone();
                    Ok::<_, String>((open, cover, stem, res.clip_count as usize))
                })
                .await;
            let _ = this.update(cx, |app, cx| match extracted {
                Ok((open, cover, stem, extracted_clips)) => {
                    app.active_modal = None;
                    app.store.install_open_book(open, cover);
                    app.apply_layout_for_open_book();
                    app.restore_reader_script(cx);
                    app.spawn_hydrate_unloaded_chapters(cx);
                    app.analyse_import(replace, cx);
                    app.navigate(Route::Reader, cx);
                    let msg = if extracted_clips > 0 {
                        format!("Imported .hbook “{stem}” with {extracted_clips} audio files")
                    } else {
                        format!("Imported .hbook “{stem}”")
                    };
                    app.push_toast(msg, cx);
                }
                Err(e) => app.push_toast(e, cx),
            });
        })
        .detach();
    }

    pub fn export_saved_words_csv(&mut self, master: bool, cx: &mut Context<Self>) {
        let (id, default_name, empty) = if master {
            (
                None,
                "master-word-list.csv".to_owned(),
                "No dictionary words saved yet",
            )
        } else {
            let Some(book) = &self.store.open_book else {
                return;
            };
            let title = book
                .title
                .replace(['<', '>', ':', '"', '/', '\\', '|', '?', '*'], "_");
            (
                Some(book.id.clone()),
                format!("{title}-saved-words.csv"),
                "No dictionary words saved for this book yet",
            )
        };
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { crate::saved_words::export(id.as_deref()) })
                .await;
            let csv = match result {
                Ok(Some(csv)) => csv,
                Ok(None) => {
                    let _ = this.update(cx, |app, cx| app.push_toast(empty, cx));
                    return;
                }
                Err(e) => {
                    let _ = this.update(cx, |app, cx| {
                        app.push_toast(format!("Export failed: {e}"), cx)
                    });
                    return;
                }
            };
            let Some(file) = rfd::AsyncFileDialog::new()
                .set_file_name(&default_name)
                .add_filter("CSV", &["csv"])
                .save_file()
                .await
            else {
                return;
            };
            let path = file.path().to_path_buf();
            let disp = path.display().to_string();
            let result = cx
                .background_executor()
                .spawn(async move { std::fs::write(path, csv) })
                .await;
            let _ = this.update(cx, |app, cx| match result {
                Ok(()) => app.push_toast(format!("Saved {disp}"), cx),
                Err(e) => app.push_toast(format!("Export failed: {e}"), cx),
            });
        })
        .detach();
    }

    pub fn export_book_words_csv(&mut self, cx: &mut Context<Self>) {
        let Some(a) = &self.full_analysis else {
            return;
        };
        let default_name = format!("{}-words.csv", a.report.title.as_deref().unwrap_or("book"));
        let report = std::sync::Arc::clone(&a.report);
        cx.spawn(async move |this, cx| {
            let picked = rfd::AsyncFileDialog::new()
                .set_file_name(&default_name)
                .add_filter("CSV", &["csv"])
                .save_file()
                .await;
            let Some(handle) = picked else {
                return;
            };
            let path = handle.path().to_path_buf();
            let disp = path.display().to_string();
            let res = cx
                .background_executor()
                .spawn(async move {
                    let csv = hanstat::analyze::freq_csv(&report.word_freq, "word");
                    std::fs::write(&path, csv)
                })
                .await;
            let _ = this.update(cx, |app, cx| match res {
                Ok(()) => app.push_toast(format!("Saved {disp}"), cx),
                Err(e) => app.push_toast(format!("Export failed: {e}"), cx),
            });
        })
        .detach();
    }

    pub fn export_book_chars_csv(&mut self, cx: &mut Context<Self>) {
        let Some(a) = &self.full_analysis else {
            return;
        };
        let default_name = format!("{}-chars.csv", a.report.title.as_deref().unwrap_or("book"));
        let report = std::sync::Arc::clone(&a.report);
        cx.spawn(async move |this, cx| {
            let picked = rfd::AsyncFileDialog::new()
                .set_file_name(&default_name)
                .add_filter("CSV", &["csv"])
                .save_file()
                .await;
            let Some(handle) = picked else {
                return;
            };
            let path = handle.path().to_path_buf();
            let disp = path.display().to_string();
            let res = cx
                .background_executor()
                .spawn(async move {
                    let pairs: Vec<(String, u32)> = report
                        .char_freq
                        .iter()
                        .map(|(c, n)| (c.to_string(), *n))
                        .collect();
                    let csv = hanstat::analyze::freq_csv(&pairs, "char");
                    std::fs::write(&path, csv)
                })
                .await;
            let _ = this.update(cx, |app, cx| match res {
                Ok(()) => app.push_toast(format!("Saved {disp}"), cx),
                Err(e) => app.push_toast(format!("Export failed: {e}"), cx),
            });
        })
        .detach();
    }

    pub fn export_book_json(&mut self, cx: &mut Context<Self>) {
        let Some(a) = &self.full_analysis else {
            return;
        };
        let default_name = format!(
            "{}-report.json",
            a.report.title.as_deref().unwrap_or("book")
        );
        let report = std::sync::Arc::clone(&a.report);
        cx.spawn(async move |this, cx| {
            let picked = rfd::AsyncFileDialog::new()
                .set_file_name(&default_name)
                .add_filter("JSON", &["json"])
                .save_file()
                .await;
            let Some(handle) = picked else {
                return;
            };
            let path = handle.path().to_path_buf();
            let disp = path.display().to_string();
            let res = cx
                .background_executor()
                .spawn(async move {
                    let json = serde_json::to_string_pretty(&*report)
                        .map_err(|e| format!("Serialize failed: {e}"))?;
                    std::fs::write(&path, json).map_err(|e| format!("Export failed: {e}"))
                })
                .await;
            let _ = this.update(cx, |app, cx| match res {
                Ok(()) => app.push_toast(format!("Saved {disp}"), cx),
                Err(e) => app.push_toast(e, cx),
            });
        })
        .detach();
    }

    pub fn export_book_unknown_txt(&mut self, cx: &mut Context<Self>) {
        let Some(a) = &self.full_analysis else {
            return;
        };
        let default_name = format!(
            "{}-unknown-words.txt",
            a.report.title.as_deref().unwrap_or("book")
        );
        let words: Vec<String> = a
            .report
            .word_freq
            .iter()
            .filter(|(w, _)| !a.knowledge.word(w).is_known())
            .map(|(w, _)| w.clone())
            .collect();
        cx.spawn(async move |this, cx| {
            let picked = rfd::AsyncFileDialog::new()
                .set_file_name(&default_name)
                .add_filter("Text file", &["txt"])
                .save_file()
                .await;
            let Some(handle) = picked else {
                return;
            };
            let path = handle.path().to_path_buf();
            let count = words.len();
            let body = words.join("\n");
            let res = cx
                .background_executor()
                .spawn(async move { std::fs::write(&path, body) })
                .await;
            let _ = this.update(cx, |app, cx| match res {
                Ok(()) => app.push_toast(format!("Exported {count} unknown words"), cx),
                Err(e) => app.push_toast(format!("Export failed: {e}"), cx),
            });
        })
        .detach();
    }

    pub fn copy_book_unique_words(&mut self, cx: &mut Context<Self>) {
        let Some(a) = &self.full_analysis else {
            return;
        };
        let words: Vec<&str> = a.report.word_freq.iter().map(|(w, _)| w.as_str()).collect();
        let n = words.len();
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(words.join("\n")));
        self.push_toast(format!("Copied {n} unique words to clipboard"), cx);
    }

    pub fn copy_book_unique_chars(&mut self, cx: &mut Context<Self>) {
        let Some(a) = &self.full_analysis else {
            return;
        };
        let chars: String = a.report.char_freq.iter().map(|(c, _)| *c).collect();
        let n = a.report.char_freq.len();
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(chars));
        self.push_toast(format!("Copied {n} unique characters to clipboard"), cx);
    }

    pub fn export_book_epub_copy(&mut self, cx: &mut Context<Self>) {
        let Some(a) = &self.full_analysis else {
            return;
        };
        let src = a.path.clone();
        if !src.is_file() {
            self.push_toast("Source book file not found on disk", cx);
            return;
        }
        let ext = src
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("epub")
            .to_owned();
        let title = a
            .report
            .title
            .as_deref()
            .unwrap_or("book")
            .chars()
            .map(|c| {
                if c.is_alphanumeric() || c == '-' || c == '_' || c == ' ' {
                    c
                } else {
                    '_'
                }
            })
            .collect::<String>();
        let default_name = format!("{title}.{ext}");
        let rx = cx.prompt_for_new_path(
            src.parent().unwrap_or_else(|| std::path::Path::new(".")),
            Some(&default_name),
        );
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(dest))) = rx.await else {
                return;
            };
            let res = std::fs::copy(&src, &dest);
            let _ = this.update(cx, |app, cx| match res {
                Ok(_) => app.push_toast(format!("Saved copy to {}", dest.display()), cx),
                Err(e) => app.push_toast(format!("Copy failed: {e}"), cx),
            });
        })
        .detach();
    }

    pub fn add_selected_user_names(&mut self, words: Vec<String>, cx: &mut Context<Self>) {
        if words.is_empty() {
            return;
        }
        let lang = self
            .full_analysis
            .as_ref()
            .map_or(Lang::Zh, |a| a.book.lang);
        let n = words.len();
        for w in &words {
            self.save_forced_name(lang, w);
            self.user_names.insert(w.clone());
        }
        self.book_sug_selected.clear();
        self.auto_refresh_done_key = None;
        crate::reader_state::invalidate_word_mark_cache();
        if let Some(a) = &mut self.full_analysis {
            let set: HashSet<&str> = words.iter().map(String::as_str).collect();
            std::sync::Arc::make_mut(&mut a.suggestions).retain(|c| !set.contains(c.word.as_str()));
        }
        self.push_toast(
            format!("Added {n} name(s) — reanalyse to apply to word counts"),
            cx,
        );
        cx.notify();
    }

    pub fn open_book_analysis_options(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self
            .full_analysis
            .as_ref()
            .map(|a| a.id.clone())
            .or_else(|| self.store.open_book.as_ref().map(|b| b.id.clone()))
        else {
            return;
        };
        let path = self
            .full_analysis
            .as_ref()
            .map(|a| a.path.as_path())
            .or_else(|| {
                self.store
                    .books
                    .iter()
                    .find(|b| b.id == id)
                    .map(|b| b.path.as_path())
            })
            .unwrap_or_else(|| std::path::Path::new(""));
        let cur = self.store.settings.inputs_for(path, Some(&id));
        self.book_opts_book_id = Some(id);
        self.book_opts_lang = cur.language;
        self.book_opts_enc = cur.encoding;
        self.book_opts_seg = Some(self.default_segmenter);
        self.active_modal = Some(ActiveModal::BookAnalysisOptions);
        cx.notify();
    }

    pub fn save_book_analysis_options(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.book_opts_book_id.clone() else {
            return;
        };
        let opts = hanstat::extract::InputOptions {
            encoding: self.book_opts_enc,
            language: self.book_opts_lang,
        };
        self.store.settings.set_inputs_for(&id, opts);
        let now_ms = hanstat::android_lan_core::tombstones::now_unix_ms();
        self.store
            .settings
            .book_inputs_updated
            .insert(id.clone(), now_ms);
        if let Some(seg) = self.book_opts_seg {
            self.default_segmenter = seg;
        }
        let _ = self.store.settings.save();
        crate::sync_backend::touch_sync_settings(&["reading_speeds"]);
        self.active_modal = None;
        self.trigger_book_analysis(cx);
        self.push_toast("Saved per-book analysis options — reanalysing…", cx);
        cx.notify();
    }

    pub fn import_custom_goal_sound(&mut self, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Choose custom daily-goal sound (.opus, .ogg, .wav, .mp3)".into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = rx.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let res = cx
                .background_executor()
                .spawn(async move { crate::mascot::import_custom_goal_sound_file(&path) })
                .await;
            let _ = this.update(cx, |app, cx| match res {
                Ok(()) => {
                    crate::sync_files::note_added("goal_sound", &[crate::sync_files::GOAL_SOUND]);
                    rs::update_meta(|st| {
                        st.settings.goal_sound = true;
                        st.settings.goal_sound_voice = Some("file".to_owned());
                        st.settings.goal_sound_made = "file".to_owned();
                    });
                    let _ = rs::save();
                    crate::sync_backend::touch_sync_settings(&["mascot_sound", "tracker"]);
                    app.push_toast("Imported custom daily-goal sound", cx);
                    cx.notify();
                }
                Err(e) => app.push_toast(e, cx),
            });
        })
        .detach();
    }

    pub fn synthesize_custom_goal_sound(&mut self, cx: &mut Context<Self>) {
        if self.goal_sound_synth_busy {
            return;
        }
        let text = self.goal_sound_text_input.read(cx).value.trim().to_owned();
        if text.is_empty() {
            self.push_toast("Enter custom cheer text first", cx);
            return;
        }
        self.goal_sound_synth_busy = true;
        let tts_cfg = self.tts.config.clone();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let text_bg = text.clone();
            let res =
                cx.background_executor()
                    .spawn(async move {
                        crate::mascot::synthesize_goal_sound_blocking(&text_bg, &tts_cfg)
                    })
                    .await;
            let _ = this.update(cx, |app, cx| {
                app.goal_sound_synth_busy = false;
                match res {
                    Ok(voice_id) => {
                        crate::sync_files::note_added(
                            "goal_sound",
                            &[crate::sync_files::GOAL_SOUND],
                        );
                        let made = format!("{voice_id}\n{text}");
                        rs::update_meta(|st| {
                            st.settings.goal_sound = true;
                            st.settings.goal_sound_voice = Some(voice_id.clone());
                            st.settings.goal_sound_text = text.clone();
                            st.settings.goal_sound_made = made;
                        });
                        let _ = rs::save();
                        crate::sync_backend::touch_sync_settings(&["mascot_sound", "tracker"]);
                        app.push_toast("Synthesised custom daily-goal cheer", cx);
                    }
                    Err(e) => app.push_toast(format!("Synthesis failed: {e}"), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn preview_goal_sound(&mut self, cx: &mut Context<Self>) {
        let (voice, text, made) = rs::with(|st| {
            (
                st.settings.goal_sound_voice.clone(),
                st.settings.goal_sound_text.clone(),
                st.settings.goal_sound_made.clone(),
            )
        });
        let design = self.store.settings.mascot_design;
        let (_cheer, _secs, _handle) =
            crate::mascot::play_goal_met_voice(design, voice.as_deref(), &text, &made, true);
        self.push_toast("Playing daily-goal sound preview…", cx);
    }

    pub fn reset_custom_goal_sound(&mut self, everywhere: bool, cx: &mut Context<Self>) {
        crate::mascot::clear_custom_goal_sound();
        crate::sync_files::note_deleted("goal_sound", &[crate::sync_files::GOAL_SOUND], everywhere);
        rs::update_meta(|st| {
            st.settings.goal_sound_voice = None;
            st.settings.goal_sound_text.clear();
            st.settings.goal_sound_made.clear();
        });
        let _ = rs::save();
        crate::sync_backend::touch_sync_settings(&["mascot_sound", "tracker"]);
        cx.notify();
    }

    /// The comic on the screen, else the open book.
    pub fn popup_source(&self) -> Option<PopupSource> {
        if let Some(c) = self.comic_shown() {
            return Some(PopupSource {
                id: c.comic.id.clone(),
                title: c.comic.title.clone(),
                lang: c.lang,
            });
        }
        self.store.open_book.as_ref().map(|b| PopupSource {
            id: b.id.clone(),
            title: b.title.clone(),
            lang: b.lang,
        })
    }

    /// The paragraph a looked-up word is in: a chapter's own text, or a
    /// bubble on a page.
    pub fn popup_source_text(&self, chapter_idx: usize, para_idx: usize) -> Option<String> {
        if self.comic_shown().is_some() {
            return self.comic_text(chapter_idx, para_idx);
        }
        let chapter = self.store.open_book.as_ref()?.chapters.get(chapter_idx)?;
        chapter.original_paragraph(para_idx).cloned()
    }

    /// The language of popup lookups: the comic's or open book's, else `fallback`.
    pub fn popup_lang(&self, fallback: Lang) -> Lang {
        if let Some(c) = self.comic_shown() {
            return c.lang;
        }
        self.store.open_book.as_ref().map_or(fallback, |b| b.lang)
    }

    /// Follows the pointer with the popup's edge. `false` when none is dragged.
    pub fn drag_popup_size(
        &mut self,
        ev: &MouseMoveEvent,
        viewport: gpui::Size<gpui::Pixels>,
        top_clear: f32,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(drag) = self.popup_resize_drag else {
            return false;
        };
        let (Some(MouseButton::Left), Some(word)) = (
            ev.pressed_button,
            self.active_lookup
                .as_ref()
                .map(|l| (l.chapter_idx, l.para_idx, l.byte_start)),
        ) else {
            return self.end_popup_drag(cx);
        };
        let by = ev.position - drag.start_mouse;
        let (place, size) = crate::views::reader::drag_popup(&drag, by, viewport, top_clear);
        self.dict_engine.config.popup_size = Some(size);
        self.popup_placed = Some(PlacedPopup {
            word,
            viewport,
            place,
        });
        self.notify_dict_popup(cx);
        true
    }

    /// Keeps the new size. `false` when nothing was dragged.
    pub fn end_popup_drag(&mut self, cx: &mut Context<Self>) -> bool {
        if self.popup_resize_drag.take().is_none() {
            return false;
        }
        self.dict_engine.save_config();
        self.notify_dict_popup(cx);
        true
    }

    /// The words known in `lang`, for the popup and the reader's highlights
    /// alike: kept up to date as words are marked. The open analysis only
    /// stands in for it, and only for its own language.
    pub fn knowledge_of(&self, lang: Lang) -> Option<&Arc<hanstat::anki::Knowledge>> {
        self.reader_knowledge[lang].as_ref().or_else(|| {
            self.full_analysis
                .as_ref()
                .filter(|a| a.book.lang == lang)
                .map(|a| &a.knowledge)
        })
    }

    /// Change the words known in `lang` at once, ahead of the recompute.
    fn edit_knowledge(&mut self, lang: Lang, edit: impl Fn(&mut hanstat::anki::Knowledge)) {
        // Results computed from an older state must not undo this.
        self.known_rev = self.known_rev.wrapping_add(1);
        for k in self.reader_knowledge[lang].as_mut().into_iter().chain(
            self.full_analysis
                .as_mut()
                .filter(|a| a.book.lang == lang)
                .map(|a| &mut a.knowledge),
        ) {
            edit(Arc::make_mut(k));
        }
        crate::reader_state::invalidate_word_mark_cache();
    }

    /// The names of `lang` the reader leaves unmarked.
    pub fn reader_names(&self, lang: Lang) -> HashSet<String> {
        match self.store.known.lang_words(lang) {
            Some(lw) => lw.names.iter().cloned().collect(),
            None if lang.is_zh() => self.user_names.clone(),
            None => HashSet::new(),
        }
    }

    /// What a popup entry's known mark is about: the word, or the form the
    /// book has where every form counts apart.
    pub fn known_word_of<'a>(&self, g: &'a PopupGroup) -> &'a str {
        if self.store.known.match_word_forms {
            &g.book_word
        } else {
            &g.form
        }
    }

    pub fn set_match_word_forms(&mut self, on: bool, cx: &mut Context<Self>) {
        self.store.known.match_word_forms = on;
        let _ = self.store.known.save();
        crate::sync_backend::touch_sync_settings(&["reading_speeds"]);
        crate::reader_state::invalidate_word_mark_cache();
        // Words saved as a form of another count for it only when on.
        self.schedule_vocab_recompute(true, cx);
        cx.notify();
    }

    pub fn word_known_state(&self, word: &str, lang: Lang) -> WordKnownState {
        if let Some(k) = self.knowledge_of(lang) {
            let status = k.word(word);
            if matches!(
                status,
                hanstat::anki::Status::Young | hanstat::anki::Status::Mature
            ) {
                return WordKnownState::FromAnki(status);
            }
            if status == hanstat::anki::Status::Listed {
                return WordKnownState::RemovableKnown;
            }
            // `k` already indexes all Anki + HSK/TOCFL/list/read/marked known words
            // in O(1) and is updated in-place by `mark_word_known` / `mark_word_unknown`.
            return WordKnownState::Unknown;
        }

        // Startup fallback before `reader_knowledge_*` finishes loading: check only
        // the small manual `marked` list (avoid O(N) full `Known::knows` scan on render).
        if let Some(lw) = self.store.known.lang_words(lang) {
            if lw.marked.iter().any(|w| w == word) {
                return WordKnownState::RemovableKnown;
            }
        } else {
            let fold = self.fold_trad_simp;
            let target = hanstat::anki::fold(word, fold);
            if self
                .store
                .known
                .marked
                .iter()
                .any(|w| hanstat::anki::fold(w, fold) == target)
            {
                return WordKnownState::RemovableKnown;
            }
        }
        WordKnownState::Unknown
    }

    /// Drop what was said about `word` by hand, so lists, books and Anki decide.
    pub fn clear_word_mark(&mut self, word: &str, lang: Lang, cx: &mut Context<Self>) {
        let fold = self.fold_trad_simp;
        let back = if let Some(lw) = self.store.known.lang_words_mut(lang) {
            let n = lw.unknown.len();
            lw.unknown.retain(|w| w != word);
            let back = n != lw.unknown.len();
            self.store.known.mark_lang(lang, word, false);
            back
        } else {
            self.store.known.set_marked(word, false);
            self.store.known.set_unknown(word, false, fold)
        };
        let _ = self.store.known.save();
        self.edit_knowledge(lang, |k| {
            if back {
                k.add_listed([word], "Known".to_owned())
            } else {
                k.words.remove(word);
                k.words
                    .remove(&hanstat::anki::fold(word, fold && lang.is_zh()));
            }
        });
        self.schedule_vocab_recompute(self.full_analysis.is_some(), cx);
        self.push_toast(format!("“{word}” is back to what it was"), cx);
    }

    pub fn mark_word_unknown(&mut self, word: &str, lang: Lang, cx: &mut Context<Self>) {
        if !lang.is_zh() {
            self.store.known.set_lang_known_by_hand(lang, word, false);
        } else {
            self.store
                .known
                .set_known_by_hand(word, false, self.fold_trad_simp);
        }
        let _ = self.store.known.save();
        let folded = hanstat::anki::fold(word, lang.is_zh());
        self.edit_knowledge(lang, |k| {
            k.words.remove(word);
            k.words.remove(&folded);
        });
        self.schedule_vocab_recompute(self.full_analysis.is_some(), cx);
        self.push_toast(format!("Marked “{word}” unknown"), cx);
    }

    /// Raw Anki status for `word` (including `New` and `Learning`, which are not
    /// counted as known yet but shown as badges in the lookup popup header).
    pub fn word_anki_status(&self, word: &str, lang: Lang) -> Option<hanstat::anki::Status> {
        let st = self.knowledge_of(lang)?.word(word);
        matches!(
            st,
            hanstat::anki::Status::New
                | hanstat::anki::Status::Learning
                | hanstat::anki::Status::Young
                | hanstat::anki::Status::Mature
        )
        .then_some(st)
    }

    pub fn is_word_name(&self, word: &str, lang: Lang) -> bool {
        let w = word.trim();
        if w.is_empty() {
            return false;
        }
        if let Some(lw) = self.store.known.lang_words(lang) {
            lw.names.iter().any(|x| x == w)
        } else {
            self.user_names.contains(w)
        }
    }

    pub fn toggle_word_name(&mut self, word: &str, lang: Lang, cx: &mut Context<Self>) {
        let w = word.trim();
        if w.is_empty() {
            return;
        }
        if self.is_word_name(w, lang) {
            if let Some(lw) = self.store.known.lang_words_mut(lang) {
                lw.names.retain(|x| x != w);
                let _ = self.store.known.save();
            } else {
                let (mut words, _) = hanstat::load_user_dict();
                words.retain(|x| x != w);
                let _ = hanstat::save_user_dict(&words);
                crate::views::vocab_modal::invalidate_user_dict_cache();
                self.user_names.remove(w);
            }
            self.auto_refresh_done_key = None;
            crate::reader_state::invalidate_word_mark_cache();
            self.trigger_library_recompute(cx);
            self.push_toast(format!("Removed “{w}” from names/terms"), cx);
        } else {
            self.force_word_name(w, lang, cx);
        }
    }

    pub fn force_word_name(&mut self, word: &str, lang: Lang, cx: &mut Context<Self>) {
        let w = word.trim();
        if w.is_empty() {
            return;
        }
        self.save_forced_name(lang, w);
        self.user_names.insert(w.to_owned());
        self.auto_refresh_done_key = None;
        crate::reader_state::invalidate_word_mark_cache();
        self.trigger_library_recompute(cx);
        self.push_toast(format!("Added “{w}” as a name/term"), cx);
    }

    pub fn hide_book_from_recent(&mut self, book_id: &str, cx: &mut Context<Self>) {
        rs::update_meta(|st| {
            st.hidden_recent.insert(book_id.to_owned());
        });
        let _ = rs::save();
        self.store.refresh_reading_summary();
        self.push_toast("Removed from Recently read", cx);
    }

    /// The open book's unknown words with their Library counts, frequency
    /// ranks and first paragraphs.
    pub fn export_book_study_list_tsv(&mut self, cx: &mut Context<Self>) {
        let Some(analysis) = self.full_analysis.clone() else {
            return;
        };
        let title = analysis.report.title.clone();
        let library = self.library_ids(analysis.report.lang);
        let known = self.store.known.clone();
        self.save_study_list_tsv(title.as_deref().unwrap_or("book"), cx, move || {
            let (text, count) = crate::stats_engine::study_list_tsv(&analysis, &library, &known);
            (text, count, None)
        });
    }

    /// The words to study before a book of the reading path, with the same
    /// columns as [`Self::export_book_study_list_tsv`].
    pub fn export_path_study_list_tsv(
        &mut self,
        step: crate::stats_engine::PlanStepRow,
        cx: &mut Context<Self>,
    ) {
        let Some(entry) = self.store.history.find(&step.book_id).cloned() else {
            return;
        };
        let lang = self.library_lang;
        let library = self.library_ids(lang);
        let kind = self.default_segmenter;
        let settings = self.store.settings.clone();
        let known = self.store.known.clone();
        let words = step.study_words;
        self.save_study_list_tsv(&step.title, cx, move || {
            let sources = hanstat::study_list::Sources::load(lang, &library);
            let (text, problem) = sources.library_tsv(&entry, kind, &settings, &known, &words);
            (text, words.len(), problem)
        });
    }

    fn library_ids(&self, lang: Lang) -> Vec<String> {
        let books = self.store.books.iter().filter(|b| b.lang == lang);
        books.map(|b| b.id.clone()).collect()
    }

    /// Ask where to save a study list, then make it in the background:
    /// `make` gives the text, its number of words and what is missing from it.
    fn save_study_list_tsv(
        &mut self,
        title: &str,
        cx: &mut Context<Self>,
        make: impl FnOnce() -> (String, usize, Option<String>) + Send + 'static,
    ) {
        let default_name = format!("{title}-study-list.tsv");
        cx.spawn(async move |this, cx| {
            let picked = rfd::AsyncFileDialog::new()
                .set_file_name(&default_name)
                .add_filter("TSV study list", &["tsv"])
                .save_file()
                .await;
            let Some(handle) = picked else {
                return;
            };
            let path = handle.path().to_path_buf();
            let _ = this.update(cx, |app, cx| {
                app.push_toast("Writing the study list…", cx);
            });
            let res = cx
                .background_executor()
                .spawn(async move {
                    let (text, count, problem) = make();
                    std::fs::write(&path, text).map(|()| (count, problem))
                })
                .await;
            let _ = this.update(cx, |app, cx| match res {
                Ok((count, None)) => app.push_toast(format!("Exported {count} words to TSV"), cx),
                Ok((count, Some(e))) => app.push_toast(
                    format!("Exported {count} words to TSV without paragraphs: {e}"),
                    cx,
                ),
                Err(e) => app.push_toast(format!("TSV export failed: {e}"), cx),
            });
        })
        .detach();
    }

    pub fn export_study_list_txt(
        &mut self,
        book_title: &str,
        words: &[String],
        cx: &mut Context<Self>,
    ) {
        let default_name = format!("{book_title}-study-list.txt");
        let count = words.len();
        let body = words.join("\n");
        cx.spawn(async move |this, cx| {
            let picked = rfd::AsyncFileDialog::new()
                .set_file_name(&default_name)
                .add_filter("Text file", &["txt"])
                .save_file()
                .await;
            let Some(handle) = picked else {
                return;
            };
            let path = handle.path().to_path_buf();
            let res = cx
                .background_executor()
                .spawn(async move { std::fs::write(&path, body) })
                .await;
            let _ = this.update(cx, |app, cx| match res {
                Ok(()) => app.push_toast(format!("Saved {count} study words"), cx),
                Err(e) => app.push_toast(format!("Save failed: {e}"), cx),
            });
        })
        .detach();
    }

    pub fn theme(&self) -> YeduTheme {
        YeduTheme::for_app(self.store.settings.theme, self.system_dark)
            .with_scale(self.store.settings.text_scale())
    }

    /// Count newly scrolled blocks in Continuous Scroll mode (never double-counting).
    pub fn sync_continuous_scroll_chars(&mut self, mark_activity: bool) {
        if self.reader_layout != ReaderLayoutMode::ContinuousScroll
            || self.reader_peek_return.is_some()
        {
            return;
        }
        let Some(((bid, ch_idx, _), list_state)) = &self.reader_scroll_list else {
            return;
        };
        let Some(open) = &self.store.open_book else {
            return;
        };
        if open.id != *bid || open.current_chapter != *ch_idx {
            return;
        }
        let Some(chapter) = open.chapters.get(*ch_idx) else {
            return;
        };
        let top_ix = list_state.logical_scroll_top().item_ix;
        // Item zero is the title. Only blocks above the visible one are complete.
        let block_end = top_ix.saturating_sub(1).min(chapter.blocks.len());
        let hw = *self
            .reader_timer
            .scroll_high_water
            .get(ch_idx)
            .unwrap_or(&0);
        let can_count = self.reader_timer.can_count_chars(self.reader_tts_playing);
        if mark_activity {
            self.reader_timer.note_activity();
        }
        if block_end > hw {
            if can_count {
                crate::reader_history::Capture {
                    timer: &self.reader_timer,
                    foreground: self.history_foreground == Some(true),
                    peek: self.reader_peek_return.is_some(),
                    book: &open.id,
                    lang: open.lang,
                    index: *ch_idx,
                }
                .scroll(chapter, block_end);
                let mut gained = 0u64;
                for blk in &chapter.blocks[hw..block_end] {
                    match blk {
                        crate::store::ChapterBlock::Heading {
                            text, uncounted, ..
                        } if !*uncounted => {
                            gained += crate::reader_state::count_counted_chars(text, open.lang);
                        }
                        crate::store::ChapterBlock::Paragraph {
                            para_idx,
                            uncounted,
                            ..
                        } if !*uncounted => {
                            if let Some(p) = chapter.paragraphs.get(*para_idx) {
                                gained += crate::reader_state::count_counted_chars(p, open.lang);
                            }
                        }
                        _ => {}
                    }
                }
                self.reader_timer.add_chars(gained);
            }
            self.reader_timer
                .scroll_high_water
                .insert(*ch_idx, block_end);
        }
    }

    /// Persist any incremental delta of the live reading session into `reading_stats`
    /// without resetting `reader_timer` (crash-safe, day-boundary accurate, and reversible on Discard).
    pub fn sync_live_reading_session(&mut self) {
        if !self.reader_timer.has_session_data() && self.reader_timer.flushed_by_day.is_empty() {
            return;
        }
        let Some(open) = &self.store.open_book else {
            return;
        };
        let cur = self.reader_timer.current_day_totals();
        let prev = self.reader_timer.flushed_totals;
        let d_read_secs = cur.read_secs - prev.read_secs;
        let d_read_chars = cur.read_chars as i64 - prev.read_chars as i64;
        let d_listen_secs = cur.listen_secs - prev.listen_secs;
        let d_listen_chars = cur.listen_chars as i64 - prev.listen_chars as i64;
        let d_audio_secs = cur.audio_secs - prev.audio_secs;
        let d_audio_chars = cur.audio_chars as i64 - prev.audio_chars as i64;

        if d_read_secs.abs() < 0.5
            && d_read_chars == 0
            && d_listen_secs.abs() < 0.5
            && d_listen_chars == 0
            && d_audio_secs.abs() < 0.05
            && d_audio_chars == 0
        {
            self.reader_timer.last_flush_at = Instant::now();
            return;
        }

        let book_id = open.id.clone();
        let title = open.title.clone();
        let book_lang = open.lang;
        let total_chars: u64 = open.book_total_chars();
        let now = crate::store::now_unix();
        let base_id = self.reader_timer.session_id.clone();
        let first_day = self.reader_timer.flushed_by_day.keys().next().copied();
        let start_prog = self.reader_timer.start_book_progress;
        let end_prog = self.current_open_book_progress();
        let timer_started_unix = self.reader_timer.started_unix;

        let apply_i64 = |v: u64, d: i64| -> u64 {
            if d >= 0 {
                v.saturating_add(d as u64)
            } else {
                v.saturating_sub((-d) as u64)
            }
        };

        let day = rs::edit(|st| {
            let day = rs::day_of(now, &st.settings);
            let sess_id = match first_day {
                None => base_id.clone(),
                Some(fd) if fd == day => base_id.clone(),
                Some(_) => format!("{base_id}-d{day}"),
            };
            let b = st.books.entry(book_id.clone()).or_default();
            if b.title.is_empty() {
                b.title = title;
            }
            b.lang = book_lang;
            if total_chars > 0 && b.han_total != total_chars {
                b.han_total = total_chars;
            }
            let d = b.days.entry(day).or_default();
            d.read_secs = (d.read_secs + d_read_secs).max(0.0);
            d.read_chars = apply_i64(d.read_chars, d_read_chars);
            d.listen_secs = (d.listen_secs + d_listen_secs).max(0.0);
            d.listen_chars = apply_i64(d.listen_chars, d_listen_chars);
            d.audio_secs = (d.audio_secs + d_audio_secs).max(0.0);
            d.audio_chars = apply_i64(d.audio_chars, d_audio_chars);

            if let Some(existing) = b
                .sessions
                .iter_mut()
                .find(|s| s.id.as_deref() == Some(sess_id.as_str()))
            {
                existing.end = existing.end.max(now);
                existing.totals.read_secs = (existing.totals.read_secs + d_read_secs).max(0.0);
                existing.totals.read_chars = apply_i64(existing.totals.read_chars, d_read_chars);
                existing.totals.listen_secs =
                    (existing.totals.listen_secs + d_listen_secs).max(0.0);
                existing.totals.listen_chars =
                    apply_i64(existing.totals.listen_chars, d_listen_chars);
                existing.totals.audio_secs = (existing.totals.audio_secs + d_audio_secs).max(0.0);
                existing.totals.audio_chars = apply_i64(existing.totals.audio_chars, d_audio_chars);
                if existing.start_progress.is_none() {
                    existing.start_progress = start_prog;
                }
                if end_prog.is_some() {
                    existing.end_progress = end_prog;
                }
                if existing.totals.is_empty() {
                    b.sessions
                        .retain(|s| s.id.as_deref() != Some(sess_id.as_str()));
                }
            } else {
                let start_span = (d_read_secs.max(0.0) + d_listen_secs.max(0.0)).round() as u64;
                let start = if first_day.is_none() {
                    timer_started_unix
                        .filter(|&ts| ts > 0 && ts <= now)
                        .unwrap_or_else(|| now.saturating_sub(start_span))
                } else {
                    now.saturating_sub(start_span)
                };
                if b.first_read.is_none() {
                    b.first_read = Some(start);
                }
                let totals = rs::Day {
                    read_secs: d_read_secs.max(0.0),
                    read_chars: d_read_chars.max(0) as u64,
                    listen_secs: d_listen_secs.max(0.0),
                    listen_chars: d_listen_chars.max(0) as u64,
                    audio_secs: d_audio_secs.max(0.0),
                    audio_chars: d_audio_chars.max(0) as u64,
                };
                if !totals.is_empty() {
                    b.sessions.push(rs::Session {
                        id: Some(sess_id),
                        start,
                        end: now,
                        totals,
                        start_progress: if first_day.is_none() {
                            start_prog
                        } else {
                            end_prog
                        },
                        end_progress: end_prog,
                    });
                }
            }
            day
        });

        let entry = self.reader_timer.flushed_by_day.entry(day).or_default();
        entry.read_secs = (entry.read_secs + d_read_secs).max(0.0);
        entry.read_chars = apply_i64(entry.read_chars, d_read_chars);
        entry.listen_secs = (entry.listen_secs + d_listen_secs).max(0.0);
        entry.listen_chars = apply_i64(entry.listen_chars, d_listen_chars);
        entry.audio_secs = (entry.audio_secs + d_audio_secs).max(0.0);
        entry.audio_chars = apply_i64(entry.audio_chars, d_audio_chars);
        self.reader_timer.flushed_totals = cur;
        self.reader_timer.session_flushed_book_id = Some(book_id.clone());
        self.reader_timer.last_flush_at = Instant::now();

        rs::book_changed(&book_id);
        let _ = rs::save();
        self.store.refresh_reading_summary();
    }

    pub fn discard_reading_session(&mut self, cx: &mut Context<Self>) {
        hanstat::progress_history::send(
            serde_json::json!({"op":"erase","session":self.reader_timer.session_id}),
        );
        if let Some(book_id) = self.reader_timer.session_flushed_book_id.take() {
            let base_id = self.reader_timer.session_id.clone();
            let prefix = format!("{base_id}-d");
            let flushed_by_day = std::mem::take(&mut self.reader_timer.flushed_by_day);
            rs::edit(|st| {
                if let Some(b) = st.books.get_mut(&book_id) {
                    b.sessions.retain(|s| {
                        let Some(id) = s.id.as_deref() else {
                            return true;
                        };
                        id != base_id && !id.starts_with(&prefix)
                    });
                    for (day, amt) in flushed_by_day {
                        if let Some(d) = b.days.get_mut(&day) {
                            d.read_secs = (d.read_secs - amt.read_secs).max(0.0);
                            d.read_chars = d.read_chars.saturating_sub(amt.read_chars);
                            d.listen_secs = (d.listen_secs - amt.listen_secs).max(0.0);
                            d.listen_chars = d.listen_chars.saturating_sub(amt.listen_chars);
                            d.audio_secs = (d.audio_secs - amt.audio_secs).max(0.0);
                            d.audio_chars = d.audio_chars.saturating_sub(amt.audio_chars);
                            if d.is_empty() {
                                b.days.remove(&day);
                            }
                        }
                    }
                }
            });
            rs::book_changed(&book_id);
            let _ = rs::save();
            self.store.refresh_reading_summary();
        }
        self.reader_timer.discard();
        self.push_toast("Session discarded", cx);
    }

    pub fn current_open_book_progress(&self) -> Option<f32> {
        let open = self.store.open_book.as_ref()?;
        let from_place = rs::with(|st| st.places.get(&open.id).and_then(|p| p.progress));
        from_place.or_else(|| {
            self.store
                .books
                .iter()
                .find(|r| r.id == open.id)
                .map(|r| r.progress)
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn build_session_summary_dialog(
        &self,
        book_id: String,
        book_title: String,
        lang: hanstat_reading_core::lang::Lang,
        is_past_session: bool,
        can_resume_reader: bool,
        start_unix: u64,
        end_unix: u64,
        segment_count: u32,
        totals: hanstat_reading_core::stats::SessionTotals,
        book_total_chars: u64,
        book_progress_start: Option<f32>,
        book_progress_end: f32,
    ) -> SessionSummaryDialogData {
        let (goal_listening, speed_audio, day_start_hour) = rs::with(|st| {
            (
                st.settings.goal_listening,
                st.settings.speed_audio,
                st.settings.day_start_hour,
            )
        });
        let today = rs::local_day(crate::store::now_unix() as f64, day_start_hour);
        let avg_speed_cpm = rs::measured_now_of(lang);
        let effective_cpm = self.store.settings.effective_cpm_of(lang, avg_speed_cpm);
        let session_cpm = hanstat_reading_core::stats::session_speed_cpm(&totals, speed_audio);
        let speed_for_est = session_cpm.unwrap_or(effective_cpm).max(30.0);
        let clamped_end = book_progress_end.clamp(0.0, 1.0);
        let est_remaining_secs = if book_total_chars > 0 && clamped_end < 0.995 {
            let rem_chars = book_total_chars as f64 * (1.0 - f64::from(clamped_end));
            Some((rem_chars / speed_for_est) * 60.0)
        } else {
            None
        };

        let (
            day_total_secs,
            day_total_chars,
            day_goal,
            day_goal_met,
            streak_current,
            streak_longest,
        ) = if is_past_session {
            let ref_ts = end_unix.max(start_unix);
            let session_day = if ref_ts > 0 {
                rs::local_day(ref_ts as f64, day_start_hour)
            } else {
                today
            };
            let (d_totals, goal, met) = rs::day_snapshot(session_day, lang);
            let eff = rs::goal_day(&d_totals, goal_listening);
            (eff.read_secs, eff.read_chars, goal, met, 0, 0)
        } else {
            let summary = rs::with(|st| st.summary_for(today, Some(lang)));
            let today_day = summary.days.get(&today).copied().unwrap_or_default();
            let eff = summary.goal_day(&today_day);
            let met = summary.goal.is_some_and(|g| g.met(&eff));
            (
                eff.read_secs,
                eff.read_chars,
                summary.goal,
                met,
                summary.read_streak.0,
                summary.read_streak.1,
            )
        };

        SessionSummaryDialogData {
            book_id,
            book_title,
            lang,
            is_past_session,
            can_resume_reader,
            start_unix,
            end_unix: end_unix.max(start_unix),
            segment_count: segment_count.max(1),
            totals,
            goal_listening,
            speed_audio,
            avg_speed_cpm,
            book_total_chars,
            book_progress_start,
            book_progress_end: clamped_end,
            est_remaining_secs,
            day_total_secs,
            day_total_chars,
            day_goal,
            day_goal_met,
            streak_current,
            streak_longest,
        }
    }

    /// Finalize the active reading session, flush to disk, reset the timer, and optionally
    /// open the Reading Session Summary modal if the session exceeded 5 minutes and the setting is on.
    /// Returns `true` if a summary popup was opened.
    pub fn finish_reading_session(
        &mut self,
        keep_paused: bool,
        allow_popup: bool,
        can_resume_reader: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        // Always persist the exact reading place first (even if the user read
        // for < 5 seconds or had the reading timer paused!).
        self.save_reading_position();
        for sentence in self.tts.drain_completed_sentences() {
            self.record_audio(sentence);
        }
        if self.reader_layout == ReaderLayoutMode::ContinuousScroll {
            self.sync_continuous_scroll_chars(false);
        }

        let now = crate::store::now_unix();
        let cur = self.reader_timer.current_day_totals();
        let totals = hanstat_reading_core::stats::SessionTotals {
            read_secs: cur.read_secs,
            read_chars: cur.read_chars,
            listen_secs: cur.listen_secs,
            listen_chars: cur.listen_chars,
            audio_secs: cur.audio_secs,
            audio_chars: cur.audio_chars,
        };
        let span_secs = (cur.read_secs.max(0.0) + cur.listen_secs.max(0.0)).round() as u64;
        let start_unix = self
            .reader_timer
            .started_unix
            .filter(|&ts| ts > 0 && ts <= now)
            .unwrap_or_else(|| now.saturating_sub(span_secs));
        let start_prog = self.reader_timer.start_book_progress;
        let end_prog = self.current_open_book_progress().unwrap_or(0.0);
        let open_meta = self.store.open_book.as_ref().map(|b| {
            let analysis_total = self
                .full_analysis
                .as_ref()
                .filter(|a| a.id == b.id)
                .map(|a| {
                    if b.lang.spec().count_unit == hanstat_reading_core::lang::CountUnit::Words {
                        a.report.words_total
                    } else {
                        a.report.han_total
                    }
                })
                .unwrap_or(0);
            let total_chars = b.book_total_chars().max(analysis_total);
            (b.id.clone(), b.title.clone(), b.lang, total_chars)
        });

        let worthy = self.reader_timer.active_secs >= 5.0
            || self.reader_timer.chars_read > 0
            || self.reader_timer.listen_secs >= 5.0
            || self.reader_timer.listen_chars > 0
            || self.reader_timer.audio_chars > 0
            || !self.reader_timer.flushed_by_day.is_empty();
        if worthy {
            self.sync_live_reading_session();
        } else if self.store.open_book.is_some() {
            self.store.refresh_reading_summary();
        }

        if worthy && let Some(meta) = &open_meta {
            crate::views::progress::vocabulary::check_achievements(self, meta.2, cx)
        }
        if keep_paused {
            self.reader_timer.reset_paused();
        } else {
            self.reader_timer.reset();
        }

        if allow_popup && let Some((book_id, book_title, lang, book_total_chars)) = open_meta {
            let (popup_on, goal_listening) = rs::with(|st| {
                (
                    st.settings.session_summary_popup,
                    st.settings.goal_listening,
                )
            });
            if popup_on
                && hanstat_reading_core::stats::should_show_session_summary(&totals, goal_listening)
            {
                let data = self.build_session_summary_dialog(
                    book_id,
                    book_title,
                    lang,
                    false,
                    can_resume_reader,
                    start_unix,
                    now,
                    1,
                    totals,
                    book_total_chars,
                    start_prog,
                    end_prog,
                );
                self.session_summary_dialog = Some(data);
                self.push_modal(ActiveModal::SessionSummary);
                cx.notify();
                return true;
            }
        }
        false
    }

    fn record_audio(
        &mut self,
        (chars, seconds, para, start, text): crate::tts_engine::CompletedSentence,
    ) {
        if let Some(open) = &self.store.open_book {
            crate::reader_history::Capture {
                timer: &self.reader_timer,
                foreground: self.history_foreground == Some(true),
                peek: self.reader_peek_return.is_some(),
                book: &open.id,
                lang: open.lang,
                index: open.current_chapter,
            }
            .completed(para, start, &text, seconds);
        }
        self.reader_timer.record_tts_sentence(chars, seconds);
    }

    pub fn flush_reading_session(&mut self) {
        // Always persist the exact reading place first (even if the user read
        // for < 5 seconds or had the reading timer paused!).
        self.save_reading_position();
        for sentence in self.tts.drain_completed_sentences() {
            self.record_audio(sentence);
        }
        if self.reader_layout == ReaderLayoutMode::ContinuousScroll {
            self.sync_continuous_scroll_chars(false);
        }

        let worthy = self.reader_timer.active_secs >= 5.0
            || self.reader_timer.chars_read > 0
            || self.reader_timer.listen_secs >= 5.0
            || self.reader_timer.listen_chars > 0
            || self.reader_timer.audio_chars > 0
            || !self.reader_timer.flushed_by_day.is_empty();
        if worthy {
            self.sync_live_reading_session();
        } else if self.store.open_book.is_some() {
            self.store.refresh_reading_summary();
        }
        self.reader_timer.reset();
    }

    /// Start or stop reading session tracking in the reader (toolbar toggle, Stats popover, or `P`).
    /// Stopping ends & resets the session and shows the summary popup if > 5 min.
    pub fn toggle_reader_tracking(&mut self, cx: &mut Context<Self>) {
        if self.reader_timer.idle_paused && !self.reader_timer.paused {
            self.reader_timer.note_activity();
            self.push_toast("Reading timer running", cx);
            cx.notify();
            return;
        }
        if !self.reader_timer.paused {
            self.reader_stats_open = false;
            let had_data = self.reader_timer.has_session_data()
                || !self.reader_timer.flushed_by_day.is_empty();
            let opened = self.finish_reading_session(true, true, true, cx);
            if had_data
                && self.dropbox_config.auto_sync
                && is_dropbox_connected()
                && !self.dropbox_syncing
            {
                self.dropbox_startup_done = true;
                self.dropbox_last_auto_sync = Instant::now();
                self.sync_dropbox_internal(false, cx);
            }
            if !opened {
                self.push_toast("Reading timer stopped (P to start)", cx);
            }
        } else {
            self.reader_timer.paused = false;
            let prog = self.current_open_book_progress();
            self.reader_timer
                .ensure_started(crate::store::now_unix(), prog);
            self.reader_timer.note_activity();
            self.push_toast("Reading timer running", cx);
        }
        cx.notify();
    }

    pub fn resume_reader_tracking_from_summary(&mut self, cx: &mut Context<Self>) {
        self.close_active_modal(None, cx);
        if self.route == Route::Reader && self.reader_timer.paused {
            self.reader_timer.paused = false;
            let prog = self.current_open_book_progress();
            self.reader_timer
                .ensure_started(crate::store::now_unix(), prog);
            self.reader_timer.note_activity();
        }
        cx.notify();
    }

    #[allow(clippy::too_many_arguments)]
    pub fn open_past_session_summary(
        &mut self,
        book_id: String,
        book_title: String,
        book_lang: hanstat_reading_core::lang::Lang,
        book_total_chars: u64,
        merged: hanstat_reading_core::stats::MergedBookSession,
        cx: &mut Context<Self>,
    ) {
        let cur_prog = rs::with(|st| {
            let place_p = st.places.get(&book_id).and_then(|p| p.progress);
            let finished = st.books.get(&book_id).is_some_and(|b| b.finished.is_some());
            let read_and_listen = st
                .books
                .get(&book_id)
                .map(|b| {
                    let t = b.totals();
                    t.read_chars.saturating_add(t.listen_chars)
                })
                .unwrap_or(0);
            crate::store::compute_book_progress(
                finished,
                place_p,
                read_and_listen,
                book_total_chars,
            )
        });
        let end_prog = merged.end_progress.unwrap_or(cur_prog);
        let data = self.build_session_summary_dialog(
            book_id,
            book_title,
            book_lang,
            true,
            false,
            merged.start_secs,
            merged.end_secs,
            merged.segment_count,
            merged.totals,
            book_total_chars,
            merged.start_progress,
            end_prog,
        );
        self.session_summary_dialog = Some(data);
        self.push_modal(ActiveModal::SessionSummary);
        cx.notify();
    }

    pub fn save_popup_word(&mut self, level: usize, gi: usize, cx: &mut Context<Self>) {
        let Some(source) = self.popup_source() else {
            return;
        };
        let Some(lookup) = (if level == 0 {
            self.active_lookup.as_ref()
        } else {
            self.popup_children.get(level - 1)
        }) else {
            return;
        };
        let Some(group) = lookup.groups.get(gi) else {
            return;
        };
        let word = &group.book_word;
        if self.saving_words.contains(word) {
            return;
        }
        if self.saved_words.contains(word) {
            let w = word.clone();
            let w_bg = w.clone();
            self.saving_words.insert(w.clone());
            self.notify_dict_popup(cx);
            cx.spawn(async move |this, cx| {
                let res = cx
                    .background_executor()
                    .spawn(async move { crate::saved_words::delete_word(&w_bg) })
                    .await;
                let _ = this.update(cx, |app, cx| {
                    app.saving_words.remove(&w);
                    match res {
                        Ok(_) => {
                            app.saved_words.remove(&w);
                            app.notify_dict_popup(cx);
                            app.push_toast(format!("Removed “{w}” from saved words"), cx);
                        }
                        Err(e) => {
                            app.notify_dict_popup(cx);
                            app.push_toast(format!("Could not remove “{w}”: {e}"), cx);
                        }
                    }
                });
            })
            .detach();
            return;
        }
        let Some(fields) = crate::saved_words::capture(self, group) else {
            self.push_toast("Could not locate the sentence in this book", cx);
            return;
        };
        let word = word.clone();
        let group = group.clone();
        let book_id = source.id;
        self.saving_words.insert(word.clone());
        self.notify_dict_popup(cx);
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { crate::saved_words::save(&book_id, group, fields) })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.saving_words.remove(&word);
                let message = match result {
                    Ok(inserted) => {
                        app.saved_words.insert(word.clone());
                        if inserted {
                            format!("Saved “{word}” to this book")
                        } else {
                            format!("“{word}” is already in the master word list")
                        }
                    }
                    Err(e) => format!("Could not save “{word}”: {e}"),
                };
                app.notify_dict_popup(cx);
                app.push_toast(message, cx);
            });
        })
        .detach();
    }

    pub fn invalidate_popup_anki_cache(&mut self) {
        self.popup_anki_dups.clear();
        self.popup_anki_checked.clear();
        self.popup_anki_dup_seq = self.popup_anki_dup_seq.wrapping_add(1);
    }

    /// Resolve the popup Add-to-Anki button state for `word` (`g.book_word` / `g.headword`).
    pub fn popup_anki_state(&self, word: &str, headword: &str, lang: Lang) -> PopupAnkiState {
        let key_word = if !headword.is_empty() { headword } else { word };
        let key = (lang, key_word.to_owned());
        if self.popup_anki_adding.contains(&key) {
            return PopupAnkiState::Adding;
        }
        if self.popup_anki_added.contains(&key) {
            return PopupAnkiState::Added;
        }
        if self.popup_anki_dups.contains(&key) {
            return PopupAnkiState::Duplicate;
        }
        let profile = self.dict_engine.config.anki.profile(lang);
        if profile.duplicate_scope == hanstat::anki_connect::DuplicateScope::Collection
            && !self.popup_anki_checked.contains(&key)
        {
            let knowledge = self.knowledge_of(lang);
            let in_local_anki = knowledge.is_some_and(|k| {
                let is_card = |s: hanstat::anki::Status| {
                    matches!(
                        s,
                        hanstat::anki::Status::New
                            | hanstat::anki::Status::Learning
                            | hanstat::anki::Status::Young
                            | hanstat::anki::Status::Mature
                    )
                };
                is_card(k.word(word)) || (headword != word && is_card(k.word(headword)))
            });
            if in_local_anki {
                return PopupAnkiState::Duplicate;
            }
        }
        PopupAnkiState::CanAdd
    }

    /// Open the interactive Anki Card Preview modal with editable expanded fields
    /// and a live AnkiConnect duplicate check.
    pub fn open_anki_card_preview(
        &mut self,
        data: AnkiCardData,
        chapter_idx: Option<usize>,
        para_idx: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        let lang = data.lang;
        let profile = self.dict_engine.config.anki.profile(lang).clone();
        let expanded = crate::dict_popup::preview_anki_fields(&profile, &data);
        let first_val = expanded.first().map(|(_, v)| v.clone()).unwrap_or_default();
        let fields: Vec<(String, Entity<TextInput>)> = expanded
            .into_iter()
            .enumerate()
            .map(|(fi, (fname, fval))| {
                let parent = cx.entity().downgrade();
                let inp = cx.new(|cx| {
                    let mut t =
                        TextInput::new("Empty field…", None, cx).on_change(move |_, _, cx| {
                            let _ = parent.update(cx, |app, cx| {
                                if fi == 0 {
                                    app.check_preview_duplicate(cx);
                                }
                                cx.notify();
                            });
                        });
                    t.set_value(fval);
                    t
                });
                (fname, inp)
            })
            .collect();
        let init_tags = if profile.tags.trim().is_empty() {
            "yedu".to_owned()
        } else {
            profile.tags.clone()
        };
        let tags_input = cx.new(|cx| {
            let mut t = TextInput::new("yedu", None, cx);
            t.set_value(init_tags);
            t
        });
        let headword = data.headword.clone();
        let book_word = data.book_word.clone();
        self.anki_card_preview = Some(AnkiCardPreviewState {
            lang,
            deck: profile.deck.clone(),
            model: profile.model.clone(),
            headword,
            book_word,
            data,
            chapter_idx,
            para_idx,
            fields,
            tags_input,
            show_empty: false,
            duplicate_status: None,
            force_add: profile.allow_duplicates,
            submitting: false,
            error: None,
        });
        self.active_modal = Some(ActiveModal::AnkiCardPreview);
        cx.notify();
        if !first_val.trim().is_empty() {
            self.check_preview_duplicate(cx);
        }
    }

    pub fn check_preview_duplicate(&mut self, cx: &mut Context<Self>) {
        let Some(prev) = self.anki_card_preview.as_mut() else {
            return;
        };
        prev.duplicate_status = None;
        let lang = prev.lang;
        let first_val = prev
            .fields
            .first()
            .map(|(_, ent)| ent.read(cx).value.clone())
            .unwrap_or_default();
        let cfg = self.dict_engine.config.anki.clone();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    crate::dict_popup::check_single_duplicate_blocking(&cfg, lang, &first_val)
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                if let Some(p) = app.anki_card_preview.as_mut() {
                    if let Ok(is_dup) = res {
                        p.duplicate_status = Some(is_dup);
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn submit_anki_card_preview(&mut self, cx: &mut Context<Self>) {
        let Some(prev) = self.anki_card_preview.as_mut() else {
            return;
        };
        if prev.submitting {
            return;
        }
        prev.submitting = true;
        prev.error = None;
        let data = prev.data.clone();
        let lang = prev.lang;
        let chapter_idx = prev.chapter_idx;
        let para_idx = prev.para_idx;
        let force_dup = prev.force_add;
        let edited_fields: Vec<(String, String)> = prev
            .fields
            .iter()
            .map(|(n, ent)| (n.clone(), ent.read(cx).value.clone()))
            .collect();
        let tags = prev.tags_input.read(cx).value.clone();
        let cfg = self.dict_engine.config.anki.clone();
        let key_word = if !data.headword.is_empty() {
            data.headword.clone()
        } else {
            data.book_word.clone()
        };
        let key = (lang, key_word.clone());
        // Nothing is read aloud in a comic.
        let spoken = self.store.open_book.as_ref();
        let spoken = spoken.filter(|_| self.comic_shown().is_none());
        let audio_ctx = spoken.map(|open| {
            let ch_idx = chapter_idx
                .unwrap_or(open.current_chapter)
                .min(open.chapters.len().saturating_sub(1));
            let ch = open.chapters.get(ch_idx);
            let chapter_paragraphs = ch
                .map(|c| c.speakable_paragraphs(open.lang))
                .unwrap_or_default();
            let native = ch.map(|c| crate::tts_engine::NativeAudioCtx {
                book_path: open.path.clone(),
                epub: open.epub.clone(),
                spine_idx: c.spine_idx,
                spine_href: c.spine_href.clone(),
            });
            let traditional = open.lang.is_zh()
                && self.tts.config.active_slot == crate::tts_engine::VoiceLangSlot::Traditional;
            crate::tts_engine::CardAudioContext {
                book_id: open.id.clone(),
                chapter_idx: ch_idx,
                para_idx: para_idx.unwrap_or(0),
                sentence_byte_range: data.cloze.sentence_byte_range.clone(),
                chapter_paragraphs,
                traditional,
                lang,
                native,
                tts_config: self.tts.config.clone(),
            }
        });
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    crate::dict_popup::add_edited_fields_to_anki_blocking(
                        &cfg,
                        &data,
                        edited_fields,
                        &tags,
                        audio_ctx.as_ref(),
                        force_dup,
                    )
                })
                .await;
            let _ = this.update(cx, |app, cx| match res {
                Ok(msg) => {
                    app.popup_anki_added.insert(key.clone());
                    app.popup_anki_dups.insert(key.clone());
                    app.popup_anki_checked.insert(key);
                    app.anki_card_preview = None;
                    if app.active_modal == Some(ActiveModal::AnkiCardPreview) {
                        app.active_modal = None;
                    }
                    app.notify_dict_popup(cx);
                    app.push_toast(msg, cx);
                }
                Err(e) => {
                    if let Some(p) = app.anki_card_preview.as_mut() {
                        p.submitting = false;
                        p.error = Some(e.clone());
                        if e.to_ascii_lowercase().contains("duplicate") {
                            p.duplicate_status = Some(true);
                        }
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn clear_anki_cache(&mut self, cx: &mut Context<Self>) {
        self.anki_info = None;
        self.anki_error = None;
        self.reader_knowledge = PerLang::default();
        self.popup_anki_dups.clear();
        self.popup_anki_checked.clear();
        crate::views::vocab_modal::invalidate_anki_view_cache();
        crate::reader_state::invalidate_word_mark_cache();
        self.trigger_library_recompute(cx);
        self.push_toast("Cleared Anki cache and refreshed vocabulary", cx);
    }

    pub fn reset_anki_profile_templates(&mut self, lang: Lang, cx: &mut Context<Self>) {
        let prof = self.dict_engine.config.anki.profile_mut(lang);
        for (i, (fname, tpl)) in prof.fields.iter_mut().enumerate() {
            *tpl = hanstat_reading_core::anki_template::default_field_template(fname, i == 0)
                .to_owned();
        }
        let updated: Vec<String> = prof.fields.iter().map(|(_, t)| t.clone()).collect();
        self.dict_engine.save_config();
        for (ent, val) in self.anki_field_inputs.iter().zip(updated) {
            ent.1.update(cx, |inp, cx| {
                inp.set_value(val);
                cx.notify();
            });
        }
        self.push_toast("Reset field templates to defaults", cx);
    }

    pub fn anki_connect_add_lookup(
        &mut self,
        data: AnkiCardData,
        chapter_idx: Option<usize>,
        para_idx: Option<usize>,
        force_duplicate: bool,
        cx: &mut Context<Self>,
    ) {
        let key_word = if !data.headword.is_empty() {
            data.headword.clone()
        } else {
            data.book_word.clone()
        };
        let lang = data.lang;
        let key = (lang, key_word.clone());
        if self.popup_anki_adding.contains(&key) {
            return;
        }
        // Nothing is read aloud in a comic.
        let spoken = self.store.open_book.as_ref();
        let spoken = spoken.filter(|_| self.comic_shown().is_none());
        let audio_ctx = spoken.map(|open| {
            let ch_idx = chapter_idx
                .unwrap_or(open.current_chapter)
                .min(open.chapters.len().saturating_sub(1));
            let ch = open.chapters.get(ch_idx);
            let chapter_paragraphs = ch
                .map(|c| c.speakable_paragraphs(open.lang))
                .unwrap_or_default();
            let native = ch.map(|c| crate::tts_engine::NativeAudioCtx {
                book_path: open.path.clone(),
                epub: open.epub.clone(),
                spine_idx: c.spine_idx,
                spine_href: c.spine_href.clone(),
            });
            let traditional = open.lang.is_zh()
                && self.tts.config.active_slot == crate::tts_engine::VoiceLangSlot::Traditional;
            crate::tts_engine::CardAudioContext {
                book_id: open.id.clone(),
                chapter_idx: ch_idx,
                para_idx: para_idx.unwrap_or(0),
                sentence_byte_range: data.cloze.sentence_byte_range.clone(),
                chapter_paragraphs,
                traditional,
                lang,
                native,
                tts_config: self.tts.config.clone(),
            }
        });

        self.popup_anki_adding.insert(key.clone());
        self.notify_dict_popup(cx);
        self.push_toast(format!("Sending “{key_word}” to Anki…"), cx);
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(
                    async move { add_to_anki_blocking(&data, audio_ctx.as_ref(), force_duplicate) },
                )
                .await;
            let _ = this.update(cx, |app, cx| {
                app.popup_anki_adding.remove(&key);
                match res {
                    Ok(msg) => {
                        app.popup_anki_added.insert(key.clone());
                        app.popup_anki_dups.insert(key.clone());
                        app.popup_anki_checked.insert(key);
                        app.notify_dict_popup(cx);
                        app.push_toast(msg, cx);
                    }
                    Err(e) => {
                        if e.to_ascii_lowercase().contains("duplicate") {
                            app.popup_anki_dups.insert(key.clone());
                            app.popup_anki_checked.insert(key);
                        }
                        app.notify_dict_popup(cx);
                        app.push_toast(format!("AnkiConnect: {e}"), cx);
                    }
                }
            });
        })
        .detach();
    }

    pub fn check_lookup_duplicates(
        &mut self,
        items: Vec<AnkiCardData>,
        lang: Lang,
        cx: &mut Context<Self>,
    ) {
        let anki = &self.dict_engine.config.anki;
        if !anki.enabled || !anki.profile(lang).configured() || items.is_empty() {
            return;
        }
        let unchecked: Vec<AnkiCardData> = items
            .into_iter()
            .filter(|item| {
                let w = if !item.headword.is_empty() {
                    &item.headword
                } else {
                    &item.book_word
                };
                !self.popup_anki_checked.contains(&(lang, w.clone()))
            })
            .collect();
        if unchecked.is_empty() {
            return;
        }
        self.popup_anki_dup_seq = self.popup_anki_dup_seq.wrapping_add(1);
        let seq = self.popup_anki_dup_seq;
        let anki_cfg = self.dict_engine.config.anki.clone();

        cx.spawn(async move |this, cx| {
            // Debounce 120ms so sweeping rapidly across words doesn't flood AnkiConnect with HTTP calls.
            cx.background_executor()
                .timer(Duration::from_millis(120))
                .await;
            let still_current = this
                .read_with(cx, |app, _| app.popup_anki_dup_seq == seq)
                .unwrap_or(false);
            if !still_current {
                return;
            }
            let items_for_check = unchecked.clone();
            let res =
                cx.background_executor()
                    .spawn(async move {
                        check_anki_duplicates_blocking(&anki_cfg, &items_for_check, lang)
                    })
                    .await;
            let _ = this.update(cx, |app, cx| {
                // Only cache checked words when AnkiConnect actually answered; if Anki
                // isn't running yet, leave unchecked so we retry once Anki opens.
                if let Ok(dups) = res {
                    for item in unchecked {
                        let w = if !item.headword.is_empty() {
                            item.headword
                        } else {
                            item.book_word
                        };
                        app.popup_anki_checked.insert((lang, w));
                    }
                    for d in dups {
                        app.popup_anki_dups.insert((lang, d));
                    }
                    app.notify_dict_popup(cx);
                }
            });
        })
        .detach();
    }

    pub fn open_anki_gui_browse(&mut self, word: String, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { gui_browse_word_blocking(&word) })
                .await;
            let _ = this.update(cx, |app, cx| match res {
                Ok(()) => app.push_toast("Opened in Anki browser", cx),
                Err(e) => app.push_toast(format!("AnkiConnect: {e}"), cx),
            });
        })
        .detach();
    }

    fn reset_anki_connection(&mut self) {
        self.anki_schema = AnkiSchema::Empty;
        self.anki_pending_model = PerLang::default();
    }

    pub fn fetch_anki_connect_lists(&mut self, cx: &mut Context<Self>) {
        if matches!(self.anki_schema, AnkiSchema::Loading) {
            return;
        }
        let url = self.dict_engine.config.anki.url.clone();
        let key = self.dict_engine.config.anki.key.clone();
        self.anki_schema = AnkiSchema::Loading;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let (res, url, key) = cx
                .background_executor()
                .spawn(async move { (fetch_anki_connect_schema(&url, &key), url, key) })
                .await;
            let _ = this.update(cx, |app, cx| {
                let cfg = &app.dict_engine.config.anki;
                if cfg.url != url || cfg.key != key {
                    return;
                }
                app.anki_schema = match res {
                    Ok((decks, models)) => AnkiSchema::Ready { decks, models },
                    Err(e) => AnkiSchema::Failed(e),
                };
                if let Some(picker) = &mut app.anki_picker {
                    picker.refresh(&app.anki_schema, cfg.profile(app.anki_card_lang), cx);
                } else {
                    match &app.anki_schema {
                        AnkiSchema::Ready { decks, models } => app.push_toast(
                            format!(
                                "Loaded {} decks and {} note types",
                                decks.len(),
                                models.len()
                            ),
                            cx,
                        ),
                        AnkiSchema::Failed(e) => app.push_toast(format!("AnkiConnect: {e}"), cx),
                        _ => {}
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn sync_anki_card_inputs(&mut self, cx: &mut Context<Self>) {
        let lang = self.anki_card_lang;
        let prof = self.dict_engine.config.anki.profile(lang).clone();
        self.anki_tags_input
            .update(cx, |i, _| i.value = prof.tags.clone());
        let url = self.dict_engine.config.anki.url.clone();
        let key = self.dict_engine.config.anki.key.clone();
        self.anki_url_input.update(cx, |i, _| i.value = url);
        self.anki_key_input.update(cx, |i, _| i.value = key);
        self.anki_marker_picker_idx = None;

        let mut inputs = Vec::with_capacity(prof.fields.len());
        for (idx, (fname, tpl)) in prof.fields.into_iter().enumerate() {
            let parent = cx.entity().downgrade();
            let ent = cx.new(|cx| {
                let mut t = TextInput::new("Type handlebars template or click +…", None, cx)
                    .on_change(move |v, _, cx| {
                        let s = v.to_owned();
                        let _ = parent.update(cx, |app, cx| {
                            let lang = app.anki_card_lang;
                            if let Some((_, val)) = app
                                .dict_engine
                                .config
                                .anki
                                .profile_mut(lang)
                                .fields
                                .get_mut(idx)
                            {
                                *val = s;
                                app.dict_engine.save_config();
                                app.invalidate_popup_anki_cache();
                                cx.notify();
                            }
                        });
                    });
                t.value = tpl;
                t
            });
            inputs.push((fname, ent));
        }
        self.anki_field_inputs = inputs;
    }

    pub fn insert_anki_marker_into_field(
        &mut self,
        field_idx: usize,
        marker: &str,
        cx: &mut Context<Self>,
    ) {
        let lang = self.anki_card_lang;
        if let Some((_, val)) = self
            .dict_engine
            .config
            .anki
            .profile_mut(lang)
            .fields
            .get_mut(field_idx)
        {
            val.push_str(marker);
            let updated = val.clone();
            if let Some((_, ent)) = self.anki_field_inputs.get(field_idx) {
                ent.update(cx, |i, cx| {
                    i.set_value(updated);
                    cx.notify();
                });
            }
            self.dict_engine.save_config();
        }
        self.anki_marker_picker_idx = None;
        cx.notify();
    }

    pub fn select_anki_card_model(&mut self, model: String, cx: &mut Context<Self>) {
        let lang = self.anki_card_lang;
        let url = self.dict_engine.config.anki.url.clone();
        let key = self.dict_engine.config.anki.key.clone();
        // Keep the previous note type and its mappings together until the new fields arrive.
        self.anki_pending_model[lang] = Some(model.clone());
        cx.notify();
        cx.spawn(async move |this, cx| {
            let (res, model) = cx
                .background_executor()
                .spawn(async move { (fetch_anki_model_fields(&url, &key, &model), model) })
                .await;
            let _ = this.update(cx, |app, cx| {
                let pending = &mut app.anki_pending_model[lang];
                if pending.as_ref() != Some(&model) {
                    return;
                }
                *pending = None;
                let fields = match res {
                    Ok(fields) => fields,
                    Err(e) => return app.push_toast(format!("AnkiConnect: {e}"), cx),
                };
                let prof = app.dict_engine.config.anki.profile_mut(lang);
                prof.model = model;
                let existing: std::collections::HashMap<String, String> =
                    prof.fields.iter().cloned().collect();
                prof.fields = fields
                    .into_iter()
                    .enumerate()
                    .map(|(i, f)| {
                        let tpl = existing.get(&f).cloned().unwrap_or_else(|| {
                            crate::dict_popup::default_anki_field_template(&f, i == 0).to_owned()
                        });
                        (f, tpl)
                    })
                    .collect();
                app.dict_engine.save_config();
                app.invalidate_popup_anki_cache();
                if lang == app.anki_card_lang {
                    app.sync_anki_card_inputs(cx);
                    app.anki_fields_open = true;
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn notify_dict_popup(&self, cx: &mut Context<Self>) {
        self.dict_popup_view.update(cx, |_, cx| cx.notify());
    }

    fn finish_history_lookup(&mut self) {
        if let Some((started, word, lang, book, session, id)) = self.history_lookup.take() {
            let duration = started.elapsed().as_millis().min(u32::MAX as u128) as u32;
            hanstat::progress_history::event(
                "close",
                lang.tag(),
                &word,
                &book,
                &session,
                serde_json::json!({"occurrence":id,"duration":duration}),
            );
        }
    }

    pub fn close_all_popups(&mut self) -> bool {
        self.finish_history_lookup();
        let had = self.active_lookup.take().is_some() || !self.popup_children.is_empty();
        self.popup_children.clear();
        self.popup_select = Default::default();
        self.popup_placed = None;
        self.popup_open_folds.clear();
        self.popup_show_all_groups = false;
        self.popup_hover_levels = 0;
        self.popup_auto_hide_armed = false;
        self.popup_auto_hide_seq = self.popup_auto_hide_seq.wrapping_add(1);
        self.popup_scan_seq = self.popup_scan_seq.wrapping_add(1);
        self.popup_dwell_seq = self.popup_dwell_seq.wrapping_add(1);
        self.popup_lookup_seq = self.popup_lookup_seq.wrapping_add(1);
        self.popup_lookup_latest
            .store(self.popup_lookup_seq, std::sync::atomic::Ordering::Release);
        self.popup_child_lookup_seq = self.popup_child_lookup_seq.wrapping_add(1);
        self.popup_child_lookup_latest.store(
            self.popup_child_lookup_seq,
            std::sync::atomic::Ordering::Release,
        );
        if had {
            self.tts.set_popup_pause(false);
        }
        had
    }

    /// Record that the pointer is currently over a text character in the Reader,
    /// cancelling any pending auto-hide countdown.
    pub fn note_pointer_on_text(&mut self, pos: gpui::Point<gpui::Pixels>) {
        self.popup_last_text_pos = Some(pos);
        if self.popup_auto_hide_armed {
            self.popup_auto_hide_armed = false;
            self.popup_auto_hide_seq = self.popup_auto_hide_seq.wrapping_add(1);
        }
    }

    /// Whether the pointer is over any open popup level. Bits of levels that have
    /// closed since are ignored.
    pub fn popup_hovered(&self) -> bool {
        if self.active_lookup.is_none() {
            return false;
        }
        let open = 1 + self.popup_children.len().min(2);
        self.popup_hover_levels & ((1u8 << open) - 1) != 0
    }

    /// Track pointer enter/leave on popup `level` for auto-hide and scanning.
    pub fn set_popup_hovered(&mut self, level: usize, hovered: bool, cx: &mut Context<Self>) {
        let bit = 1u8 << level.min(7);
        if hovered {
            self.popup_hover_levels |= bit;
        } else {
            self.popup_hover_levels &= !bit;
        }
        if self.popup_hovered() {
            if self.popup_auto_hide_armed {
                self.popup_auto_hide_armed = false;
                self.popup_auto_hide_seq = self.popup_auto_hide_seq.wrapping_add(1);
            }
            // A word passed over on the way into the popup must not replace it
            // once the scan delay runs out.
            self.popup_scan_seq = self.popup_scan_seq.wrapping_add(1);
        } else if self.dict_engine.config.auto_hide && self.active_lookup.is_some() {
            self.schedule_popup_auto_hide(None, cx);
        }
    }

    /// Window-wide pointer move in the Reader, whatever is under the pointer
    /// (text, popup, a menu, a panel or the title bar). Element `on_mouse_move`
    /// handlers fire only while their own hitbox is hovered, so occluding
    /// overlays used to keep both of these from ever happening.
    pub fn reader_pointer_moved(&mut self, pos: gpui::Point<gpui::Pixels>, cx: &mut Context<Self>) {
        if self.popup_resize_drag.is_some() || self.vn_art.dragging() {
            return;
        }
        if self.reader_prefs.autohide_bar {
            let y = f32::from(pos.y);
            let any_overlay = self.reader_aa_open
                || self.reader_stats_open
                || self.reader_tts_open
                || self.reader_more_open
                || self.reader_contents_open
                || self.reader_search_open;
            if y <= 20.0 && !self.reader_bar_hovered {
                self.reader_bar_hovered = true;
                cx.notify();
            } else if y > 56.0 && self.reader_bar_hovered && !any_overlay {
                self.reader_bar_hovered = false;
                cx.notify();
            }
        }
        if self.popup_last_text_pos == Some(pos) {
            return;
        }
        // Off text: a pending "No key" scan only fires if the pointer rested on it.
        self.popup_scan_seq = self.popup_scan_seq.wrapping_add(1);
        if self.dict_engine.config.auto_hide && self.active_lookup.is_some() {
            self.schedule_popup_auto_hide(Some(pos), cx);
        }
    }

    /// Start the auto-hide countdown when the pointer moves off text and is not over the popup.
    pub fn schedule_popup_auto_hide(
        &mut self,
        mouse_pos: Option<gpui::Point<gpui::Pixels>>,
        cx: &mut Context<Self>,
    ) {
        if !self.dict_engine.config.auto_hide
            || self.active_lookup.is_none()
            || self.popup_hovered()
            || self.popup_resize_drag.is_some()
            || self.popup_select_busy()
        {
            return;
        }
        if let Some(pos) = mouse_pos
            && self.popup_last_text_pos == Some(pos)
        {
            return;
        }
        if self.popup_auto_hide_armed {
            return;
        }
        self.popup_auto_hide_armed = true;
        self.popup_auto_hide_seq = self.popup_auto_hide_seq.wrapping_add(1);
        let seq = self.popup_auto_hide_seq;
        // Minimum 25ms allows same-tick bubble handlers on ReaderParagraph / VerticalPageElement
        // to call `note_pointer_on_text` and cancel if the pointer actually landed on text.
        let delay_ms = u64::from(self.dict_engine.config.hide_delay_ms).max(25);
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(delay_ms))
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.popup_auto_hide_seq == seq
                    && app.popup_auto_hide_armed
                    && app.dict_engine.config.auto_hide
                    && !app.popup_hovered()
                    && app.popup_resize_drag.is_none()
                    && !app.popup_select_busy()
                    && app.active_lookup.is_some()
                {
                    app.close_all_popups();
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Either trigger a hover lookup immediately (modifier key held or 0 ms scan delay)
    /// or wait `scan_delay_ms` when Lookup key is set to `No key`.
    #[allow(clippy::too_many_arguments)]
    pub fn schedule_or_trigger_reader_hover_lookup(
        &mut self,
        chapter_idx: usize,
        para_idx: usize,
        byte_offset: usize,
        byte_idx: usize,
        text: &str,
        fallback_bounds: gpui::Bounds<gpui::Pixels>,
        anchor: Option<crate::views::reader::LookupAnchor>,
        cx: &mut Context<Self>,
    ) {
        if self.dict_engine.config.lookup_key == crate::dict_popup::LookupModifier::None
            && self.dict_engine.config.scan_delay_ms > 0
        {
            if let Some(cur) = &self.active_lookup
                && cur.chapter_idx == chapter_idx
                && cur.para_idx == para_idx
                && cur.byte_start == byte_offset + byte_idx
            {
                return;
            }
            self.popup_scan_seq = self.popup_scan_seq.wrapping_add(1);
            let seq = self.popup_scan_seq;
            let delay_ms = u64::from(self.dict_engine.config.scan_delay_ms);
            let text_owned = text.to_owned();
            cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(delay_ms))
                    .await;
                let _ = this.update(cx, |app, cx| {
                    if app.popup_scan_seq == seq && app.is_reading() && !app.popup_hovered() {
                        app.trigger_reader_hover_lookup(
                            chapter_idx,
                            para_idx,
                            byte_offset,
                            byte_idx,
                            &text_owned,
                            fallback_bounds,
                            anchor,
                            cx,
                        );
                    }
                });
            })
            .detach();
            return;
        }
        self.trigger_reader_hover_lookup(
            chapter_idx,
            para_idx,
            byte_offset,
            byte_idx,
            text,
            fallback_bounds,
            anchor,
            cx,
        );
    }

    pub fn sync_numeric_inputs(&self, cx: &mut Context<Self>) {
        let scan_s = self.dict_engine.config.scan_delay_ms.to_string();
        self.dict_scan_delay_input.update(cx, |i, cx| {
            i.set_value(scan_s);
            cx.notify();
        });
        let hide_s = self.dict_engine.config.hide_delay_ms.to_string();
        self.dict_hide_delay_input.update(cx, |i, cx| {
            i.set_value(hide_s);
            cx.notify();
        });
        let rpp_s = self.plan_settings.read_percent.to_string();
        self.rp_percent_input.update(cx, |i, cx| {
            i.set_value(rpp_s);
            cx.notify();
        });
        let rpm_s = self.plan_settings.read_min_count.to_string();
        self.rp_min_count_input.update(cx, |i, cx| {
            i.set_value(rpm_s);
            cx.notify();
        });
        let fs_s = format!("{:.0}", self.reader_font_size);
        self.aa_font_size_input.update(cx, |i, cx| {
            i.set_value(fs_s);
            cx.notify();
        });
        let pop_s = format!("{:.0}", self.dict_engine.config.font_size.unwrap_or(13.0));
        self.aa_popup_size_input.update(cx, |i, cx| {
            i.set_value(pop_s);
            cx.notify();
        });
        let lh_s = format!("{:.1}", self.reader_line_height);
        self.aa_line_height_input.update(cx, |i, cx| {
            i.set_value(lh_s);
            cx.notify();
        });
        let ps_s = self
            .reader_prefs
            .paragraph_spacing
            .map(|p| format!("{:.2}", p.clamp(0.0, 2.5)))
            .unwrap_or_default();
        self.aa_paragraph_spacing_input.update(cx, |i, cx| {
            i.set_value(ps_s);
            cx.notify();
        });
        let m_s = format!("{:.1}", self.reader_prefs.margins);
        self.aa_margins_input.update(cx, |i, cx| {
            i.set_value(m_s);
            cx.notify();
        });
    }

    pub fn sync_unlisted_inputs(&mut self, cx: &mut Context<Self>) {
        let top_unlisted = self
            .popup_children
            .last()
            .or(self.active_lookup.as_ref())
            .and_then(|l| l.groups.iter().find(|g| g.unlisted))
            .map(|g| g.book_word.clone());
        let Some(word) = top_unlisted else {
            return;
        };
        if self.popup_unlisted_word == word {
            return;
        }
        self.popup_unlisted_word = word.clone();
        let (r, d) = self
            .popup_unlisted_typed
            .get(&word)
            .cloned()
            .unwrap_or_default();
        self.popup_unlisted_reading_input.update(cx, |inp, cx| {
            inp.value = r;
            cx.notify();
        });
        self.popup_unlisted_def_input.update(cx, |inp, cx| {
            inp.value = d;
            cx.notify();
        });
    }

    pub fn schedule_vocab_recompute(&mut self, also_book: bool, cx: &mut Context<Self>) {
        // When marking words inside the Reader, debounce heavy full library+book
        // recomputation so rapid clicks never spawn overlapping background storms.
        if !self.is_reading() {
            self.trigger_library_recompute(cx);
            if also_book && self.full_analysis.is_some() {
                self.trigger_book_analysis(cx);
            }
            return;
        }
        self.vocab_recompute_seq = self.vocab_recompute_seq.wrapping_add(1);
        let seq = self.vocab_recompute_seq;
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(2500))
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.vocab_recompute_seq == seq {
                    app.trigger_library_recompute(cx);
                    if also_book && app.full_analysis.is_some() {
                        app.trigger_book_analysis(cx);
                    }
                }
            });
        })
        .detach();
    }

    pub fn build_lookup_meta(
        &self,
        groups: &[PopupGroup],
        lang: Lang,
    ) -> Vec<crate::dict_popup::PopupGroupMeta> {
        let book_counts = self.book_word_counts.as_deref();
        let book_counts = book_counts.filter(|_| self.comic_shown().is_none());
        let lang = self.popup_lang(lang);
        let lib_counts = self.lib_word_counts[lang].as_deref();
        let show_counts = self.dict_engine.config.show_counts;
        let show_lookups = self.dict_engine.config.show_lookups;
        groups
            .iter()
            .map(|g| {
                let counts_line = show_counts
                    .then(|| {
                        // Japanese counts are by analysis key (the group's book word).
                        let key = if lang.is_ja() {
                            &g.book_word
                        } else {
                            &g.headword
                        };
                        let in_book = book_counts.and_then(|c| c.get(key)).map(|c| c.0);
                        let in_lib = lib_counts.and_then(|c| c.get(key));
                        crate::dict_popup::counts_line(in_book, in_lib)
                    })
                    .flatten();
                let lookup_stats = show_lookups
                    .then(|| rs::lookup_of(&g.book_word, lang))
                    .flatten()
                    .map(|l| (l.count, l.first, l.last));
                crate::dict_popup::PopupGroupMeta {
                    counts_line,
                    lookup_stats,
                }
            })
            .collect()
    }

    /// Expand/collapse a dictionary section inside a popup, lazily parsing its
    /// `GlossLine`s on first expand so collapsed dictionaries cost zero parse time on hover.
    pub fn toggle_popup_dict_collapsed(
        &mut self,
        level: usize,
        gi: usize,
        ei: usize,
        dict_title: &str,
        next_collapsed: bool,
        cx: &mut Context<Self>,
    ) {
        self.popup_collapsed_overrides
            .insert(dict_title.to_owned(), next_collapsed);
        if !next_collapsed {
            let lookup_opt = if level == 0 {
                self.active_lookup.as_mut()
            } else {
                self.popup_children.get_mut(level - 1)
            };
            if let Some(lookup) = lookup_opt
                && let Some(group) = lookup.groups.get_mut(gi)
                && let Some(entry) = group.entries.get_mut(ei)
            {
                self.dict_engine.ensure_entry_lines(entry);
            }
        }
        self.popup_layout_rev[level.min(2)] = self.popup_layout_rev[level.min(2)].wrapping_add(1);
        self.notify_dict_popup(cx);
    }

    /// Expand all hidden match groups (groups 3+) in the root popup, lazily parsing
    /// their expanded dictionaries on demand.
    pub fn expand_all_popup_groups(&mut self, cx: &mut Context<Self>) {
        self.popup_show_all_groups = true;
        if let Some(lookup) = self.active_lookup.as_mut() {
            for g in lookup.groups.iter_mut().skip(3) {
                self.dict_engine
                    .ensure_group_lines(g, &self.popup_collapsed_overrides);
            }
        }
        self.popup_layout_rev[0] = self.popup_layout_rev[0].wrapping_add(1);
        self.notify_dict_popup(cx);
    }

    /// Trigger a Reader hover lookup: instant O(1) synchronous on cache hit, or
    /// coalesced off-thread lookup on cache miss so hovering never blocks the UI thread.
    #[allow(clippy::too_many_arguments)]
    pub fn trigger_reader_hover_lookup(
        &mut self,
        chapter_idx: usize,
        para_idx: usize,
        byte_offset: usize,
        byte_idx: usize,
        text: &str,
        fallback_bounds: gpui::Bounds<gpui::Pixels>,
        anchor: Option<crate::views::reader::LookupAnchor>,
        cx: &mut Context<Self>,
    ) {
        if self.popup_resize_drag.is_some() || self.popup_lookup_off() {
            return;
        }
        if let Some(cur) = &self.active_lookup
            && cur.chapter_idx == chapter_idx
            && cur.para_idx == para_idx
            && cur.byte_start == byte_offset + byte_idx
        {
            return;
        }
        let book_lang = self.popup_lang(Lang::Zh);
        self.dict_engine.note_book_lang(book_lang);
        // Look up the book's own text while the 简/繁 switch shows it converted (same byte offsets).
        let original = self
            .store
            .open_book
            .as_ref()
            .filter(|_| self.comic_shown().is_none())
            .and_then(|b| b.chapters.get(chapter_idx))
            .map(|c| c.original_text(para_idx, byte_offset, text).to_owned());
        let text = original.as_deref().unwrap_or(text);
        // Japanese and Latin: no CJK book word (ranked by Sudachi / Latin context instead).
        let (word_len, ko_lemma) = if self.comic_shown().is_some() {
            let cutter = self.comic_cutter();
            crate::reader_state::segmented_word_with(text, byte_idx, book_lang, cutter.as_deref())
        } else {
            crate::reader_state::segmented_word_at(text, byte_idx, book_lang)
        };

        if !book_lang.is_latin()
            && let Some(hit) =
                self.dict_engine
                    .lookup_cache_get(text, byte_idx, word_len, ko_lemma.as_deref())
        {
            self.popup_lookup_seq = self.popup_lookup_seq.wrapping_add(1);
            self.popup_lookup_latest
                .store(self.popup_lookup_seq, std::sync::atomic::Ordering::Release);
            if let Some((ranges, groups)) = hit {
                let (word_bounds, anchor_origin, vertical) = anchor
                    .as_ref()
                    .map(|a| {
                        let (wb, orig) = a.resolve_bounds(para_idx, &ranges, fallback_bounds);
                        (wb, orig, a.is_vertical())
                    })
                    .unwrap_or((fallback_bounds, fallback_bounds.origin, false));
                self.set_root_lookup(
                    ActiveLookup {
                        chapter_idx,
                        para_idx,
                        byte_start: byte_offset + byte_idx,
                        highlight_byte_ranges: ranges,
                        word_bounds,
                        anchor_origin,
                        vertical,
                        lang: book_lang,
                        groups,
                        meta: Vec::new(),
                    },
                    book_lang,
                    cx,
                );
            }
            return;
        }

        // English, German, French: context-aware word-snap + separable verb / phrasal verb lookup
        // returning paragraph-absolute highlight byte ranges (supports 2 spans for `ruft … an`!).
        if book_lang.is_latin() {
            let para_owned = text.to_owned();
            let shared = self.dict_engine.shared_inner();
            self.popup_lookup_seq = self.popup_lookup_seq.wrapping_add(1);
            let seq = self.popup_lookup_seq;
            self.popup_lookup_latest
                .store(seq, std::sync::atomic::Ordering::Release);
            let latest = std::sync::Arc::clone(&self.popup_lookup_latest);
            cx.spawn(async move |this, cx| {
                let Some(abs_hit) = cx
                    .background_executor()
                    .spawn(async move {
                        crate::dict_popup::lookup_latin_context_coalesced(
                            &shared,
                            &para_owned,
                            byte_idx,
                            book_lang,
                            &latest,
                            seq,
                        )
                    })
                    .await
                else {
                    return;
                };
                let _ = this.update(cx, |app, cx| {
                    if app.popup_lookup_seq != seq || !app.is_reading() {
                        return;
                    }
                    if let Some((ranges, groups_arc)) = abs_hit {
                        let first_start = ranges.first().map_or(byte_idx, |r| r.start);
                        let (word_bounds, anchor_origin, vertical) = anchor
                            .as_ref()
                            .map(|a| {
                                let (wb, orig) =
                                    a.resolve_bounds(para_idx, &ranges, fallback_bounds);
                                (wb, orig, a.is_vertical())
                            })
                            .unwrap_or((fallback_bounds, fallback_bounds.origin, false));
                        app.set_root_lookup(
                            ActiveLookup {
                                chapter_idx,
                                para_idx,
                                byte_start: byte_offset + first_start,
                                highlight_byte_ranges: ranges,
                                word_bounds,
                                anchor_origin,
                                vertical,
                                lang: book_lang,
                                groups: (*groups_arc).clone(),
                                meta: Vec::new(),
                            },
                            book_lang,
                            cx,
                        );
                    }
                });
            })
            .detach();
            return;
        }

        let Some(slice) = text.get(byte_idx..) else {
            return;
        };
        let cache_key = crate::dict_popup::lookup_cache_key(slice, word_len, ko_lemma.as_deref());
        let slice_owned: String = slice.chars().take(32).collect();
        let shared = self.dict_engine.shared_inner();
        self.popup_lookup_seq = self.popup_lookup_seq.wrapping_add(1);
        let seq = self.popup_lookup_seq;
        self.popup_lookup_latest
            .store(seq, std::sync::atomic::Ordering::Release);
        let latest = std::sync::Arc::clone(&self.popup_lookup_latest);
        let para_ja = book_lang.is_ja().then(|| text.to_owned());
        cx.spawn(async move |this, cx| {
            let Some(rel) = cx
                .background_executor()
                .spawn(async move {
                    // Sudachi's word at the pointer ranks the entries.
                    let hint = para_ja
                        .as_deref()
                        .and_then(|p| hanstat::japanese::hint_at(p, byte_idx));
                    crate::dict_popup::lookup_slice_coalesced(
                        &shared,
                        &slice_owned,
                        word_len,
                        &latest,
                        seq,
                        Some(book_lang),
                        hint.as_ref(),
                        ko_lemma.as_deref(),
                    )
                })
                .await
            else {
                // Superseded by a newer hover before or while waiting for the engine lock.
                return;
            };
            let _ = this.update(cx, |app, cx| {
                app.dict_engine.lookup_cache_put(cache_key, rel.clone());
                if app.popup_lookup_seq != seq || !app.is_reading() {
                    return;
                }

                if let Some((rel_ranges, groups_arc)) = rel {
                    let ranges: Vec<std::ops::Range<usize>> = rel_ranges
                        .into_iter()
                        .map(|r| (r.start + byte_idx)..(r.end + byte_idx))
                        .collect();
                    let (word_bounds, anchor_origin, vertical) = anchor
                        .as_ref()
                        .map(|a| {
                            let (wb, orig) = a.resolve_bounds(para_idx, &ranges, fallback_bounds);
                            (wb, orig, a.is_vertical())
                        })
                        .unwrap_or((fallback_bounds, fallback_bounds.origin, false));
                    app.set_root_lookup(
                        ActiveLookup {
                            chapter_idx,
                            para_idx,
                            byte_start: byte_offset + byte_idx,
                            highlight_byte_ranges: ranges,
                            word_bounds,
                            anchor_origin,
                            vertical,
                            lang: book_lang,
                            groups: (*groups_arc).clone(),
                            meta: Vec::new(),
                        },
                        book_lang,
                        cx,
                    );
                }
            });
        })
        .detach();
    }

    pub fn set_root_lookup(
        &mut self,
        mut lookup: ActiveLookup,
        lang: Lang,
        cx: &mut Context<Self>,
    ) {
        if !self.popup_collapsed_overrides.is_empty() {
            for g in &mut lookup.groups {
                for e in &mut g.entries {
                    if !e.lines_loaded
                        && self.popup_collapsed_overrides.get(&e.dict_title) == Some(&false)
                    {
                        self.dict_engine.ensure_entry_lines(e);
                    }
                }
            }
        }
        let dwell_lang = self.popup_lang(lang);
        lookup.meta = self.build_lookup_meta(&lookup.groups, dwell_lang);
        let dup_items: Vec<AnkiCardData> = lookup
            .groups
            .iter()
            .map(|g| anki_card_data_for_duplicate_check(g, dwell_lang))
            .collect();
        let dwell_word = lookup.groups.first().map(|g| g.book_word.clone());
        let dwell_book = self.popup_source().map(|b| b.id);

        self.reader_timer.note_activity();
        self.tts.set_popup_pause(true);
        self.popup_children.clear();
        self.popup_open_folds.clear();
        self.popup_show_all_groups = false;
        self.popup_lookup_rev[0] = self.popup_lookup_rev[0].wrapping_add(1);
        self.popup_layout_rev[0] = self.popup_layout_rev[0].wrapping_add(1);
        self.finish_history_lookup();
        self.active_lookup = Some(lookup);
        self.sync_unlisted_inputs(cx);
        self.check_lookup_duplicates(dup_items, dwell_lang, cx);

        // Count a lookup after 1.0s dwell (matching legacy `popup.rs::DWELL`), so gliding
        // quickly over words doesn't inflate lookup counters.
        self.popup_dwell_seq = self.popup_dwell_seq.wrapping_add(1);
        let seq = self.popup_dwell_seq;
        if let (Some(w), Some(bid)) = (dwell_word, dwell_book) {
            let started = Instant::now();
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let _ = this.update(cx, |app, cx| {
                    if app.popup_dwell_seq == seq && app.active_lookup.is_some() {
                        if rs::looked_up(&w, &bid, crate::store::now_unix(), dwell_lang) {
                            let session = app.reader_timer.session_id.clone();
                            let id = format!("{session}.{seq}");
                            let mut extra = serde_json::json!({"occurrence":id});
                            if hanstat::progress_history::DETAIL
                                .load(std::sync::atomic::Ordering::Relaxed)
                                && let Some(cur) = &app.active_lookup
                            {
                                let shown = &cur.highlight_byte_ranges;
                                let len = shown.last().map_or(0, |r| r.end)
                                    - shown.first().map_or(0, |r| r.start);
                                extra["chapter"] = cur.chapter_idx.into();
                                extra["paragraph"] = cur.para_idx.into();
                                extra["start"] = cur.byte_start.into();
                                extra["end"] = (cur.byte_start + len).into();
                            }
                            hanstat::progress_history::event(
                                "lookup",
                                dwell_lang.tag(),
                                &w,
                                &bid,
                                &session,
                                extra,
                            );
                            app.history_lookup =
                                Some((started, w.clone(), dwell_lang, bid.clone(), session, id));
                        }
                        if let Some(groups) =
                            app.active_lookup.as_ref().map(|cur| cur.groups.clone())
                        {
                            let updated = app.build_lookup_meta(&groups, dwell_lang);
                            if let Some(ref mut cur) = app.active_lookup {
                                cur.meta = updated;
                            }
                        }
                        app.notify_dict_popup(cx);
                    }
                });
            })
            .detach();
        }
        self.notify_dict_popup(cx);
        cx.notify();
    }

    /// Open a real cascading child popup (level 1 or level 2, max 3 levels total) when
    /// Shift-hovering or Shift-clicking text inside popup `parent_level`.
    /// Uses shared multi-language `lookup_popup_context_coalesced` so European languages
    /// and bilingual glosses (`DE→EN`, `FR→EN`, `ES→EN`, `CC-CEDICT`, etc.) resolve cleanly.
    #[allow(clippy::too_many_arguments)]
    pub fn open_child_popup(
        &mut self,
        parent_level: usize,
        source_text: &str,
        byte_start: usize,
        source_dict_idx: Option<usize>,
        is_explicit_link: bool,
        is_example_line: bool,
        anchor_pos: gpui::Point<gpui::Pixels>,
        cx: &mut Context<Self>,
    ) {
        // Max 3 levels total: level 0 (main) + level 1 + level 2.
        if parent_level >= 2 || self.active_lookup.is_none() {
            return;
        }
        let Some(slice) = source_text.get(byte_start..) else {
            return;
        };
        let Some(first_ch) = slice.chars().next() else {
            return;
        };
        if !is_explicit_link && first_ch.is_whitespace() {
            return;
        }
        let is_latin_char = first_ch.is_alphabetic()
            && !hanstat::chars::is_han(first_ch)
            && !hanstat_reading_core::chars::is_kana(first_ch)
            && !hanstat::korean::is_syllable(first_ch);
        if is_latin_char && !self.dict_engine.has_latin_term_dicts {
            return;
        }
        let child_idx = parent_level; // level 0 -> popup_children[0], level 1 -> popup_children[1]
        // Avoid redundant churn if the exact same child word/span is already open.
        if let Some(existing) = self.popup_children.get(child_idx)
            && existing.para_idx == source_text.len()
            && (existing.byte_start == byte_start
                || existing
                    .highlight_byte_ranges
                    .iter()
                    .any(|r| r.contains(&byte_start)))
        {
            return;
        }
        let source_len = source_text.len();
        let parent_lang = if parent_level == 0 {
            self.active_lookup
                .as_ref()
                .map(|r| r.lang)
                .unwrap_or_else(|| self.popup_lang(Lang::Zh))
        } else {
            self.popup_children
                .get(parent_level - 1)
                .map(|c| c.lang)
                .unwrap_or_else(|| self.popup_lang(Lang::Zh))
        };

        // Fast synchronous cache path for non-Latin CJK/Korean child lookups when the
        // hovered character's script matches the open book's cache.
        let book_lang = self.popup_lang(parent_lang);
        let script_matches_book_cache = match book_lang {
            Lang::Zh => hanstat::chars::is_han(first_ch),
            Lang::Ja => {
                hanstat::chars::is_han(first_ch) || hanstat_reading_core::chars::is_kana(first_ch)
            }
            Lang::Ko => hanstat::korean::is_syllable(first_ch),
            _ => false,
        };
        if !is_latin_char
            && !parent_lang.is_latin()
            && parent_lang == book_lang
            && script_matches_book_cache
            && let Some(hit) = self
                .dict_engine
                .lookup_cache_get(source_text, byte_start, 0, None)
        {
            self.popup_child_lookup_seq = self.popup_child_lookup_seq.wrapping_add(1);
            self.popup_child_lookup_latest.store(
                self.popup_child_lookup_seq,
                std::sync::atomic::Ordering::Release,
            );
            if let Some((ranges, groups)) = hit {
                let resolved_lang = if hanstat::korean::is_syllable(first_ch) {
                    Lang::Ko
                } else if hanstat_reading_core::chars::is_kana(first_ch) {
                    Lang::Ja
                } else {
                    parent_lang
                };
                self.install_child_popup(
                    parent_level,
                    source_len,
                    byte_start,
                    anchor_pos,
                    ranges,
                    groups,
                    resolved_lang,
                    cx,
                );
            }
            return;
        }

        let para_owned = source_text.to_owned();
        let shared = self.dict_engine.shared_inner();
        self.popup_child_lookup_seq = self.popup_child_lookup_seq.wrapping_add(1);
        let seq = self.popup_child_lookup_seq;
        self.popup_child_lookup_latest
            .store(seq, std::sync::atomic::Ordering::Release);
        let latest = std::sync::Arc::clone(&self.popup_child_lookup_latest);
        cx.spawn(async move |this, cx| {
            let Some(abs_hit) = cx
                .background_executor()
                .spawn(async move {
                    crate::dict_popup::lookup_popup_context_coalesced(
                        &shared,
                        &para_owned,
                        byte_start,
                        parent_lang,
                        source_dict_idx,
                        is_explicit_link,
                        is_example_line,
                        &latest,
                        seq,
                    )
                })
                .await
            else {
                return;
            };
            let _ = this.update(cx, |app, cx| {
                if app.popup_child_lookup_seq != seq
                    || app.active_lookup.is_none()
                    || !app.is_reading()
                {
                    return;
                }
                if let Some((ranges, groups_arc, resolved_lang)) = abs_hit {
                    let first_start = ranges.first().map_or(byte_start, |r| r.start);
                    app.install_child_popup(
                        parent_level,
                        source_len,
                        first_start,
                        anchor_pos,
                        ranges,
                        (*groups_arc).clone(),
                        resolved_lang,
                        cx,
                    );
                }
            });
        })
        .detach();
    }

    #[allow(clippy::too_many_arguments)]
    fn install_child_popup(
        &mut self,
        parent_level: usize,
        source_len: usize,
        byte_start: usize,
        anchor_pos: gpui::Point<gpui::Pixels>,
        ranges: Vec<std::ops::Range<usize>>,
        mut groups: Vec<PopupGroup>,
        child_lang: Lang,
        cx: &mut Context<Self>,
    ) {
        if groups.is_empty() || parent_level >= 2 || self.active_lookup.is_none() {
            return;
        }
        if !self.popup_collapsed_overrides.is_empty() {
            for g in &mut groups {
                for e in &mut g.entries {
                    if !e.lines_loaded
                        && self.popup_collapsed_overrides.get(&e.dict_title) == Some(&false)
                    {
                        self.dict_engine.ensure_entry_lines(e);
                    }
                }
            }
        }
        let child_idx = parent_level;
        let dup_items: Vec<AnkiCardData> = groups
            .iter()
            .map(|g| anki_card_data_for_duplicate_check(g, child_lang))
            .collect();
        let meta = self.build_lookup_meta(&groups, child_lang);
        let child_bounds = gpui::Bounds::new(
            gpui::point(anchor_pos.x, anchor_pos.y - gpui::px(10.0)),
            gpui::size(gpui::px(24.0), gpui::px(20.0)),
        );
        let child = ActiveLookup {
            chapter_idx: parent_level + 1,
            para_idx: source_len,
            byte_start,
            highlight_byte_ranges: ranges,
            word_bounds: child_bounds,
            anchor_origin: anchor_pos,
            vertical: false,
            lang: child_lang,
            groups,
            meta,
        };
        self.popup_children.truncate(child_idx);
        self.popup_children.push(child);
        let lvl = (parent_level + 1).min(2);
        self.popup_lookup_rev[lvl] = self.popup_lookup_rev[lvl].wrapping_add(1);
        self.popup_layout_rev[lvl] = self.popup_layout_rev[lvl].wrapping_add(1);
        self.sync_unlisted_inputs(cx);
        self.check_lookup_duplicates(dup_items, child_lang, cx);
        self.notify_dict_popup(cx);
    }

    pub fn lookup_book_word(&mut self, word: String, cx: &mut Context<Self>) {
        let lang = self
            .full_analysis
            .as_ref()
            .map(|a| a.report.lang)
            .or_else(|| self.store.open_book.as_ref().map(|b| b.lang));
        let groups = self.dict_engine.lookup_word_standalone(&word, lang);
        self.book_lookup = Some((word, groups));
        cx.notify();
    }

    pub fn dismiss_reader_translation(&mut self) {
        if let Some(tr) = self.reader_translation.take() {
            tr.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        }
    }

    pub fn translate_reader_sentence(
        &mut self,
        text: String,
        context: Option<String>,
        lang: Lang,
        anchor: Option<gpui::Point<gpui::Pixels>>,
        cx: &mut Context<Self>,
    ) {
        let trimmed = text.trim_matches('　').trim().to_owned();
        if trimmed.is_empty() {
            return;
        }
        self.dismiss_reader_translation();
        self.reader_translation_seq = self.reader_translation_seq.wrapping_add(1);
        let id = self.reader_translation_seq;

        let dl_size = hanstat::llm::Task::Translation.download_size();
        if dl_size > 0 {
            self.reader_translation = Some(ReaderTranslation {
                id,
                source: trimmed,
                translated: String::new(),
                status: "Model required".to_owned(),
                loading: false,
                is_error: false,
                needs_download: Some(dl_size),
                lang,
                context,
                anchor,
                cancel: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            });
            cx.notify();
            return;
        }

        self.launch_reader_translation(id, trimmed, context, lang, anchor, false, cx);
    }

    pub fn download_and_translate_reader(&mut self, cx: &mut Context<Self>) {
        let Some(cur) = self.reader_translation.clone() else {
            return;
        };
        self.dismiss_reader_translation();
        self.reader_translation_seq = self.reader_translation_seq.wrapping_add(1);
        let id = self.reader_translation_seq;
        self.launch_reader_translation(id, cur.source, cur.context, cur.lang, cur.anchor, true, cx);
    }

    #[allow(clippy::too_many_arguments)]
    fn launch_reader_translation(
        &mut self,
        id: u64,
        source: String,
        context: Option<String>,
        lang: Lang,
        anchor: Option<gpui::Point<gpui::Pixels>>,
        download_first: bool,
        cx: &mut Context<Self>,
    ) {
        let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        self.reader_translation = Some(ReaderTranslation {
            id,
            source: source.clone(),
            translated: String::new(),
            status: if download_first {
                "Downloading Hy-MT3…".to_owned()
            } else {
                "Starting Hy-MT3…".to_owned()
            },
            loading: true,
            is_error: false,
            needs_download: None,
            lang,
            context: context.clone(),
            anchor,
            cancel: cancel.clone(),
        });
        cx.notify();

        enum TrMsg {
            Download(u64, u64),
            Starting,
            Ready(String),
            Delta(String),
            Done(String),
            Error(String),
        }

        let Some(target_lang_name) = self.reader_prefs.translation_target.resolve_for(lang) else {
            let msg = if self.reader_prefs.translation_target
                == hanstat::llm::TranslationTarget::Off
            {
                "Inline translation is turned off in Settings › Reader.".to_owned()
            } else {
                format!(
                    "Choose a different translation target language in Settings › Reader to translate {} text.",
                    lang.name()
                )
            };
            self.reader_translation = Some(ReaderTranslation {
                id,
                source,
                translated: msg,
                status: String::new(),
                loading: false,
                is_error: true,
                needs_download: None,
                lang,
                context,
                anchor,
                cancel,
            });
            cx.notify();
            return;
        };

        let (tx, rx) = std::sync::mpsc::channel::<TrMsg>();
        let cancel_bg = cancel.clone();
        let _ = std::thread::Builder::new()
            .name("gpui-reader-translate".into())
            .spawn(move || {
                if download_first {
                    if let Err(e) = hanstat::llm::Task::Translation.download(&|done, total| {
                        let _ = tx.send(TrMsg::Download(done, total));
                    }) {
                        let _ = tx.send(TrMsg::Error(format!("Download failed: {e}")));
                        return;
                    }
                    if cancel_bg.load(std::sync::atomic::Ordering::Relaxed) {
                        return;
                    }
                }
                let res = hanstat::llm::translate_stream_with_target(
                    &source,
                    context.as_deref(),
                    lang,
                    target_lang_name,
                    &cancel_bg,
                    |ev| match ev {
                        hanstat::llm::TranslateEvent::Starting => {
                            let _ = tx.send(TrMsg::Starting);
                        }
                        hanstat::llm::TranslateEvent::Ready(info) => {
                            let label = match info.placement {
                                Some(p) if !p.trim().is_empty() => format!("Hy-MT3 · {p}"),
                                _ => match info.mode {
                                    hanstat::llm::Mode::Cpu => "Hy-MT3 · CPU".to_owned(),
                                    _ => "Hy-MT3 · GPU".to_owned(),
                                },
                            };
                            let _ = tx.send(TrMsg::Ready(label));
                        }
                        hanstat::llm::TranslateEvent::Delta(piece) => {
                            let _ = tx.send(TrMsg::Delta(piece));
                        }
                    },
                );
                if cancel_bg.load(std::sync::atomic::Ordering::Relaxed) {
                    return;
                }
                match res {
                    Ok((full, _)) => {
                        let _ = tx.send(TrMsg::Done(full.trim().to_owned()));
                    }
                    Err(e) if !e.is_empty() => {
                        let _ = tx.send(TrMsg::Error(e));
                    }
                    Err(_) => {}
                }
            });

        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(24))
                    .await;
                let mut batch = Vec::new();
                let mut disconnected = false;
                loop {
                    match rx.try_recv() {
                        Ok(m) => batch.push(m),
                        Err(std::sync::mpsc::TryRecvError::Empty) => break,
                        Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                            disconnected = true;
                            break;
                        }
                    }
                }
                if !batch.is_empty() || disconnected {
                    let keep_going = this
                        .update(cx, |app, cx| {
                            let Some(tr) = app.reader_translation.as_mut() else {
                                return false;
                            };
                            if tr.id != id {
                                return false;
                            }
                            let mut finished = false;
                            for msg in batch {
                                match msg {
                                    TrMsg::Download(done, total) => {
                                        let pct = if total > 0 {
                                            ((done as f64 / total as f64) * 100.0).round() as u64
                                        } else {
                                            0
                                        };
                                        tr.status = format!("Downloading Hy-MT3… {pct}%");
                                    }
                                    TrMsg::Starting => {
                                        tr.status = "Loading Hy-MT3 model…".to_owned();
                                    }
                                    TrMsg::Ready(label) => {
                                        tr.status = label;
                                    }
                                    TrMsg::Delta(piece) => {
                                        tr.translated.push_str(&piece);
                                    }
                                    TrMsg::Done(full) => {
                                        if !full.is_empty() {
                                            tr.translated = full;
                                        }
                                        tr.loading = false;
                                        finished = true;
                                    }
                                    TrMsg::Error(e) => {
                                        tr.translated = e;
                                        tr.status = "Translation error".to_owned();
                                        tr.loading = false;
                                        tr.is_error = true;
                                        finished = true;
                                    }
                                }
                            }
                            if disconnected && tr.loading {
                                tr.loading = false;
                                finished = true;
                            }
                            cx.notify();
                            !finished && !disconnected
                        })
                        .unwrap_or(false);
                    if !keep_going {
                        break;
                    }
                }
            }
        })
        .detach();
    }

    pub fn import_yomitan_dialog(&mut self, collection: bool, cx: &mut Context<Self>) {
        if self.dict_importing || self.dict_checking_updates || !self.dict_updating_ids.is_empty() {
            return;
        }
        cx.spawn(async move |this, cx| {
            let dialog = rfd::AsyncFileDialog::new();
            let dialog = if collection {
                dialog.add_filter("Yomitan Dictionary Collection (.json)", &["json"])
            } else {
                dialog.add_filter("Yomitan Dictionary (.zip)", &["zip"])
            };
            if let Some(handle) = dialog.pick_file().await {
                let _ = this.update(cx, |app, cx| {
                    app.import_yomitan_bg(handle.path().to_path_buf(), collection, cx);
                });
            }
        })
        .detach();
    }

    fn import_yomitan_bg(
        &mut self,
        path: std::path::PathBuf,
        collection: bool,
        cx: &mut Context<Self>,
    ) {
        if self.dict_importing
            || self.dict_checking_updates
            || !self.dict_updating_ids.is_empty()
            || self.data_dir_moving.is_some()
        {
            self.push_toast(
                "Wait for the current operation to finish before importing",
                cx,
            );
            return;
        }
        self.dict_importing = true;
        let start = if collection {
            "Reading Yomitan dictionary collection…"
        } else {
            "Importing Yomitan dictionary…"
        };
        self.dict_update_status = Some(start.to_owned());
        self.push_toast(start, cx);
        let freq_sort = self.dict_engine.config.freq_sort.clone();
        cx.spawn(async move |this, cx| {
            let (tx, rx) = async_channel::unbounded();
            let worker = cx.background_executor().spawn(async move {
                let res = if collection {
                    hanstat::dict::import::collection::import(
                        &hanstat::dict::root(),
                        &path,
                        |msg| {
                            let _ = tx.try_send(msg);
                        },
                    )
                } else {
                    import_yomitan_zip_blocking(&path)
                };
                let loaded = res
                    .is_ok()
                    .then(|| crate::dict_popup::load_dict_engine_blocking(freq_sort.as_deref()));
                (res, loaded)
            });
            while let Ok(msg) = rx.recv().await {
                let _ = this.update(cx, |app, cx| {
                    app.dict_update_status = Some(msg);
                    cx.notify();
                });
            }
            let (res, loaded) = worker.await;
            let _ = this.update(cx, |app, cx| {
                app.dict_importing = false;
                if let Some(loaded) = loaded {
                    app.dict_engine.install_loaded(loaded);
                    app.notify_dict_popup(cx);
                }
                let msg = res.unwrap_or_else(|e| format!("Import failed: {e}"));
                app.dict_update_status = Some(msg.clone());
                app.push_toast(msg, cx);
            });
        })
        .detach();
    }

    /// Manually download & install a starter Yomitan dictionary from Settings → Dictionary
    /// or the Setup Wizard. (Dictionaries are never downloaded automatically.)
    pub fn install_starter_dict_bg(
        &mut self,
        title: &'static str,
        url: &'static str,
        cx: &mut Context<Self>,
    ) {
        if self.dict_importing || self.dict_checking_updates || !self.dict_updating_ids.is_empty() {
            return;
        }
        self.dict_importing = true;
        let msg = format!("Downloading {title}…");
        self.dict_update_status = Some(msg.clone());
        self.push_toast(msg, cx);
        cx.notify();

        let shared_inner = self.dict_engine.shared_inner();
        let freq_sort = self.dict_engine.config.freq_sort.clone();
        cx.spawn(async move |this, cx| {
            let (res, loaded) = cx
                .background_executor()
                .spawn(async move {
                    crate::dict_popup::install_dict_blocking(
                        &shared_inner,
                        title,
                        url,
                        freq_sort.as_deref(),
                        |_| {},
                    )
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.dict_importing = false;
                if let Some(loaded) = loaded {
                    app.dict_engine.install_loaded(loaded);
                    app.notify_dict_popup(cx);
                }
                match res {
                    Ok(msg) => {
                        app.dict_update_status = Some(msg.clone());
                        app.push_toast(msg, cx);
                    }
                    Err(e) => {
                        let msg = format!("{title}: download failed ({e})");
                        app.dict_update_status = Some(msg.clone());
                        app.push_toast(msg, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn check_dict_updates_bg(&mut self, cx: &mut Context<Self>) {
        if self.dict_importing || self.dict_checking_updates || !self.dict_updating_ids.is_empty() {
            return;
        }
        let dicts = self.dict_engine.list_dicts_meta();
        let updatable = dicts.iter().filter(|d| d.has_update_url).count();
        if updatable == 0 {
            let msg = "None of your installed dictionaries publish an update URL.".to_owned();
            self.dict_update_status = Some(msg.clone());
            self.push_toast(msg, cx);
            return;
        }
        self.dict_checking_updates = true;
        self.dict_update_status = Some(format!(
            "Checking {updatable} {} for updates…",
            if updatable == 1 {
                "dictionary"
            } else {
                "dictionaries"
            }
        ));
        cx.notify();
        cx.spawn(async move |this, cx| {
            let available = cx
                .background_executor()
                .spawn(
                    async move { hanstat::dict::jobs::check_updates(&hanstat::dict::root(), true) },
                )
                .await;
            let _ = this.update(cx, |app, cx| {
                app.dict_checking_updates = false;
                app.dict_engine.refresh_meta_rows();
                let rows = app.dict_engine.list_dicts_meta();
                let failed = rows
                    .iter()
                    .filter(|d| {
                        matches!(
                            d.update_check,
                            Some(hanstat::dict::format::CheckResult::Failed(_))
                        )
                    })
                    .count();
                let msg = if available > 0 && failed > 0 {
                    format!(
                        "{available} dictionary {} available ({failed} failed)",
                        if available == 1 { "update" } else { "updates" }
                    )
                } else if available > 0 {
                    format!(
                        "{available} dictionary {} available",
                        if available == 1 { "update" } else { "updates" }
                    )
                } else if failed > 0 {
                    format!(
                        "Update check failed for {failed} {}",
                        if failed == 1 {
                            "dictionary"
                        } else {
                            "dictionaries"
                        }
                    )
                } else {
                    format!(
                        "All {updatable} updatable {} are up to date",
                        if updatable == 1 {
                            "dictionary"
                        } else {
                            "dictionaries"
                        }
                    )
                };
                app.dict_update_status = Some(msg.clone());
                app.push_toast(msg, cx);
            });
        })
        .detach();
    }

    /// Download and install one or more dictionary updates sequentially off the UI thread.
    /// Each tuple is `(id, title, download_url, expected_revision)`.
    pub fn update_dicts_bg(
        &mut self,
        items: Vec<(String, String, String, String)>,
        cx: &mut Context<Self>,
    ) {
        if self.dict_importing || self.dict_checking_updates {
            return;
        }
        let queued: Vec<(String, String, String, String)> = items
            .into_iter()
            .filter(|(id, _, url, _)| !url.is_empty() && !self.dict_updating_ids.contains(id))
            .collect();
        if queued.is_empty() {
            return;
        }
        for (id, _, _, _) in &queued {
            self.dict_updating_ids.insert(id.clone());
        }
        let total = queued.len();
        self.dict_update_status = Some(format!("Updating {}…", queued[0].1));
        cx.notify();

        let shared_inner = self.dict_engine.shared_inner();
        let freq_sort = self.dict_engine.config.freq_sort.clone();
        cx.spawn(async move |this, cx| {
            let mut ok_count = 0usize;
            let mut last_msg = String::new();
            let mut errors: Vec<String> = Vec::new();
            for (id, title, url, rev) in queued {
                let status_slot = std::sync::Arc::new(std::sync::Mutex::new(Some(format!(
                    "Downloading {title}…"
                ))));
                let done_flag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
                let status_poll = std::sync::Arc::clone(&status_slot);
                let done_poll = std::sync::Arc::clone(&done_flag);
                let this_poll = this.clone();
                let poller = cx.spawn(async move |cx| {
                    while !done_poll.load(std::sync::atomic::Ordering::Relaxed) {
                        let next = status_poll.lock().ok().and_then(|mut s| s.take());
                        if let Some(msg) = next {
                            let _ = this_poll.update(cx, |app, cx| {
                                app.dict_update_status = Some(msg);
                                cx.notify();
                            });
                        }
                        cx.background_executor()
                            .timer(Duration::from_millis(160))
                            .await;
                    }
                });

                let inner_c = std::sync::Arc::clone(&shared_inner);
                let id_c = id.clone();
                let title_c = title.clone();
                let freq_c = freq_sort.clone();
                let status_cb = std::sync::Arc::clone(&status_slot);
                let (res, reloaded) = cx
                    .background_executor()
                    .spawn(async move {
                        crate::dict_popup::update_dict_blocking(
                            &inner_c,
                            &id_c,
                            &title_c,
                            &url,
                            &rev,
                            freq_c.as_deref(),
                            move |s| {
                                if let Ok(mut slot) = status_cb.lock() {
                                    *slot = Some(s);
                                }
                            },
                        )
                    })
                    .await;
                done_flag.store(true, std::sync::atomic::Ordering::Relaxed);
                drop(poller);

                let _ = this.update(cx, |app, cx| {
                    app.dict_updating_ids.remove(&id);
                    if let Some(loaded) = reloaded {
                        app.dict_engine.install_loaded(loaded);
                        app.notify_dict_popup(cx);
                    }
                    match res {
                        Ok(msg) => {
                            ok_count += 1;
                            last_msg = msg.clone();
                            app.dict_update_status = Some(msg);
                        }
                        Err(e) => {
                            let emsg = format!("{title}: {e}");
                            errors.push(emsg.clone());
                            app.dict_update_status = Some(format!("Update failed — {emsg}"));
                        }
                    }
                    cx.notify();
                });
            }
            let _ = this.update(cx, |app, cx| {
                let summary = if errors.is_empty() {
                    if total == 1 {
                        last_msg
                    } else {
                        format!("Updated {ok_count} dictionaries")
                    }
                } else if ok_count > 0 {
                    format!(
                        "Updated {ok_count} of {total} dictionaries ({} failed)",
                        errors.len()
                    )
                } else {
                    format!("Update failed: {}", errors[0])
                };
                app.dict_update_status = Some(summary.clone());
                app.push_toast(summary, cx);
            });
        })
        .detach();
    }

    pub fn test_anki_connect(&mut self, cx: &mut Context<Self>) {
        let url = self.dict_engine.config.anki.url.clone();
        let key = self.dict_engine.config.anki.key.clone();
        let shown_url = if url.trim().is_empty() {
            hanstat::anki_connect::DEFAULT_URL
        } else {
            url.trim()
        };
        self.anki_connect_status = Some(format!("Connecting to {shown_url}…"));
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { test_anki_connect_blocking(&url, &key) })
                .await;
            let _ = this.update(cx, |app, cx| {
                match res {
                    Ok((ver, decks)) => {
                        app.anki_connect_status = Some(format!(
                            "Connected (v{ver}) · {} decks available",
                            decks.len()
                        ));
                    }
                    Err(e) => {
                        app.anki_connect_status = Some(e);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn import_word_list_dialog(&mut self, cx: &mut Context<Self>) {
        let lang = self.vocab_lang;
        cx.spawn(async move |this, cx| {
            let picked = rfd::AsyncFileDialog::new()
                .add_filter("Word lists (TXT, CSV)", &["txt", "csv"])
                .pick_files()
                .await;
            let Some(handles) = picked else {
                return;
            };
            let paths: Vec<std::path::PathBuf> = handles
                .into_iter()
                .map(|h| h.path().to_path_buf())
                .collect();
            let parsed = cx
                .background_executor()
                .spawn(async move {
                    let mut lists = Vec::with_capacity(paths.len());
                    for path in paths {
                        let wl = hanstat::known::read_list_for(lang, &path)?;
                        lists.push(wl);
                    }
                    Ok::<_, String>(lists)
                })
                .await;
            let _ = this.update(cx, |app, cx| match parsed {
                Ok(lists) if !lists.is_empty() => {
                    let imported_files = lists.len();
                    let mut total_words = 0usize;
                    for wl in lists {
                        total_words += wl.words.len();
                        let target = match app.store.known.lang_words_mut(lang) {
                            Some(lw) => &mut lw.lists,
                            None => &mut app.store.known.lists,
                        };
                        target.retain(|l| l.path != wl.path);
                        target.push(wl);
                    }
                    let _ = app.store.known.save();
                    app.trigger_library_recompute(cx);
                    app.push_toast(
                        format!("Imported {total_words} words from {imported_files} list(s)"),
                        cx,
                    );
                }
                Ok(_) => {}
                Err(e) => app.push_toast(e, cx),
            });
        })
        .detach();
    }

    pub fn open_folder_in_os(path: &std::path::Path) {
        #[cfg(windows)]
        let _ = std::process::Command::new("explorer").arg(path).spawn();
        #[cfg(target_os = "macos")]
        let _ = std::process::Command::new("open").arg(path).spawn();
        #[cfg(target_os = "linux")]
        let _ = std::process::Command::new("xdg-open").arg(path).spawn();
    }

    fn data_dir_busy_reason(&self) -> Option<&'static str> {
        if self.model_downloading.is_some() {
            Some("Wait for the model download to finish before moving the data folder.")
        } else if self.dropbox_syncing || self.dropbox_cloud_busy_id.is_some() {
            Some("Wait for Dropbox sync to finish before moving the data folder.")
        } else if self.book_analyzing || self.batch_status.is_some() {
            Some("Wait for book analysis to finish before moving the data folder.")
        } else if self.style_rater.is_some() {
            Some("Wait for writing-style rating to finish before moving the data folder.")
        } else if self.dict_importing
            || self.dict_checking_updates
            || !self.dict_updating_ids.is_empty()
        {
            Some("Wait for dictionary imports and updates to finish before moving the data folder.")
        } else if self.vd_busy {
            Some("Wait for voice synthesis to finish before moving the data folder.")
        } else if self.update_installing {
            Some("Wait for the update install to finish before moving the data folder.")
        } else if self.du_loading
            || !self.du_downloading.is_empty()
            || self.slow_loading
            || self.jj_loading
            || self.jj_downloading
            || self.jj_signing_in
        {
            Some("Wait for the catalogue operation to finish before moving the data folder.")
        } else {
            None
        }
    }

    /// Open a native folder picker to choose a custom data folder and move all
    /// existing data there.
    pub fn choose_custom_data_dir(&mut self, cx: &mut Context<Self>) {
        if self.data_dir_moving.is_some() {
            return;
        }
        if let Some(reason) = self.data_dir_busy_reason() {
            self.data_dir_error = Some(reason.to_owned());
            self.push_toast(reason, cx);
            cx.notify();
            return;
        }
        let current = hanstat::models::app_dir();
        let initial_dir = current
            .parent()
            .filter(|p| p.is_dir())
            .map(std::path::Path::to_path_buf);
        cx.spawn(async move |this, cx| {
            let mut dialog = rfd::AsyncFileDialog::new().set_title("Choose custom data folder");
            if let Some(dir) = initial_dir {
                dialog = dialog.set_directory(dir);
            }
            let Some(handle) = dialog.pick_folder().await else {
                return;
            };
            let picked = handle.path().to_path_buf();
            let _ = this.update(cx, |app, cx| {
                app.begin_data_dir_move(picked, cx);
            });
        })
        .detach();
    }

    /// Move all existing data back to the default OS app data folder and clear
    /// the custom data folder override.
    pub fn reset_custom_data_dir(&mut self, cx: &mut Context<Self>) {
        if !hanstat::data_dir::is_custom() {
            return;
        }
        self.begin_data_dir_move(hanstat::data_dir::default_app_dir(), cx);
    }

    fn reload_dict_engine_bg(&mut self, cx: &mut Context<Self>) {
        let freq_sort = self.dict_engine.config.freq_sort.clone();
        cx.spawn(async move |this, cx| {
            let loaded =
                cx.background_executor()
                    .spawn(async move {
                        crate::dict_popup::load_dict_engine_blocking(freq_sort.as_deref())
                    })
                    .await;
            let _ = this.update(cx, |app, cx| {
                app.dict_engine.install_loaded(loaded);
                app.notify_dict_popup(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn begin_data_dir_move(&mut self, target: std::path::PathBuf, cx: &mut Context<Self>) {
        if self.data_dir_moving.is_some() {
            return;
        }
        if let Some(reason) = self.data_dir_busy_reason() {
            self.data_dir_error = Some(reason.to_owned());
            self.push_toast(reason, cx);
            cx.notify();
            return;
        }
        if hanstat::data_dir::same_path(&target, &hanstat::models::app_dir()) {
            self.data_dir_error = None;
            self.push_toast("That is already the active data folder", cx);
            cx.notify();
            return;
        }

        self.data_dir_error = None;
        self.data_dir_moving = Some(DataDirMoveState {
            target: target.clone(),
            progress: hanstat::data_dir::MoveProgress::default(),
        });

        // Quiesce active I/O and release open file handles (EPUBs, memory-mapped
        // dictionaries, LAN server) before transferring files on disk.
        self.tts.stop();
        self.save_reading_position();
        self.flush_reading_session();
        if self.comic.is_some() {
            self.exit_comic(cx);
        }
        let reopen_book_id = self.store.open_book.as_ref().map(|b| b.id.clone());
        self.store.open_book = None;
        self.lan_server = None;
        self.dict_engine.unload();
        self.close_all_popups();
        cx.notify();

        let shared_prog = std::sync::Arc::new(std::sync::Mutex::new(
            hanstat::data_dir::MoveProgress::default(),
        ));
        let done_flag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let prog_bg = std::sync::Arc::clone(&shared_prog);
        let prog_poll = std::sync::Arc::clone(&shared_prog);
        let done_poll = std::sync::Arc::clone(&done_flag);

        cx.spawn(async move |this, cx| {
            let poller = cx.spawn({
                let this = this.clone();
                async move |cx| {
                    while !done_poll.load(std::sync::atomic::Ordering::Acquire) {
                        cx.background_executor()
                            .timer(Duration::from_millis(100))
                            .await;
                        let snap = prog_poll.lock().ok().map(|g| g.clone());
                        if let Some(p) = snap {
                            let ok = this.update(cx, |app, cx| {
                                if let Some(st) = &mut app.data_dir_moving
                                    && st.progress != p
                                {
                                    st.progress = p;
                                    cx.notify();
                                }
                            });
                            if ok.is_err() {
                                break;
                            }
                        }
                    }
                }
            });

            let res = cx
                .background_executor()
                .spawn(async move {
                    // A LAN sync that was cut off just now may still be ending.
                    let _turn = loop {
                        match hanstat::android_lan_core::transport::Turn::try_take() {
                            Some(turn) => break turn,
                            None => std::thread::sleep(Duration::from_millis(100)),
                        }
                    };
                    hanstat::saver::flush();
                    hanstat::reading_stats::close_connection();
                    hanstat::tts_core::local::shutdown();
                    hanstat::llm::shutdown();
                    hanstat::ocr::shutdown();
                    hanstat::data_dir::migrate_to(&target, |p| {
                        if let Ok(mut g) = prog_bg.lock() {
                            *g = p.clone();
                        }
                    })
                })
                .await;

            done_flag.store(true, std::sync::atomic::Ordering::Release);
            drop(poller);

            let _ = this.update(cx, |app, cx| {
                app.data_dir_moving = None;
                match res {
                    Ok(moved) => {
                        hanstat::reading_stats::reload_from_disk();
                        let old_covers = std::mem::take(&mut app.store.covers);
                        app.store = YeduStore::load();
                        app.store.covers = old_covers;
                        app.plan_settings = app.store.plan_settings.clone();
                        app.bookmarks = crate::reader_state::BookmarksStore::load();
                        app.reader_prefs = crate::reader_state::ReaderPrefs::load();
                        app.custom_themes = crate::theme::load_custom_themes();
                        app.mascot_custom_lines = load_custom_lines();
                        app.dropbox_config = load_dropbox_config();
                        crate::sync_status::reload();
                        app.reader_fonts_scanned = false;
                        app.scan_reader_fonts_async(cx);
                        #[cfg(feature = "lastingtales")]
                        {
                            app.lt.store = hanstat::lastingtales::store::Store::load();
                        }
                        let tts_cfg = crate::tts_engine::TtsConfig::load();
                        app.tts_pause_for_popup = tts_cfg.pause_for_popup;
                        app.tts.apply_loaded_config(tts_cfg);
                        app.dict_engine.config = crate::dict_popup::PopupConfig::load();
                        app.dict_engine.modifier = app.dict_engine.config.lookup_key;
                        app.reload_dict_engine_bg(cx);
                        app.init_lan_sync_async(cx);
                        app.load_missing_covers_async(cx);
                        app.trigger_library_recompute(cx);
                        app.reload_comics(None, cx);
                        if app.route == Route::Reader
                            && let Some(bid) = reopen_book_id
                        {
                            app.open_book_in_reader(&bid, cx);
                        }
                        if !moved.cleanup_warnings.is_empty() {
                            app.data_dir_error = Some(format!(
                                "Data moved, but some old files could not be removed:\n{}",
                                moved.cleanup_warnings.join("\n")
                            ));
                        } else {
                            app.data_dir_error = None;
                        }
                        let msg = if moved.is_custom {
                            format!("Data folder moved to {}", moved.new_dir.display())
                        } else {
                            format!("Data folder reset to default ({})", moved.new_dir.display())
                        };
                        app.push_toast(msg, cx);
                    }
                    Err(err) => {
                        app.data_dir_error = Some(err.clone());
                        app.reload_dict_engine_bg(cx);
                        app.init_lan_sync_async(cx);
                        if app.route == Route::Reader
                            && let Some(bid) = reopen_book_id
                        {
                            app.open_book_in_reader(&bid, cx);
                        }
                        app.push_toast(format!("Could not move data folder: {err}"), cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn download_model_bg(
        &mut self,
        model: &'static hanstat::models::Model,
        cx: &mut Context<Self>,
    ) {
        self.download_models_bg(vec![model], cx);
    }

    /// One after the other; a failure drops the rest.
    pub fn download_models_bg(
        &mut self,
        mut models: Vec<&'static hanstat::models::Model>,
        cx: &mut Context<Self>,
    ) {
        if self.model_downloading.is_some() || models.is_empty() {
            return;
        }
        let model = models.remove(0);
        let title = model.title.to_owned();
        self.model_downloading = Some(title.clone());
        self.push_toast(format!("Downloading {title}…"), cx);
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { model.ensure(&|_, _| {}) })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.model_downloading = None;
                app.tts.config.local_models_ready = hanstat::models::QWEN_TTS.is_cached()
                    && hanstat::models::QWEN_TTS_MODEL.is_cached()
                    && hanstat::models::QWEN_TTS_CODEC.is_cached();
                match res {
                    Ok(_) => {
                        app.push_toast(format!("Downloaded {title}"), cx);
                        if hanstat::models::FONT_DOWNLOADS
                            .iter()
                            .any(|f| f.model.id == model.id)
                        {
                            app.scan_reader_fonts_async(cx);
                        }
                        let upgraded_lang = if model.id == hanstat::models::LTP.id {
                            Some(Lang::Zh)
                        } else if hanstat::models::KIWI
                            .as_ref()
                            .is_some_and(|k| k.id == model.id)
                        {
                            Some(Lang::Ko)
                        } else if model.id == hanstat::models::SUDACHI.id {
                            Some(Lang::Ja)
                        } else {
                            None
                        };
                        if let Some(lang) = upgraded_lang {
                            crate::reader_state::invalidate_word_mark_cache();
                            if app.store.open_book.as_ref().is_some_and(|b| b.lang == lang) {
                                app.trigger_book_analysis(cx);
                            }
                            app.trigger_library_recompute(cx);
                        }
                        if hanstat::models::is_ocr(model) && models.is_empty() {
                            app.comic_engine_changed();
                        }
                        app.download_models_bg(models, cx);
                    }
                    Err(e) => app.push_toast(format!("Download failed: {e}"), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn delete_model_now(
        &mut self,
        model: &'static hanstat::models::Model,
        cx: &mut Context<Self>,
    ) {
        if hanstat::models::is_ocr(model) {
            hanstat::ocr::shutdown();
        }
        match model.delete() {
            Ok(()) => {
                self.tts.config.local_models_ready = hanstat::models::QWEN_TTS.is_cached()
                    && hanstat::models::QWEN_TTS_MODEL.is_cached()
                    && hanstat::models::QWEN_TTS_CODEC.is_cached();
                self.push_toast(format!("Removed {}", model.title), cx);
                if hanstat::models::FONT_DOWNLOADS
                    .iter()
                    .any(|f| f.model.id == model.id)
                {
                    self.scan_reader_fonts_async(cx);
                }
            }
            Err(e) => self.push_toast(format!("Delete failed: {e}"), cx),
        }
    }

    pub fn check_for_updates_bg(&mut self, cx: &mut Context<Self>) {
        self.check_for_updates_inner(false, cx);
    }

    fn check_for_updates_inner(&mut self, silent: bool, cx: &mut Context<Self>) {
        if self.update_installing || self.update_checking {
            return;
        }
        self.update_checking = true;
        if !silent {
            self.update_status = Some("Checking GitHub Releases…".to_owned());
            self.pending_update = None;
            cx.notify();
        }
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { hanstat::update::check() })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.update_checking = false;
                match res {
                    Ok(Some(rel)) => {
                        if let Some((installed_ver, installed_tag)) = &app.installed_update
                            && rel.version <= *installed_ver
                        {
                            app.pending_update = None;
                            app.update_status = Some(format!(
                                "Installed {}! Restart 夜读 to launch the new version.",
                                format_update_tag(installed_tag)
                            ));
                        } else {
                            app.update_status = Some(format!(
                                "Update available: {} (current v{}) — {:.1} MB",
                                format_update_tag(&rel.tag),
                                hanstat::update::version_string(),
                                rel.size as f64 / (1024.0 * 1024.0)
                            ));
                            app.pending_update = Some(rel);
                        }
                    }
                    Ok(None) => {
                        app.pending_update = None;
                        if !silent {
                            if let Some((_, installed_tag)) = &app.installed_update {
                                app.update_status = Some(format!(
                                    "Installed {}! Restart 夜读 to launch the new version.",
                                    format_update_tag(installed_tag)
                                ));
                            } else {
                                app.update_status = Some(format!(
                                    "Up to date (v{})",
                                    hanstat::update::version_string()
                                ));
                            }
                        }
                    }
                    Err(e) => {
                        if !silent {
                            app.update_status = Some(format!("Update check failed: {e}"));
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn install_pending_update_bg(&mut self, restart_after: bool, cx: &mut Context<Self>) {
        if self.update_installing {
            if restart_after && !self.update_restart_after {
                self.update_restart_after = true;
                cx.notify();
            }
            return;
        }
        let Some(rel) = self.pending_update.clone() else {
            return;
        };
        if let Some(reason) = hanstat::update::disabled_reason() {
            self.update_status = Some(reason);
            cx.notify();
            return;
        }
        let tag = rel.tag.clone();
        let vtag = format_update_tag(&tag);
        let total_size = rel.size;
        self.update_installing = true;
        self.update_restart_after = restart_after;
        self.update_install_stage = Some(UpdateInstallStage::Downloading {
            done: 0,
            total: total_size,
        });
        self.update_status = Some(format!("Downloading {vtag}…"));
        cx.notify();

        let prog_done = Arc::new(AtomicU64::new(0));
        let prog_total = Arc::new(AtomicU64::new(total_size));
        let prog_phase = Arc::new(AtomicU8::new(0)); // 0 = downloading, 1 = installing

        // Poll atomic download/install progress at <=10 Hz while the background job runs.
        {
            let prog_done = prog_done.clone();
            let prog_total = prog_total.clone();
            let prog_phase = prog_phase.clone();
            let vtag = vtag.clone();
            cx.spawn(async move |this, cx| {
                let mut last_stage: Option<UpdateInstallStage> = None;
                loop {
                    cx.background_executor()
                        .timer(Duration::from_millis(100))
                        .await;
                    let stage = if prog_phase.load(Ordering::Relaxed) == 0 {
                        UpdateInstallStage::Downloading {
                            done: prog_done.load(Ordering::Relaxed),
                            total: prog_total.load(Ordering::Relaxed),
                        }
                    } else {
                        UpdateInstallStage::Installing
                    };
                    let keep_going = this
                        .update(cx, |app, cx| {
                            if !app.update_installing {
                                return false;
                            }
                            if last_stage != Some(stage) {
                                last_stage = Some(stage);
                                app.update_install_stage = Some(stage);
                                app.update_status = Some(match stage {
                                    UpdateInstallStage::Downloading { done, total }
                                        if total > 0 =>
                                    {
                                        let pct =
                                            ((done as f64 / total as f64) * 100.0).round() as u32;
                                        format!(
                                            "Downloading {vtag}… {:.1} / {:.1} MB ({pct}%)",
                                            done as f64 / (1024.0 * 1024.0),
                                            total as f64 / (1024.0 * 1024.0),
                                        )
                                    }
                                    UpdateInstallStage::Downloading { .. } => {
                                        format!("Downloading {vtag}…")
                                    }
                                    UpdateInstallStage::Installing => {
                                        format!("Installing {vtag}…")
                                    }
                                });
                                cx.notify();
                            }
                            true
                        })
                        .unwrap_or(false);
                    if !keep_going {
                        break;
                    }
                }
            })
            .detach();
        }

        cx.spawn(async move |this, cx| {
            let rel_version = rel.version;
            let res = cx
                .background_executor()
                .spawn(async move {
                    let zip = hanstat::update::download(&rel, &|done, total| {
                        prog_done.store(done, Ordering::Relaxed);
                        prog_total.store(total, Ordering::Relaxed);
                    })?;
                    prog_phase.store(1, Ordering::Relaxed);
                    hanstat::update::install_here(&zip)
                })
                .await;

            let restart_args: Option<&'static [&'static str]> = this
                .update(cx, |app, cx| {
                    app.update_installing = false;
                    app.update_install_stage = None;
                    let should_restart = std::mem::take(&mut app.update_restart_after);
                    match res {
                        Ok(()) => {
                            app.pending_update = None;
                            app.installed_update = Some((rel_version, tag.clone()));
                            app.update_status = Some(format!(
                                "Installed {vtag}! Restart 夜读 to launch the new version."
                            ));
                            if should_restart {
                                app.open_menu = None;
                                Some(app.restart_launch_args())
                            } else {
                                app.push_toast(
                                    format!(
                                        "Update {vtag} installed — click the version bar to restart"
                                    ),
                                    cx,
                                );
                                cx.notify();
                                None
                            }
                        }
                        Err(e) => {
                            app.update_status = Some(format!("Install failed: {e}"));
                            app.push_toast(format!("Update install failed: {e}"), cx);
                            cx.notify();
                            None
                        }
                    }
                })
                .unwrap_or(None);

            if let Some(args) = restart_args {
                // Persist window bounds outside the `YeduApp` entity borrow to avoid re-entrancy.
                let _ = cx.update(|cx| {
                    for handle in cx.windows() {
                        let _ = handle.update(cx, |_, win, _| {
                            crate::store::persist_window_bounds(win);
                        });
                    }
                });
                let _ = this.update(cx, |app, cx| {
                    app.finish_restart(args, cx);
                });
            }
        })
        .detach();
    }

    fn restart_launch_args(&self) -> &'static [&'static str] {
        match self.route {
            Route::Library => &["--tab", "library"],
            Route::Comics => &["--tab", "comics"],
            _ => &[],
        }
    }

    pub fn restart_app(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_menu = None;
        crate::store::persist_window_bounds(window);
        let args = self.restart_launch_args();
        self.finish_restart(args, cx);
    }

    fn finish_restart(&mut self, args: &[&str], cx: &mut Context<Self>) {
        self.tts.stop();
        self.save_reading_position();
        if let Some(save) = self.comic_place() {
            save();
        }
        self.flush_reading_session();
        hanstat::reading_stats::flush();
        hanstat::saver::flush();
        hanstat::tts_core::local::shutdown();
        hanstat::llm::shutdown();
        hanstat::ocr::shutdown();
        self.lan_server = None;

        match hanstat::update::relaunch(args) {
            Ok(()) => {
                cx.quit();
            }
            Err(e) => {
                self.update_status = Some(format!("Restart failed: {e}"));
                self.push_toast(format!("Restart failed: {e}"), cx);
                cx.notify();
            }
        }
    }

    pub fn start_style_rating_bg(&mut self, cx: &mut Context<Self>) {
        self.start_style_rating_bg_inner(false, cx);
    }

    fn start_style_rating_bg_inner(&mut self, silent: bool, cx: &mut Context<Self>) {
        if self.style_rater.is_some() {
            return;
        }
        let (style_store, _) = hanstat::style::Store::load();
        let hist_path = hanstat::history::History::path();
        let books_dir = hanstat::books::dir_in(&hist_path);
        let jobs: Vec<hanstat::style::Job> = self
            .store
            .books
            .iter()
            .filter(|b| style_store.get_for(&b.id, b.lang).is_none())
            .filter_map(|b| {
                let path =
                    hanstat::books::stored(&books_dir, &b.id).unwrap_or_else(|| b.path.clone());
                path.is_file().then(|| hanstat::style::Job {
                    id: b.id.clone(),
                    path,
                    title: b.title.clone(),
                    lang: b.lang,
                })
            })
            .collect();
        if jobs.is_empty() {
            if !silent {
                self.push_toast("All books in your library are already rated", cx);
            }
            return;
        }
        let n = jobs.len();
        let rater = hanstat::style::Rater::new(|| {});
        for job in jobs {
            rater.push(job, false);
        }
        self.style_rater = Some(rater);
        self.style_rater_status = Some(format!("Queued {n} book(s) for Qwen3.5-4B style rating…"));
        if !silent {
            self.push_toast(
                format!("Started AI writing-style rating for {n} book(s)"),
                cx,
            );
        }
    }

    pub fn stop_style_rating(&mut self, cx: &mut Context<Self>) {
        self.style_rater = None;
        self.style_rater_status = Some("Style rating stopped".to_owned());
        self.push_toast("Stopped writing-style rating", cx);
    }

    pub fn poll_style_rater(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(rater) = self.style_rater.as_ref() else {
            return false;
        };
        let outcomes = rater.take();
        let phase = rater.phase();
        let pending = rater.pending();
        let mut changed = false;

        if !outcomes.is_empty() {
            let (mut style_store, _) = hanstat::style::Store::load();
            let mut rated_n = 0usize;
            for out in outcomes {
                if let hanstat::style::Outcome::Rated(id, rating) = out {
                    style_store.insert(id, rating);
                    rated_n += 1;
                }
            }
            if rated_n > 0 {
                let _ = style_store.save();
                crate::views::modals::invalidate_style_store_cache();
                if pending == 0 || self.style_recompute_at.elapsed() >= Duration::from_secs(3) {
                    self.style_recompute_at = Instant::now();
                    self.trigger_library_recompute(cx);
                }
            }
            changed = true;
        }

        let next_status = match phase {
            hanstat::style::Phase::Idle if pending == 0 => {
                self.style_rater = None;
                Some("Finished rating queued books".to_owned())
            }
            hanstat::style::Phase::Idle => Some(format!("{pending} book(s) queued…")),
            hanstat::style::Phase::Downloading { done, total } => {
                let pct = if total > 0 {
                    (done as f64 / total as f64 * 100.0).min(100.0)
                } else {
                    0.0
                };
                Some(format!("Downloading Qwen3.5-4B ({pct:.0}%)…"))
            }
            hanstat::style::Phase::WaitingForMemory(w) => Some(format!("Waiting for memory: {w}")),
            hanstat::style::Phase::Starting => Some("Starting local llama.cpp server…".to_owned()),
            hanstat::style::Phase::Rating { title, left } => {
                Some(format!("Rating “{title}” ({left} remaining)…"))
            }
            hanstat::style::Phase::Failed(e) => {
                self.style_rater = None;
                Some(format!("Failed: {e}"))
            }
            hanstat::style::Phase::Paused(w) => Some(w),
        };
        if self.style_rater_status != next_status {
            self.style_rater_status = next_status;
            changed = true;
        }
        changed
    }

    pub fn add_custom_mascot_line_bg(&mut self, cx: &mut Context<Self>) {
        if self.mascot_line_busy {
            return;
        }
        let text = self.mascot_line_input.read(cx).value.trim().to_owned();
        if text.is_empty() {
            self.push_toast("Enter a quote line first", cx);
            return;
        }
        let synth = self.mascot_line_synth;
        let tts_cfg = self.tts.config.clone();
        self.mascot_line_busy = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { add_custom_line_blocking(text, synth, &tts_cfg) })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.mascot_line_busy = false;
                match res {
                    Ok((line, warn)) => {
                        app.mascot_line_input.update(cx, |i, cx| {
                            i.set_value("");
                            cx.notify();
                        });
                        app.mascot_custom_lines = load_custom_lines();
                        if let Some(w) = warn {
                            app.push_toast(
                                format!("Added mascot line (text only — synthesis failed: {w})"),
                                cx,
                            );
                        } else {
                            app.push_toast(format!("Added mascot line ({})", line.voice_label), cx);
                        }
                    }
                    Err(e) => app.push_toast(e, cx),
                }
            });
        })
        .detach();
    }

    pub fn delete_custom_mascot_line(&mut self, id: &str, cx: &mut Context<Self>) {
        let _ = delete_custom_line(id);
        self.mascot_custom_lines = load_custom_lines();
        self.push_toast("Removed custom mascot line", cx);
    }

    pub fn check_goal_celebration(&mut self, cx: &mut Context<Self>) -> bool {
        let now_met = if let Some(goal) = self.store.summary.goal {
            let today = self
                .store
                .summary
                .days
                .get(&self.store.summary.today)
                .copied()
                .unwrap_or_default();
            let goal_listening = self.store.summary.goal_listening;
            let base_secs = if goal_listening {
                today.read_secs + today.listen_secs
            } else {
                today.read_secs
            };
            let base_chars = if goal_listening {
                today.read_chars + today.listen_chars
            } else {
                today.read_chars
            };
            let live_secs = self.reader_timer.unflushed_read_secs()
                + if goal_listening {
                    (self.reader_timer.listen_secs - self.reader_timer.flushed_totals.listen_secs)
                        .max(0.0)
                } else {
                    0.0
                };
            let live_chars = self.reader_timer.unflushed_read_chars()
                + if goal_listening {
                    self.reader_timer
                        .listen_chars
                        .saturating_sub(self.reader_timer.flushed_totals.listen_chars)
                } else {
                    0
                };
            let mins_ok =
                goal.minutes == 0 || (base_secs + live_secs) >= f64::from(goal.minutes) * 60.0;
            let chars_ok = goal.chars == 0 || (base_chars + live_chars) >= goal.chars;
            (goal.minutes > 0 || goal.chars > 0) && mins_ok && chars_ok
        } else {
            false
        };

        if now_met && !self.goal_was_met {
            self.goal_was_met = true;
            let (glow, sound, gs_voice, gs_text, gs_made) = rs::with(|st| {
                (
                    st.settings.goal_glow,
                    st.settings.goal_sound,
                    st.settings.goal_sound_voice.clone(),
                    st.settings.goal_sound_text.clone(),
                    st.settings.goal_sound_made.clone(),
                )
            });
            if glow {
                self.goal_celebrate_until = Some(Instant::now() + Duration::from_secs(5));
            }
            let (cheer_text, cheer_secs, cheer_voice) = play_goal_met_voice(
                self.store.settings.mascot_design,
                gs_voice.as_deref(),
                &gs_text,
                &gs_made,
                sound,
            );
            if sound && self.tts.is_playing() {
                self.tts.set_goal_sound_pause(true);
                let dur_s = if cheer_secs > 0.2 {
                    (cheer_secs + 0.35).clamp(1.2, 12.0)
                } else {
                    2.0
                };
                self.goal_sound_resume_at = Some(Instant::now() + Duration::from_secs_f64(dur_s));
            }
            let settings = self.store.settings.clone();
            self.mascot_view.update(cx, |mv, cx| {
                mv.state
                    .trigger_cheer(cheer_text, cheer_secs, cheer_voice, &settings);
                cx.notify();
            });
            return true;
        } else if !now_met {
            self.goal_was_met = false;
        }
        false
    }

    /// One line about new achievements, spoken by the mascot when it is on.
    /// Nothing sounds while the daily goal is celebrated or a book is read aloud.
    pub fn tell_achievement(&mut self, say: String, cx: &mut Context<Self>) {
        let settings = self.store.settings.clone();
        let busy = self
            .goal_celebrate_until
            .is_some_and(|u| Instant::now() < u)
            || self.tts.is_playing()
            || self.active_modal.is_some()
            || self.is_reading();
        if !settings.mascot || busy {
            self.push_toast(say, cx);
        } else {
            let sound = rs::with(|st| st.settings.goal_sound);
            let (text, secs, voice) = achievement_cheer(
                settings.mascot_design,
                &self.mascot_custom_lines,
                &say,
                sound,
            );
            self.mascot_view.update(cx, |mv, cx| {
                mv.state.trigger_cheer(text, secs, voice, &settings);
                cx.notify();
            });
        }
        cx.notify();
    }

    pub fn shortcut_combo(&self, id: &str) -> String {
        if let Some(custom) = self.store.settings.shortcuts.get(id) {
            return custom.clone();
        }
        SHORTCUT_SPECS
            .iter()
            .find(|s| s.id == id)
            .map(|s| s.default_combo.to_owned())
            .unwrap_or_default()
    }

    pub fn reload_anki_info(&mut self, cx: &mut Context<Self>) {
        self.load_anki_info_async(cx);
        self.trigger_library_recompute(cx);
    }

    pub fn set_theme_mode(&mut self, mode: SavedTheme, cx: &mut Context<Self>) {
        self.open_menu = None;
        self.store.settings.theme = mode;
        let _ = self.store.settings.save();
        touch_sync_settings(&["app_appearance"]);
        self.apply_appearance();
        cx.notify();
    }

    fn apply_appearance(&mut self) {
        let mode = self.store.settings.theme;
        self.dark_mode = mode.is_dark(self.system_dark);
        // Keep the original Latte/Mocha pairing for existing users. The
        // additional app palettes do not overwrite a separate reader choice.
        if matches!(
            mode,
            SavedTheme::System | SavedTheme::Light | SavedTheme::Dark
        ) && matches!(
            self.reader_theme_id.as_str(),
            "catppuccin-mocha" | "catppuccin-latte"
        ) {
            let id = mode.palette_id(self.system_dark);
            if self.reader_theme_id != id {
                self.reader_theme_id = id.to_owned();
                self.save_reader_prefs();
            }
        }
    }

    /// Resolve and apply a user-supplied Anki `collection.anki2` path (or Anki profile/base folder).
    pub fn set_anki_collection_path(&mut self, raw: &str, cx: &mut Context<Self>) {
        let trimmed = raw.trim().trim_matches('"');
        if trimmed.is_empty() {
            self.clear_anki_collection_path(cx);
            return;
        }
        let candidate = std::path::PathBuf::from(trimmed);
        let resolved = if candidate.is_file() {
            Some(candidate)
        } else if candidate.is_dir() {
            let direct = candidate.join("collection.anki2");
            if direct.is_file() {
                Some(direct)
            } else {
                // If the user pointed at a custom Anki base folder (e.g. portable Anki2/),
                // look for a profile subfolder containing `collection.anki2`.
                std::fs::read_dir(&candidate).ok().and_then(|rd| {
                    let mut found: Vec<std::path::PathBuf> = rd
                        .flatten()
                        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
                        .map(|e| e.path().join("collection.anki2"))
                        .filter(|p| p.is_file())
                        .collect();
                    found.sort();
                    found.into_iter().next()
                })
            }
        } else {
            None
        };

        let Some(path) = resolved else {
            let msg = format!("No collection.anki2 found at “{trimmed}”");
            self.anki_error = Some(msg.clone());
            self.push_toast(msg, cx);
            return;
        };

        let (mut anki_s, _) = hanstat::anki::Settings::load();
        anki_s.collection = Some(path.clone());
        anki_s.enabled = true;
        let _ = anki_s.save();
        touch_sync_settings(&["anki_config"]);
        crate::views::vocab_modal::invalidate_anki_view_cache();
        self.anki_error = None;
        let disp = path.display().to_string();
        self.anki_path_input.update(cx, |inp, cx| {
            inp.set_value(disp);
            cx.notify();
        });
        self.reload_anki_info(cx);
        self.push_toast("Anki collection path updated", cx);
    }

    pub fn clear_anki_collection_path(&mut self, cx: &mut Context<Self>) {
        let (mut anki_s, _) = hanstat::anki::Settings::load();
        anki_s.collection = None;
        anki_s.enabled = false;
        let _ = anki_s.save();
        touch_sync_settings(&["anki_config"]);
        crate::views::vocab_modal::invalidate_anki_view_cache();
        self.anki_info = None;
        self.anki_error = None;
        self.anki_path_input.update(cx, |inp, cx| {
            inp.set_value("");
            cx.notify();
        });
        self.trigger_library_recompute(cx);
        self.push_toast(
            "Disconnected Anki (using built-in lists & manual tracking)",
            cx,
        );
    }

    pub fn browse_anki_collection(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let picked = rfd::AsyncFileDialog::new()
                .add_filter("Anki Collection (collection.anki2)", &["anki2"])
                .pick_file()
                .await;
            let Some(handle) = picked else {
                return;
            };
            let path = handle.path().to_path_buf();
            let _ = this.update(cx, |app, cx| {
                app.set_anki_collection_path(&path.to_string_lossy(), cx);
            });
        })
        .detach();
    }

    pub fn export_user_dict_dialog(&mut self, cx: &mut Context<Self>) {
        let lang = self.vocab_lang;
        let words: Vec<String> = if lang.is_zh() {
            hanstat::load_user_dict().0
        } else {
            self.store.known.lang_words_or_empty(lang).names.clone()
        };
        let default_name = if lang.is_zh() {
            "names-and-terms.txt".to_owned()
        } else {
            format!("{}-names.txt", lang.name().to_lowercase())
        };
        cx.spawn(async move |this, cx| {
            let picked = rfd::AsyncFileDialog::new()
                .set_file_name(default_name)
                .add_filter("Text file", &["txt"])
                .save_file()
                .await;
            let Some(handle) = picked else {
                return;
            };
            let path = handle.path().to_path_buf();
            let count = words.len();
            let body = words.join("\n");
            let res = cx
                .background_executor()
                .spawn(async move { std::fs::write(&path, body) })
                .await;
            let _ = this.update(cx, |app, cx| match res {
                Ok(()) => app.push_toast(format!("Exported {count} names"), cx),
                Err(e) => app.push_toast(format!("Export failed: {e}"), cx),
            });
        })
        .detach();
    }

    pub fn add_vocab_manual_word(&mut self, raw: &str, lang: Lang, cx: &mut Context<Self>) -> bool {
        let text = raw.trim().to_owned();
        if text.is_empty() {
            return false;
        }
        if !lang.is_zh() {
            self.store.known.mark_lang(lang, &text, true);
        } else {
            self.store.known.marked.retain(|w| w != &text);
            self.store.known.marked.push(text.clone());
            self.store.known.unknown.retain(|w| w != &text);
        }
        let _ = self.store.known.save();
        self.trigger_library_recompute(cx);
        self.push_toast(format!("Marked “{text}” known"), cx);
        true
    }

    pub fn add_vocab_name(&mut self, raw: &str, lang: Lang, cx: &mut Context<Self>) -> bool {
        let text = raw.trim().to_owned();
        if text.is_empty() {
            return false;
        }
        if !lang.is_zh() {
            let names = &mut self
                .store
                .known
                .lang_words_mut(lang)
                .expect("not Chinese")
                .names;
            if !names.contains(&text) {
                names.push(text.clone());
                let _ = self.store.known.save();
            }
        } else {
            let (mut cur, _) = hanstat::load_user_dict();
            if !cur.contains(&text) {
                cur.push(text.clone());
                let _ = hanstat::save_user_dict(&cur);
                crate::views::vocab_modal::invalidate_user_dict_cache();
            }
        }
        self.push_toast(format!("Added “{text}” to Names & terms"), cx);
        true
    }

    fn export_word_list_dialog(
        &mut self,
        words: Vec<String>,
        stem: String,
        as_csv: bool,
        kind_label: String,
        cx: &mut Context<Self>,
    ) {
        if words.is_empty() {
            return;
        }
        let ext = if as_csv { "csv" } else { "txt" };
        let default_name = format!("{stem}.{ext}");
        cx.spawn(async move |this, cx| {
            let dialog = rfd::AsyncFileDialog::new().set_file_name(&default_name);
            let dialog = if as_csv {
                dialog
                    .add_filter("CSV", &["csv"])
                    .add_filter("Text file", &["txt"])
            } else {
                dialog
                    .add_filter("Text file", &["txt"])
                    .add_filter("CSV", &["csv"])
            };
            let Some(handle) = dialog.save_file().await else {
                return;
            };
            let path = handle.path().to_path_buf();
            let write_csv = match path
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.to_ascii_lowercase())
                .as_deref()
            {
                Some("csv") => true,
                Some("txt") => false,
                _ => as_csv,
            };
            let count = words.len();
            let res = cx
                .background_executor()
                .spawn(async move {
                    let body = if write_csv {
                        hanstat::known::format_word_list_csv(&words)
                    } else {
                        hanstat::known::format_word_list_txt(&words)
                    };
                    std::fs::write(&path, body)
                })
                .await;
            let _ = this.update(cx, |app, cx| match res {
                Ok(()) => app.push_toast(
                    format!(
                        "Exported {} {kind_label} {}",
                        crate::store::fmt_int(count as u64),
                        if count == 1 { "word" } else { "words" }
                    ),
                    cx,
                ),
                Err(e) => app.push_toast(format!("Export failed: {e}"), cx),
            });
        })
        .detach();
    }

    pub fn export_manually_marked_dialog(
        &mut self,
        lang: Lang,
        unknown: bool,
        as_csv: bool,
        cx: &mut Context<Self>,
    ) {
        let known = &self.store.known;
        let words: Vec<String> = match (known.lang_words(lang), unknown) {
            (Some(lw), false) => lw.marked.clone(),
            (Some(lw), true) => lw.unknown.clone(),
            (None, false) if lang.is_zh() => known.marked.clone(),
            (None, true) if lang.is_zh() => known.unknown.clone(),
            (None, _) => Vec::new(),
        };
        let kind = if unknown { "unknown" } else { "known" };
        let stem = if lang.is_zh() {
            format!("manually-marked-{kind}")
        } else {
            format!("{}-manually-marked-{kind}", lang.name().to_lowercase())
        };
        self.export_word_list_dialog(words, stem, as_csv, format!("manually marked {kind}"), cx);
    }

    pub fn export_learned_reading_dialog(
        &mut self,
        lang: Lang,
        as_csv: bool,
        cx: &mut Context<Self>,
    ) {
        let words = self
            .store
            .known
            .learned_reading_words(lang, self.fold_trad_simp, true);
        let stem = if lang.is_zh() {
            "learned-from-reading".to_owned()
        } else {
            format!("{}-learned-from-reading", lang.name().to_lowercase())
        };
        self.export_word_list_dialog(words, stem, as_csv, "learned-from-reading".to_owned(), cx);
    }

    pub fn export_all_known_words_dialog(
        &mut self,
        lang: Lang,
        as_csv: bool,
        cx: &mut Context<Self>,
    ) {
        let known_snapshot = self.store.known.clone();
        let fold = lang.is_zh() && self.fold_trad_simp;
        let cached_knowledge = self.reader_knowledge[lang].clone();
        let stem = if lang.is_zh() {
            "known-words".to_owned()
        } else {
            format!("{}-known-words", lang.name().to_lowercase())
        };
        let ext = if as_csv { "csv" } else { "txt" };
        let default_name = format!("{stem}.{ext}");

        cx.spawn(async move |this, cx| {
            let dialog = rfd::AsyncFileDialog::new().set_file_name(&default_name);
            let dialog = if as_csv {
                dialog
                    .add_filter("CSV", &["csv"])
                    .add_filter("Text file", &["txt"])
            } else {
                dialog
                    .add_filter("Text file", &["txt"])
                    .add_filter("CSV", &["csv"])
            };
            let Some(handle) = dialog.save_file().await else {
                return;
            };
            let path = handle.path().to_path_buf();
            let write_csv = match path
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.to_ascii_lowercase())
                .as_deref()
            {
                Some("csv") => true,
                Some("txt") => false,
                _ => as_csv,
            };
            let res: Result<usize, String> = cx
                .background_executor()
                .spawn(async move {
                    let mut anki_words: Vec<String> = Vec::new();
                    let (anki_settings, _) = hanstat::anki::Settings::load();
                    if anki_settings.enabled
                        && let Some(col_path) = &anki_settings.collection
                        && col_path.is_file()
                    {
                        if !(lang.is_zh() && fold)
                            && let Some(k) = cached_knowledge.as_ref()
                        {
                            anki_words = k
                                .words
                                .iter()
                                .filter(|(_, st)| **st >= hanstat::anki::Status::Young)
                                .map(|(w, _)| w.clone())
                                .collect();
                        } else if let Ok(col) = hanstat::anki::Collection::open(col_path) {
                            let seg_words =
                                crate::stats_engine::user_words_for(lang, &known_snapshot);
                            let seg_kind = if lang.is_ko() {
                                hanstat::segment::SegmenterKind::Kiwi
                            } else if lang.is_ja() {
                                hanstat::segment::SegmenterKind::Sudachi
                            } else if lang.is_latin() {
                                hanstat::segment::SegmenterKind::European
                            } else if hanstat::segment::model_for(
                                hanstat::segment::SegmenterKind::Ltp,
                            )
                            .is_some_and(|m| m.is_cached())
                            {
                                hanstat::segment::SegmenterKind::Ltp
                            } else {
                                hanstat::segment::SegmenterKind::Jieba
                            };
                            let seg =
                                hanstat::anki::SegConfig::for_lang(seg_kind, lang, &seg_words);
                            // Keep original Traditional/Simplified spelling from Anki notes
                            // when exporting, then deduplicate against known.json via `fold`.
                            let mut export_anki = anki_settings.clone();
                            export_anki.match_across_scripts = false;
                            col.sort_sources(&mut export_anki);
                            if let Ok(ak) = col.knowledge(&export_anki, &seg) {
                                anki_words = ak
                                    .words
                                    .iter()
                                    .filter(|(_, st)| **st >= hanstat::anki::Status::Young)
                                    .map(|(w, _)| w.clone())
                                    .collect();
                            }
                        }
                        anki_words.sort_unstable();
                    }

                    let words = known_snapshot.known_words_for_export(lang, fold, &anki_words);
                    if words.is_empty() {
                        return Ok(0);
                    }
                    let count = words.len();
                    let body = if write_csv {
                        hanstat::known::format_word_list_csv(&words)
                    } else {
                        hanstat::known::format_word_list_txt(&words)
                    };
                    std::fs::write(&path, body).map_err(|e| e.to_string())?;
                    Ok(count)
                })
                .await;
            let _ = this.update(cx, |app, cx| match res {
                Ok(0) => app.push_toast("No known words to export", cx),
                Ok(count) => app.push_toast(
                    format!(
                        "Exported {} known {}",
                        crate::store::fmt_int(count as u64),
                        if count == 1 { "word" } else { "words" }
                    ),
                    cx,
                ),
                Err(e) => app.push_toast(format!("Export failed: {e}"), cx),
            });
        })
        .detach();
    }

    pub fn start_reader_tts_from_para(&mut self, start_para: usize, cx: &mut Context<Self>) {
        let Some(open) = &self.store.open_book else {
            return;
        };
        let ch_idx = open
            .current_chapter
            .min(open.chapters.len().saturating_sub(1));
        let ch = &open.chapters[ch_idx];
        let paras = ch.speakable_paragraphs(open.lang);
        let native = crate::tts_engine::NativeAudioCtx {
            book_path: open.path.clone(),
            epub: open.epub.clone(),
            spine_idx: ch.spine_idx,
            spine_href: ch.spine_href.clone(),
        };
        let book_id = open.id.clone();
        let lang = open.lang;
        let traditional = open.script_lang() == hanstat_reading_core::typeset::ScriptLang::ZhHant;
        self.tts.config.pause_for_popup = self.tts_pause_for_popup;
        self.tts.start_chapter(
            book_id,
            ch_idx,
            paras,
            PlaybackScope::From(start_para),
            lang,
            traditional,
            Some(native),
        );
        self.reader_tts_playing = self.tts.is_playing();
        cx.notify();
    }

    pub fn open_custom_theme_editor(&mut self, edit_id: Option<String>, cx: &mut Context<Self>) {
        let draft = if let Some(ref id) = edit_id
            && let Some(found) = self.custom_themes.iter().find(|t| &t.id == id)
        {
            found.clone()
        } else {
            let cur =
                crate::theme::resolve_reader_theme(&self.reader_theme_id, &self.custom_themes);
            let name = format!("Custom Theme {}", self.custom_themes.len() + 1);
            let id = crate::theme::make_custom_theme_id(&self.custom_themes, &name);
            crate::theme::CustomThemeSpec::from_reader_theme(&cur, &id, &name)
        };
        let name_val = draft.name.clone();
        let hex0 = draft.page.clone();
        self.custom_theme_draft = draft;
        self.custom_theme_editing_id = edit_id;
        self.custom_theme_active_slot = 0;
        self.custom_theme_name_input.update(cx, |inp, cx| {
            inp.value = name_val;
            cx.notify();
        });
        self.custom_theme_hex_input.update(cx, |inp, cx| {
            inp.value = hex0;
            cx.notify();
        });
        self.reader_aa_open = false;
        self.push_modal(ActiveModal::CustomThemeEditor);
        cx.notify();
    }

    pub fn custom_theme_slot_hex(&self, slot: usize) -> &str {
        let d = &self.custom_theme_draft;
        match slot {
            0 => &d.page,
            1 => &d.desk,
            2 => &d.bar,
            3 => &d.ink,
            4 => &d.text,
            5 => &d.subtle,
            6 => &d.muted,
            7 => &d.accent,
            8 => &d.yellow,
            9 => &d.cyan,
            10 => &d.words[0],
            11 => &d.words[1],
            12 => &d.words[2],
            13 => &d.words[3],
            14 => &d.words[4],
            15 => &d.red,
            16 => &d.orange,
            _ => &d.page,
        }
    }

    pub fn set_custom_theme_slot_hex(&mut self, slot: usize, hex: String) {
        let d = &mut self.custom_theme_draft;
        match slot {
            0 => d.page = hex,
            1 => d.desk = hex,
            2 => d.bar = hex,
            3 => d.ink = hex,
            4 => d.text = hex,
            5 => d.subtle = hex,
            6 => d.muted = hex,
            7 => d.accent = hex,
            8 => d.yellow = hex,
            9 => d.cyan = hex,
            10 => d.words[0] = hex,
            11 => d.words[1] = hex,
            12 => d.words[2] = hex,
            13 => d.words[3] = hex,
            14 => d.words[4] = hex,
            15 => d.red = hex,
            16 => d.orange = hex,
            _ => {}
        }
    }

    pub fn save_custom_theme_draft(&mut self, cx: &mut Context<Self>) {
        let mut draft = self.custom_theme_draft.clone();
        if draft.name.trim().is_empty() {
            draft.name = "Custom Theme".to_owned();
        }
        if let Some(ref edit_id) = self.custom_theme_editing_id
            && let Some(pos) = self.custom_themes.iter().position(|t| &t.id == edit_id)
        {
            draft.id = edit_id.clone();
            self.custom_themes[pos] = draft.clone();
        } else {
            draft.id = crate::theme::make_custom_theme_id(&self.custom_themes, &draft.name);
            self.custom_themes.push(draft.clone());
        }
        match crate::theme::save_custom_themes(&self.custom_themes) {
            Ok(()) => {
                self.reader_theme_id = draft.id.clone();
                self.save_reader_prefs();
                self.active_modal = None;
                self.push_toast(format!("Saved custom theme “{}”", draft.name), cx);
            }
            Err(e) => self.push_toast(e, cx),
        }
    }

    pub fn delete_custom_theme(&mut self, id: &str, cx: &mut Context<Self>) {
        self.custom_themes.retain(|t| t.id != id);
        let _ = crate::theme::save_custom_themes(&self.custom_themes);
        if self.reader_theme_id == id {
            self.reader_theme_id = "catppuccin-mocha".to_owned();
            self.save_reader_prefs();
        }
        self.active_modal = None;
        self.push_toast("Deleted custom theme", cx);
    }

    pub fn finish_open_book(&mut self, cx: &mut Context<Self>) {
        if let Some(open) = &self.store.open_book {
            self.open_reading_dates(vec![open.id.clone()], false, true, cx);
        }
    }

    pub fn toggle_reader_tts(&mut self, cx: &mut Context<Self>) {
        self.stop_voice_preview();
        if self.tts.is_active() {
            self.tts.toggle_pause();
            self.reader_tts_playing = self.tts.is_playing();
            cx.notify();
            return;
        }
        let Some(open) = &self.store.open_book else {
            return;
        };
        let ch_idx = open
            .current_chapter
            .min(open.chapters.len().saturating_sub(1));
        let book_id = open.id.clone();
        let lang = open.lang;
        let traditional = open.script_lang() == hanstat_reading_core::typeset::ScriptLang::ZhHant;
        self.tts.config.pause_for_popup = self.tts_pause_for_popup;

        if self.reader_layout == ReaderLayoutMode::VisualNovel {
            self.ensure_vn_slides();
            let (cur_slide, native) = self
                .store
                .open_book
                .as_ref()
                .map(|b| {
                    let ch = &b.chapters[ch_idx];
                    (
                        b.current_page
                            .min(self.vn_slides_cache.len().saturating_sub(1)),
                        crate::tts_engine::NativeAudioCtx {
                            book_path: b.path.clone(),
                            epub: b.epub.clone(),
                            spine_idx: ch.spine_idx,
                            spine_href: ch.spine_href.clone(),
                        },
                    )
                })
                .unwrap_or((0, crate::tts_engine::NativeAudioCtx::default()));
            if self.reader_prefs.vn.voice_on_step {
                self.vn_speak_slide_idx(cur_slide, cx);
                return;
            }
            let slide_texts: Vec<String> = self
                .vn_slides_cache
                .iter()
                .map(|s| s.text().unwrap_or("").to_owned())
                .collect();
            self.tts.start_chapter(
                book_id,
                ch_idx,
                slide_texts,
                PlaybackScope::From(cur_slide),
                lang,
                traditional,
                Some(native),
            );
            self.reader_tts_playing = self.tts.is_playing();
            cx.notify();
            return;
        }

        let ch = &open.chapters[ch_idx];
        let start_para = match self.reader_layout {
            ReaderLayoutMode::ContinuousScroll => self
                .reader_scroll_list
                .as_ref()
                .map(|(_, ls)| {
                    let top_ix = ls.logical_scroll_top().item_ix.saturating_sub(1);
                    ch.blocks
                        .iter()
                        .skip(top_ix)
                        .find_map(|b| match b {
                            crate::store::ChapterBlock::Paragraph { para_idx, .. } => {
                                Some(*para_idx)
                            }
                            _ => None,
                        })
                        .unwrap_or(0)
                })
                .unwrap_or(0),
            ReaderLayoutMode::Vertical => self
                .last_vertical_para_pages
                .iter()
                .find(|(_, pg)| *pg == open.current_page)
                .map(|(p, _)| *p)
                .unwrap_or(0),
            _ => self
                .reader_pages_cache
                .get(open.current_page)
                .and_then(|p| {
                    p.items.iter().find_map(|it| match it {
                        crate::reader_state::PageItem::Paragraph {
                            para_idx, spoiler, ..
                        } if !*spoiler => Some(*para_idx),
                        _ => None,
                    })
                })
                .unwrap_or(0),
        };
        let paras = ch.speakable_paragraphs(lang);
        let native = crate::tts_engine::NativeAudioCtx {
            book_path: open.path.clone(),
            epub: open.epub.clone(),
            spine_idx: ch.spine_idx,
            spine_href: ch.spine_href.clone(),
        };
        self.tts.start_chapter(
            book_id,
            ch_idx,
            paras,
            PlaybackScope::From(start_para),
            lang,
            traditional,
            Some(native),
        );
        self.reader_tts_playing = self.tts.is_playing();
        cx.notify();
    }

    pub fn next_non_empty_chapter_idx(&self) -> Option<usize> {
        let open = self.store.open_book.as_ref()?;
        let mut idx = open.current_chapter + 1;
        while idx < open.chapters.len() {
            let ch = &open.chapters[idx];
            let has_text = !ch.loaded
                || !ch.speakable_paragraphs(open.lang).is_empty()
                || !ch.paragraphs.is_empty();
            if has_text {
                return Some(idx);
            }
            idx += 1;
        }
        None
    }

    pub fn start_reader_tts_from_chapter_start(&mut self, cx: &mut Context<Self>) {
        let Some(open) = &self.store.open_book else {
            return;
        };
        let ch_idx = open
            .current_chapter
            .min(open.chapters.len().saturating_sub(1));
        let book_id = open.id.clone();
        let lang = open.lang;
        let traditional = open.script_lang() == hanstat_reading_core::typeset::ScriptLang::ZhHant;
        let ch = &open.chapters[ch_idx];
        let paras = ch.speakable_paragraphs(lang);
        if paras.is_empty() {
            return;
        }
        let native = crate::tts_engine::NativeAudioCtx {
            book_path: open.path.clone(),
            epub: open.epub.clone(),
            spine_idx: ch.spine_idx,
            spine_href: ch.spine_href.clone(),
        };
        self.tts.config.pause_for_popup = self.tts_pause_for_popup;
        self.tts.start_chapter(
            book_id,
            ch_idx,
            paras,
            PlaybackScope::From(0),
            lang,
            traditional,
            Some(native),
        );
        self.reader_tts_playing = self.tts.is_playing();
        cx.notify();
    }

    pub fn load_system_voices_async(&mut self, cx: &mut Context<Self>) {
        if !self.system_voices_cache.is_empty() {
            return;
        }
        cx.spawn(async move |this, cx| {
            let voices = cx
                .background_executor()
                .spawn(async move { hanstat::tts_core::system::list_voices() })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.system_voices_cache = voices;
                cx.notify();
            });
        })
        .detach();
    }

    pub fn reload_cached_azure_voices_for_active_slot(&mut self) {
        let region = self.tts.config.region.clone();
        let lang = self.tts.config.active_slot.lang();
        self.azure_live_voices = crate::tts_engine::load_cached_azure_voices(&region, lang);
    }

    pub fn open_book_audio_dashboard(&mut self, cx: &mut Context<Self>) {
        let (book_id, book_title, book_path) = if let Some(open) = &self.store.open_book {
            (open.id.clone(), open.title.clone(), open.path.clone())
        } else if let Some(bi) = self
            .full_analysis
            .as_ref()
            .and_then(|fa| self.store.books.iter().find(|b| b.id == fa.id))
        {
            (bi.id.clone(), bi.title.clone(), bi.path.clone())
        } else {
            return;
        };
        self.reader_tts_open = false;
        self.active_modal = Some(ActiveModal::BookAudioDashboard);
        self.audio_dashboard = None;
        self.audio_dashboard_loading = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    crate::tts_engine::scan_book_audio_dashboard_blocking(
                        &book_id,
                        &book_title,
                        &book_path,
                    )
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.audio_dashboard_loading = false;
                match res {
                    Ok(info) => app.audio_dashboard = Some(info),
                    Err(e) => app.push_toast(format!("Audio scan failed: {e}"), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn switch_book_audio_profile(
        &mut self,
        book_id: String,
        profile_id: String,
        cx: &mut Context<Self>,
    ) {
        if let Err(e) = crate::tts_engine::set_book_preferred_profile(&book_id, &profile_id) {
            self.push_toast(format!("Could not switch voice: {e}"), cx);
            return;
        }
        self.push_toast("Active book voice updated", cx);
        self.open_book_audio_dashboard(cx);
    }

    pub fn clear_book_audio_dashboard(&mut self, book_id: String, cx: &mut Context<Self>) {
        if self.tts.active_book_id == book_id {
            self.tts.stop();
            self.reader_tts_playing = false;
        }
        match crate::tts_engine::clear_book_audio_with_tombstone(&book_id) {
            Ok(()) => {
                self.push_toast("Cleared book audio cache", cx);
                self.refresh_chapter_audio(cx);
                self.open_book_audio_dashboard(cx);
            }
            Err(e) => self.push_toast(format!("Could not clear audio: {e}"), cx),
        }
    }

    pub fn apply_custom_sleep_timer(&mut self, cx: &mut Context<Self>) {
        let raw = self
            .sleep_timer_custom_input
            .read(cx)
            .value
            .trim()
            .to_owned();
        if let Ok(mins) = raw.parse::<u32>()
            && (1..=180).contains(&mins)
        {
            self.tts
                .set_sleep_timer(hanstat_reading_core::audio::SleepTimerPreset::Minutes(mins));
            self.push_toast(format!("Sleep timer set to {mins} min"), cx);
            cx.notify();
        } else {
            self.push_toast("Enter minutes between 1 and 180", cx);
        }
    }

    pub fn export_book_hbook(&mut self, include_book: bool, cx: &mut Context<Self>) {
        let Some(open) = self.store.open_book.clone() else {
            return;
        };
        let Some(book_path) = self
            .store
            .books
            .iter()
            .find(|b| b.id == open.id)
            .map(|b| b.path.clone())
        else {
            self.push_toast("Cannot locate book file for .hbook export", cx);
            return;
        };
        let default_name = format!(
            "{}.hbook",
            hanstat_reading_core::audio::sanitize_export_stem(&open.title)
        );
        let open_id = open.id.clone();
        cx.spawn(async move |this, cx| {
            let picked = rfd::AsyncFileDialog::new()
                .set_file_name(&default_name)
                .add_filter("夜读 Audio Package (.hbook)", &["hbook"])
                .save_file()
                .await;
            let Some(handle) = picked else {
                return;
            };
            let dest = handle.path().to_path_buf();
            let dest_disp = dest.display().to_string();
            let res = cx
                .background_executor()
                .spawn(async move {
                    crate::tts_engine::export_hbook_package(
                        &book_path,
                        &open_id,
                        include_book,
                        &dest,
                    )
                })
                .await;
            let _ = this.update(cx, |app, cx| match res {
                Ok(n) => app.push_toast(
                    format!("Exported .hbook with {n} audio clips to {dest_disp}"),
                    cx,
                ),
                Err(e) => app.push_toast(e, cx),
            });
        })
        .detach();
    }

    pub fn export_book_audiobook_mp3(&mut self, cx: &mut Context<Self>) {
        let Some(open) = self.store.open_book.clone() else {
            self.push_toast("Open a book first to export an audiobook", cx);
            return;
        };
        let book_row = self.store.books.iter().find(|b| b.id == open.id).cloned();
        let book_path = book_row
            .as_ref()
            .map(|b| b.path.clone())
            .filter(|p| p.is_file())
            .unwrap_or_else(|| open.path.clone());
        if open.epub.is_none() && !book_path.is_file() {
            self.push_toast("Cannot locate book file for audiobook export", cx);
            return;
        }
        let traditional = book_row
            .as_ref()
            .is_some_and(|b| b.variant.eq_ignore_ascii_case("traditional"));
        let fallback_profiles = self
            .tts
            .config
            .fallback_speech_profiles(open.lang, traditional);

        let raw_choices = crate::tts_engine::chapters::choices(&open);
        let mut chapters: Vec<AudiobookChapterChoice> = Vec::with_capacity(raw_choices.len());
        for c in raw_choices {
            let mut spines: Vec<usize> = Vec::new();
            for ch_idx in c.range {
                if let Some(ch) = open.chapters.get(ch_idx)
                    && !spines.contains(&ch.spine_idx)
                {
                    spines.push(ch.spine_idx);
                }
            }
            if !spines.is_empty() {
                chapters.push(AudiobookChapterChoice {
                    label: c.label,
                    spines,
                    checked: true,
                });
            }
        }
        if chapters.is_empty() {
            self.push_toast("This book has no readable chapters to export", cx);
            return;
        }

        let scan_groups: Vec<(String, Vec<usize>)> = chapters
            .iter()
            .map(|c| (c.label.clone(), c.spines.clone()))
            .collect();
        let open_id = open.id.clone();
        let open_lang = open.lang;
        let open_epub = open.epub.clone();
        let scan_path = book_path.clone();
        let scan_fallbacks = fallback_profiles.clone();
        let prefer_local = self.tts.config.source == crate::tts_engine::TtsSource::Local;

        self.reader_tts_open = false;
        self.book_export_open = false;
        self.audiobook_export = Some(AudiobookExportDialog {
            book_id: open.id.clone(),
            title: open.title.clone(),
            book_path,
            lang: open.lang,
            traditional,
            epub: open.epub.clone(),
            fallback_profiles,
            chapters,
            scanning: true,
            scan: None,
            selected_voice_idx: 0,
            include_srt: true,
            include_vtt: true,
            exporting: false,
            error: None,
        });
        self.push_modal(ActiveModal::AudiobookExport);
        let epoch = self.modal_epoch;
        cx.notify();

        self.audiobook_scan_task = Some(cx.spawn(async move |this, cx| {
            let scanned = cx
                .background_executor()
                .spawn(async move {
                    crate::tts_engine::scan_book_audiobook_sources(
                        open_epub,
                        &scan_path,
                        &open_id,
                        open_lang,
                        &scan_fallbacks,
                        &scan_groups,
                    )
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.active_modal != Some(ActiveModal::AudiobookExport)
                    || app.modal_epoch != epoch
                {
                    return;
                }
                let Some(dialog) = &mut app.audiobook_export else {
                    return;
                };
                dialog.scanning = false;
                match scanned {
                    Ok(scan) => {
                        let best_idx = if scan.voices.is_empty() {
                            0
                        } else {
                            let want_fmt = if prefer_local {
                                hanstat_reading_core::audio::AudiobookFormat::Opus
                            } else {
                                hanstat_reading_core::audio::AudiobookFormat::Mp3
                            };
                            scan.voices
                                .iter()
                                .enumerate()
                                .max_by_key(|&(i, v)| {
                                    (
                                        v.chapters_with_audio,
                                        usize::from(v.format == want_fmt),
                                        usize::MAX - i,
                                    )
                                })
                                .map(|(i, _)| i)
                                .unwrap_or(0)
                        };
                        dialog.selected_voice_idx = best_idx;
                        dialog.scan = Some(scan);
                        dialog.select_chapters_with_audio();
                    }
                    Err(e) => {
                        dialog.error = Some(e);
                    }
                }
                cx.notify();
            });
        }));
    }

    pub fn select_audiobook_export_voice(&mut self, idx: usize, cx: &mut Context<Self>) {
        if let Some(dialog) = &mut self.audiobook_export {
            dialog.selected_voice_idx = idx;
            dialog.error = None;
            dialog.select_chapters_with_audio();
            cx.notify();
        }
    }

    pub fn run_audiobook_export(&mut self, cx: &mut Context<Self>) {
        let Some(dialog) = self.audiobook_export.clone() else {
            return;
        };
        if dialog.scanning || dialog.exporting {
            return;
        }
        let Some(voice) = dialog.selected_voice().cloned() else {
            if let Some(d) = &mut self.audiobook_export {
                d.error = Some(
                    "No cached or built-in audio found for this book yet. Pre-generate chapters in the Reader first."
                        .to_owned(),
                );
                cx.notify();
            }
            return;
        };
        let selected_groups: Vec<(String, Vec<usize>)> = dialog
            .chapters
            .iter()
            .enumerate()
            .filter(|&(i, c)| c.checked && dialog.chapter_has_selected_audio(i))
            .map(|(_, c)| (c.label.clone(), c.spines.clone()))
            .collect();
        if selected_groups.is_empty() {
            if let Some(d) = &mut self.audiobook_export {
                d.error = Some(
                    "Select at least one chapter that has cached audio for the chosen voice."
                        .to_owned(),
                );
                cx.notify();
            }
            return;
        }

        let format = voice.format;
        let ext = format.ext();
        let stem = hanstat_reading_core::audio::sanitize_export_stem(&dialog.title);
        let default_name = format!("{stem}.{ext}");
        let filter_label = match format {
            hanstat_reading_core::audio::AudiobookFormat::Mp3 => "MP3 Audiobook (.mp3 + .srt/.vtt)",
            hanstat_reading_core::audio::AudiobookFormat::Opus => {
                "Opus Audiobook (.opus + .srt/.vtt)"
            }
        };
        let native_only = voice.profile_id.is_none();
        let tts_only = voice.profile_id.is_some();
        let preferred_profile = voice.profile_id.clone();
        let write_srt = dialog.include_srt;
        let write_vtt = dialog.include_vtt;
        let epoch = self.modal_epoch;

        if let Some(d) = &mut self.audiobook_export {
            d.error = None;
            d.exporting = true;
            cx.notify();
        }

        cx.spawn(async move |this, cx| {
            let picked = rfd::AsyncFileDialog::new()
                .set_file_name(&default_name)
                .add_filter(filter_label, &[ext])
                .save_file()
                .await;
            let Some(handle) = picked else {
                let _ = this.update(cx, |app, cx| {
                    if let Some(d) = &mut app.audiobook_export {
                        d.exporting = false;
                        cx.notify();
                    }
                });
                return;
            };
            let dest = handle.path().to_path_buf();
            let res = cx
                .background_executor()
                .spawn(async move {
                    crate::tts_engine::export_book_audiobook(
                        dialog.epub,
                        &dialog.book_path,
                        &dialog.book_id,
                        &dialog.title,
                        dialog.lang,
                        dialog.traditional,
                        preferred_profile.as_deref(),
                        &dialog.fallback_profiles,
                        &selected_groups,
                        format,
                        native_only,
                        tts_only,
                        &dest,
                        write_srt,
                        write_vtt,
                    )
                })
                .await;
            let _ = this.update(cx, |app, cx| match res {
                Ok((r, audio_path)) => {
                    let mins = (r.duration_ms / 60_000).max(1);
                    let subs = match (write_srt, write_vtt) {
                        (true, true) => " + .srt/.vtt",
                        (true, false) => " + .srt",
                        (false, true) => " + .vtt",
                        (false, false) => "",
                    };
                    if app.active_modal == Some(ActiveModal::AudiobookExport)
                        && app.modal_epoch == epoch
                    {
                        app.active_modal = None;
                        app.audiobook_export = None;
                    }
                    app.push_toast(
                        format!(
                            "Exported {} audiobook ({} ch, ~{mins}m, {} cues){subs} to {}",
                            r.format.label(),
                            r.chapters,
                            r.cues,
                            audio_path.display()
                        ),
                        cx,
                    );
                }
                Err(e) => {
                    if let Some(d) = &mut app.audiobook_export {
                        d.exporting = false;
                        d.error = Some(e.clone());
                    }
                    app.push_toast(e, cx);
                }
            });
        })
        .detach();
    }

    pub fn export_collection_png(&mut self, cx: &mut Context<Self>) {
        let lang = self.library_lang;
        let lang_label = lang.name();
        let vocab = self.lib_vocab_stats.as_ref().filter(|s| s.lang == lang);
        let style_on = self.store.settings.writing_style;
        let books_in_lang: Vec<crate::store::BookRow> = self
            .store
            .books
            .iter()
            .filter(|b| b.lang == lang)
            .cloned()
            .collect();
        if books_in_lang.is_empty() {
            self.push_toast("No books in this library to export", cx);
            return;
        }
        let finished_books = books_in_lang.iter().filter(|b| b.marked_read).count();
        let total_chars: u64 = books_in_lang.iter().map(|b| b.han_total).sum();
        let unique_words = vocab.map(|v| v.unique_words as u64).unwrap_or(0);
        let mut w_known = 0.0_f64;
        let mut w_den = 0.0_f64;
        let mut export_books: Vec<crate::book_report_export::CollectionExportBook> = Vec::new();
        for b in &books_in_lang {
            let cov = vocab
                .and_then(|s| s.book_known_now.get(&b.id).copied())
                .or(b.known_pct);
            if let Some(p) = cov
                && b.words_total > 0
            {
                w_known += p * b.words_total as f64;
                w_den += b.words_total as f64;
            }
            let style_offset = if style_on {
                vocab
                    .and_then(|s| s.style_offsets.get(&b.id).copied())
                    .unwrap_or(0.0)
            } else {
                0.0
            };
            export_books.push(crate::book_report_export::CollectionExportBook {
                id: b.id.clone(),
                title: b.title.clone(),
                format: b.format.clone(),
                chars: b.han_total,
                known_pct: cov,
                style_offset,
                progress_pct: (b.progress * 100.0).round().clamp(0.0, 100.0) as u8,
                marked_read: b.marked_read,
                cover: None,
            });
        }
        let data = crate::book_report_export::CollectionExportData {
            language_label: lang_label.to_owned(),
            date: hanstat::reading_stats::local_now()
                .strftime("%Y-%m-%d")
                .to_string(),
            total_books: books_in_lang.len(),
            finished_books,
            total_chars,
            unique_words,
            weighted_known_pct: (w_den > 0.0).then(|| w_known / w_den),
            books: export_books,
        };
        let theme_id = self
            .store
            .settings
            .theme
            .palette_id(self.system_dark)
            .to_owned();
        let default_name = format!("Yedu {lang_label} library.png");
        cx.spawn(async move |this, cx| {
            let picked = rfd::AsyncFileDialog::new()
                .set_file_name(&default_name)
                .add_filter("PNG image (.png)", &["png"])
                .save_file()
                .await;
            let Some(handle) = picked else {
                return;
            };
            let dest = handle.path().to_path_buf();
            let dest_disp = dest.display().to_string();
            let res = cx
                .background_executor()
                .spawn(async move {
                    let mut data = data;
                    for b in data.books.iter_mut().take(36) {
                        b.cover = [
                            hanstat::history::cover_path(&b.id),
                            hanstat::history::large_cover_path(&b.id),
                        ]
                        .into_iter()
                        .find_map(|p| image::open(p).ok());
                    }
                    crate::book_report_export::save_collection_png(&data, &theme_id, &dest)
                })
                .await;
            let _ = this.update(cx, |app, cx| match res {
                Ok(()) => app.push_toast(format!("Saved library PNG to {dest_disp}"), cx),
                Err(e) => app.push_toast(e, cx),
            });
        })
        .detach();
    }

    pub fn navigate(&mut self, route: Route, cx: &mut Context<Self>) {
        if route == Route::Comics && !self.store.settings.comics {
            return;
        }
        if self.vn_auto.running && route != Route::Reader {
            self.stop_vn_auto();
        }
        self.open_menu = None;
        self.home_cover_menu = None;
        self.stats_book_menu = None;
        self.lib_diff_menu_open = false;
        self.book_export_open = false;
        self.book_more_open = false;
        match (self.route == Route::Comics, route == Route::Comics) {
            (true, false) => self.leave_comics(cx),
            (false, true) => self.enter_comics(cx),
            _ => {}
        }
        let leaving_reader = self.route == Route::Reader && route != Route::Reader;
        if route == Route::Reader && self.route != Route::Reader {
            self.reader_return_route = self.route;
            self.reader_bar_hovered = false;
            self.reader_timer.reset();
            if !self.reader_timer.paused {
                let prog = self.current_open_book_progress();
                self.reader_timer
                    .ensure_started(crate::store::now_unix(), prog);
            }
        }
        if self.route != route {
            self.route = route;
            self.route_epoch += 1;
            if route == Route::Progress {
                crate::views::progress::vocabulary::entered(self, cx)
            }
        }
        if leaving_reader {
            if let Some(b) = &self.store.open_book {
                let (bid, sp) = (b.id.clone(), b.current_chapter as u32);
                self.lt_on_reader_close(&bid, sp);
            }
            #[cfg(feature = "lastingtales")]
            {
                self.lt_last_reader_pos = None;
            }
            self.tts.stop();
            self.tts.clear_error();
            self.reader_tts_playing = false;
            self.close_reader_overlays();
            // Leaving the reader always stops tracking and shows the session summary if > 5 min.
            self.finish_reading_session(true, true, false, cx);
            self.trigger_library_recompute(cx);
        }
        if leaving_reader
            && self.dropbox_config.auto_sync
            && is_dropbox_connected()
            && !self.dropbox_syncing
        {
            self.dropbox_startup_done = true;
            self.dropbox_last_auto_sync = Instant::now();
            self.sync_dropbox_internal(false, cx);
        }
        cx.notify();
    }

    pub fn open_library_stats(&mut self, cx: &mut Context<Self>) {
        self.library_tab = LibraryTab::Stats;
        self.library_stats_sub = LibraryStatsSub::Reading;
        self.navigate(Route::Library, cx);
    }

    pub fn fetch_live_azure_voices(&mut self, cx: &mut Context<Self>) {
        let region = self.tts.config.region.clone();
        let lang = self.tts.config.active_slot.lang();
        self.push_toast(format!("Fetching Azure voices for {region}…"), cx);
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { crate::tts_engine::fetch_azure_voices_blocking(&region, lang) })
                .await;
            let _ = this.update(cx, |app, cx| match res {
                Ok(list) => {
                    let n = list.len();
                    app.azure_live_voices = list;
                    app.push_toast(format!("Loaded {n} Azure neural voices"), cx);
                }
                Err(e) => app.push_toast(format!("Azure voices: {e}"), cx),
            });
        })
        .detach();
    }

    pub fn stop_voice_preview(&mut self) {
        self.voice_preview_gen = self.voice_preview_gen.wrapping_add(1);
        if let Some(flag) = self.voice_preview_stop.take() {
            flag.store(true, std::sync::atomic::Ordering::SeqCst);
        }
        self.voice_preview_active = None;
        self.voice_preview_generating = false;
    }

    pub fn preview_selected_voice(&mut self, cx: &mut Context<Self>) {
        self.stop_voice_preview();
        let req = crate::tts_engine::voice_preview_request_for_config(&self.tts.config);
        let cached = crate::tts_engine::voice_preview_is_cached(&req);
        if !cached {
            match &req.target {
                crate::tts_engine::VoicePreviewTarget::Azure { .. } => {
                    if !self.tts.config.has_azure_key {
                        return;
                    }
                }
                crate::tts_engine::VoicePreviewTarget::Local(ls) => {
                    let ready = if ls.designed.is_some() {
                        hanstat::tts_core::local::design_downloaded()
                    } else {
                        hanstat::tts_core::local::downloaded()
                    };
                    if !ready {
                        return;
                    }
                }
                crate::tts_engine::VoicePreviewTarget::System { .. } => {}
            }
        }
        if self.tts.is_playing() {
            self.tts.stop();
            self.reader_tts_playing = false;
        }
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        self.voice_preview_stop = Some(stop.clone());
        let preview_gen = self.voice_preview_gen;
        self.voice_preview_active = Some(req.id.clone());
        self.voice_preview_generating = !cached;
        cx.notify();

        cx.spawn(async move |this, cx| {
            let prep = cx
                .background_executor()
                .spawn(async move { crate::tts_engine::prepare_voice_preview_blocking(&req) })
                .await;

            let (samples, rate) = match prep {
                Ok(audio) => audio,
                Err(e) => {
                    let _ = this.update(cx, |app, cx| {
                        if app.voice_preview_gen == preview_gen {
                            app.voice_preview_stop = None;
                            app.voice_preview_active = None;
                            app.voice_preview_generating = false;
                            app.push_toast(format!("Voice preview failed: {e}"), cx);
                            cx.notify();
                        }
                    });
                    return;
                }
            };

            if stop.load(std::sync::atomic::Ordering::SeqCst) {
                return;
            }
            let still_current = this
                .update(cx, |app, cx| {
                    if app.voice_preview_gen != preview_gen {
                        return false;
                    }
                    app.voice_preview_generating = false;
                    cx.notify();
                    true
                })
                .unwrap_or(false);
            if !still_current {
                return;
            }

            let stop_play = stop.clone();
            let play_res = cx
                .background_executor()
                .spawn(async move {
                    crate::tts_engine::play_f32_samples_with_start(
                        &samples,
                        rate,
                        &stop_play,
                        || {},
                    )
                })
                .await;

            let _ = this.update(cx, |app, cx| {
                if app.voice_preview_gen == preview_gen {
                    app.voice_preview_stop = None;
                    app.voice_preview_active = None;
                    app.voice_preview_generating = false;
                    if let Err(e) = play_res
                        && !stop.load(std::sync::atomic::Ordering::SeqCst)
                    {
                        app.push_toast(format!("Audio playback failed: {e}"), cx);
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn open_voice_designer(&mut self, cx: &mut Context<Self>) {
        self.stop_voice_preview();
        self.vd_sample = None;
        self.vd_busy = false;
        self.vd_lang = self.tts.config.active_slot.lang();
        self.push_modal(ActiveModal::VoiceDesigner);
        cx.notify();
    }

    pub fn apply_voice_design_preset(
        &mut self,
        preset: crate::tts_engine::VoiceDesignPreset,
        cx: &mut Context<Self>,
    ) {
        self.vd_lang = preset.lang;
        self.vd_sample = None;
        self.vd_name_input.update(cx, |inp, cx| {
            inp.set_value(preset.name);
            cx.notify();
        });
        self.vd_desc_input.update(cx, |inp, cx| {
            inp.set_value(preset.description);
            cx.notify();
        });
        self.vd_text_input.update(cx, |inp, cx| {
            inp.set_value(preset.sample_text);
            cx.notify();
        });
        cx.notify();
    }

    pub fn generate_designed_voice_sample(&mut self, cx: &mut Context<Self>) {
        if self.vd_busy {
            return;
        }
        let desc = self.vd_desc_input.read(cx).value.trim().to_owned();
        let text = self.vd_text_input.read(cx).value.trim().to_owned();
        if desc.is_empty() || text.is_empty() {
            self.push_toast("Enter both a voice description and sample text", cx);
            return;
        }
        let lang = self.vd_lang;
        let seed = crate::store::now_unix();
        self.stop_voice_preview();
        self.vd_busy = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    crate::tts_engine::design_voice_preview_for_lang_blocking(
                        lang, &desc, &text, seed,
                    )
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.vd_busy = false;
                match res {
                    Ok((wav, pcm)) => {
                        let pcm_play = pcm.clone();
                        app.vd_sample = Some((wav, pcm, seed));
                        app.push_toast("Generated voice preview — playing…", cx);
                        std::thread::spawn(move || {
                            let _ = crate::tts_engine::play_pcm_preview_blocking(&pcm_play);
                        });
                    }
                    Err(e) => app.push_toast(e, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn audition_designed_voice_sample(&mut self, cx: &mut Context<Self>) {
        self.stop_voice_preview();
        let Some((_, ref pcm, _)) = self.vd_sample else {
            return;
        };
        let pcm_c = pcm.clone();
        std::thread::spawn(move || {
            let _ = crate::tts_engine::play_pcm_preview_blocking(&pcm_c);
        });
        self.push_toast("Playing voice preview…", cx);
    }

    pub fn save_designed_voice(&mut self, cx: &mut Context<Self>) {
        let Some((wav, _, seed)) = self.vd_sample.clone() else {
            self.push_toast("Generate a preview first", cx);
            return;
        };
        let name = self.vd_name_input.read(cx).value.trim().to_owned();
        let desc = self.vd_desc_input.read(cx).value.trim().to_owned();
        let text = self.vd_text_input.read(cx).value.trim().to_owned();
        let final_name = if name.is_empty() {
            "Custom Voice".to_owned()
        } else {
            name
        };
        match crate::tts_engine::save_designed_voice_blocking(&final_name, &desc, &text, seed, &wav)
        {
            Ok(id) => {
                let now = hanstat::android_lan_core::tombstones::now_unix_ms();
                let _ = hanstat::android_lan_core::tombstones::LocalSyncTombstones::update(|ts| {
                    ts.record_voice_added_manual(&id, now)
                });
                self.tts.config.saved_local_voices = crate::tts_engine::load_saved_local_voices();
                self.tts.config.source = crate::tts_engine::TtsSource::Local;
                self.tts.config.local_designed = Some(id);
                self.tts.config.save();
                if self.modal_return.is_some() {
                    self.close_active_modal(None, cx);
                } else {
                    self.active_modal = Some(ActiveModal::Settings);
                    self.modal_epoch += 1;
                }
                self.trigger_dropbox_sync_soon(cx);
                self.push_toast(format!("Saved & selected voice “{final_name}”"), cx);
            }
            Err(e) => self.push_toast(e, cx),
        }
    }

    pub fn delete_saved_local_voice(&mut self, id: String, cx: &mut Context<Self>) {
        match crate::tts_engine::delete_designed_voice_blocking(&id) {
            Ok(()) => {
                if self.tts.config.local_designed.as_deref() == Some(id.as_str()) {
                    self.tts.config.local_designed = None;
                    self.tts.config.save();
                }
                self.tts.config.saved_local_voices = crate::tts_engine::load_saved_local_voices();
                self.trigger_dropbox_sync_soon(cx);
                self.push_toast("Deleted custom voice", cx);
            }
            Err(e) => self.push_toast(e, cx),
        }
    }

    pub fn import_local_voices_dialog(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let picked = rfd::AsyncFileDialog::new()
                .set_title("Import voices")
                .add_filter("夜读 voice", &["voice"])
                .pick_files()
                .await;
            let Some(handles) = picked else {
                return;
            };
            let paths: Vec<std::path::PathBuf> = handles
                .into_iter()
                .map(|h| h.path().to_path_buf())
                .collect();
            if paths.is_empty() {
                return;
            }
            let summary = cx
                .background_executor()
                .spawn(async move { crate::tts_engine::import_designed_voices_blocking(&paths) })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.tts.config.saved_local_voices = crate::tts_engine::load_saved_local_voices();
                if !summary.imported.is_empty() {
                    app.trigger_dropbox_sync_soon(cx);
                }
                if let Some(msg) = crate::tts_engine::format_voice_import_toast(&summary) {
                    app.push_toast(msg, cx);
                } else {
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn export_local_voice_dialog(&mut self, id: String, name: String, cx: &mut Context<Self>) {
        let default_name = crate::tts_engine::voice_export_filename(&name);
        cx.spawn(async move |this, cx| {
            let picked = rfd::AsyncFileDialog::new()
                .set_title("Export voice")
                .set_file_name(&default_name)
                .add_filter("夜读 voice", &["voice"])
                .save_file()
                .await;
            let Some(handle) = picked else {
                return;
            };
            let (path, replace) =
                crate::tts_engine::normalize_voice_export_path(handle.path().to_path_buf());
            let file_label = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("voice.voice")
                .to_owned();
            let res = cx
                .background_executor()
                .spawn(async move {
                    crate::tts_engine::export_designed_voice_blocking(&id, &path, replace)
                })
                .await;
            let _ = this.update(cx, |app, cx| match res {
                Ok(()) => app.push_toast(format!("Exported “{file_label}”"), cx),
                Err(e) => app.push_toast(e, cx),
            });
        })
        .detach();
    }

    /// Set the Books table's sort and remember it.
    pub fn set_library_sort(&mut self, sort: LibrarySort, asc: bool) {
        self.library_sort = sort;
        self.library_sort_asc = asc;
        let key = sort.saved_key();
        let s = &mut self.store.settings;
        if s.library_sort != key || s.library_sort_asc != asc {
            s.library_sort = key;
            s.library_sort_asc = asc;
            let _ = s.save();
            touch_sync_settings(&["column_layout"]);
        }
    }

    /// Set the Books table's read-status filter and remember it.
    pub fn set_library_read(&mut self, f: ReadFilter) {
        self.library_read = f;
        if self.store.settings.library_read != Some(f) {
            self.store.settings.library_read = Some(f);
            let _ = self.store.settings.save();
        }
    }

    /// Auto-detect series names and volume numbers across Library books (or one newly imported book)
    /// without overwriting explicit manual series overrides.
    pub fn auto_detect_library_series(
        &mut self,
        only_book_id: Option<&str>,
        cx: &mut Context<Self>,
    ) -> usize {
        use hanstat::series;
        let named: Vec<(series::Volume, String)> = self
            .store
            .books
            .iter()
            .map(|b| series::named(&b.title, None))
            .collect();
        let vols: Vec<series::Volume> = named.iter().map(|(v, _)| v.clone()).collect();
        let groups = series::group(&vols);
        let mut names: std::collections::HashMap<u32, String> = std::collections::HashMap::new();
        for (i, g) in groups.iter().enumerate() {
            if let Some((gid, _)) = g {
                names.entry(*gid).or_insert_with(|| named[i].1.clone());
            }
        }
        let now_ms = hanstat::android_lan_core::tombstones::now_unix_ms();
        let mut matched = 0usize;
        for (i, g) in groups.into_iter().enumerate() {
            let Some((gid, vol)) = g else {
                continue;
            };
            let book_id = &self.store.books[i].id;
            if let Some(target) = only_book_id
                && book_id != target
            {
                continue;
            }
            if let Some(existing) = self.store.settings.book_series.get(book_id)
                && (existing
                    .series
                    .as_deref()
                    .is_some_and(|s| !s.trim().is_empty())
                    || existing.updated_at > 0)
            {
                continue;
            }
            let Some(series_name) = names.get(&gid) else {
                continue;
            };
            let idx_tenths = vol.first().copied().filter(|&v| v > 0);
            self.store.settings.book_series.insert(
                book_id.clone(),
                hanstat::settings::BookSeriesOverride {
                    series: Some(series_name.clone()),
                    series_index_tenths: idx_tenths,
                    updated_at: now_ms,
                },
            );
            matched += 1;
        }
        if matched > 0 {
            self.store.books_rev = self.store.books_rev.wrapping_add(1);
            let _ = self.store.settings.save();
            crate::sync_backend::touch_sync_settings(&["reading_speeds"]);
            cx.notify();
        }
        matched
    }

    /// Bulk-reset reading stats and saved reading positions for all currently selected Library books.
    pub fn bulk_reset_selected_books(&mut self, cx: &mut Context<Self>) {
        let ids: Vec<String> = self.lib_selected_ids.iter().cloned().collect();
        if ids.is_empty() {
            return;
        }
        let n = ids.len();
        let now_ms = hanstat::android_lan_core::tombstones::now_unix_ms();
        let mut resets = Vec::new();
        for id in &ids {
            let reset_ts_ms = now_ms.max(rs::max_book_timestamp_ms(id));
            rs::reset_book(id);
            resets.push((id, reset_ts_ms));
            if let Some(b) = self.store.books.iter_mut().find(|b| b.id == *id) {
                b.progress = 0.0;
                b.read_secs = 0.0;
                b.read_chars = 0;
                b.last_read = None;
                b.finished = false;
                b.extra.time_read_secs = 0.0;
                b.extra.chars_read = 0;
                b.extra.listen_secs = 0.0;
                b.extra.sessions = 0;
                b.extra.days_read = 0;
                b.extra.first_read = None;
                b.extra.last_read_day = None;
                b.extra.finished_at = None;
            }
        }
        let _ = rs::save();
        let _ = hanstat::android_lan_core::revisions::Revisions::update(|revs| {
            for (id, _) in &resets {
                revs.forget(id);
            }
        });
        let _ = hanstat::android_lan_core::tombstones::LocalSyncTombstones::update(|ts| {
            for (id, at) in &resets {
                ts.record_book_reset(id, *at);
            }
        });
        self.lib_selected_ids.clear();
        self.store.books_rev = self.store.books_rev.wrapping_add(1);
        self.store.refresh_reading_summary();
        self.push_toast(format!("Reset reading stats for {n} book(s)"), cx);
        cx.notify();
    }

    pub fn toggle_reader_contents(&mut self, cx: &mut Context<Self>) {
        let next = !self.reader_contents_open;
        self.close_reader_overlays();
        self.reader_contents_open = next;
        if next {
            self.scroll_toc_to_current();
            self.refresh_chapter_audio(cx);
        }
        cx.notify();
    }

    /// Centre the Contents list on the entry holding the current chapter, as
    /// it is laid out next (also when the drawer opens on another tab and the
    /// list comes later). Before the first entry: the top.
    pub fn scroll_toc_to_current(&self) {
        let Some(open) = &self.store.open_book else {
            return;
        };
        if open.toc.is_empty() {
            return;
        }
        let ch = open
            .current_chapter
            .min(open.chapters.len().saturating_sub(1));
        let (ix, how) = match open.active_toc_index(ch) {
            Some(i) => (i, gpui::ScrollStrategy::Center),
            None => (0, gpui::ScrollStrategy::Top),
        };
        self.nested_list_scroll("reader-toc")
            .scroll_to_item(ix, how);
    }

    fn refresh_chapter_audio(&mut self, cx: &mut Context<Self>) {
        let Some(open) = self.store.open_book.clone() else {
            return;
        };
        let cfg = self.tts.config.clone();
        let id = open.id.clone();
        self.chapter_audio_scan = Some(cx.spawn(async move |this, cx| {
            let audio = cx
                .background_executor()
                .spawn(async move { crate::tts_engine::chapters::scan(&open, &cfg) })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.store.open_book.as_ref().is_some_and(|b| b.id == id) {
                    app.chapter_audio = Arc::new(audio);
                    cx.notify();
                }
            });
        }));
    }

    pub fn pick_tts_chapters(&mut self, cx: &mut Context<Self>) {
        let Some(open) = &self.store.open_book else {
            return;
        };
        let choices = crate::tts_engine::chapters::choices(open);
        self.sync_tts_slot_for_book(open.lang, cx);
        if let Some(active) = choices.iter().position(|c| c.checked) {
            self.nested_list_scroll("tts-chapters")
                .scroll_to_item(active, gpui::ScrollStrategy::Center);
        }
        self.tts_picker = Some(choices);
        self.refresh_chapter_audio(cx);
        cx.notify();
    }

    pub fn pregenerate_selected(&mut self, cx: &mut Context<Self>) {
        let Some(open) = self.store.open_book.clone() else {
            return;
        };
        let Some(mut selected) = self.tts_picker.take() else {
            return;
        };
        selected.retain(|c| c.checked);
        if selected.is_empty() {
            return;
        }
        self.tts.start_batch_pregenerate(open, selected);
        self.push_toast("Pre-generating selected audio in background…", cx);
    }

    pub fn set_reader_font(
        &mut self,
        slot: crate::fonts::ReaderFontSlot,
        chosen: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let (lang, trad) = self.store.open_book.as_ref().map_or(
            (hanstat_reading_core::lang::Lang::Zh, false),
            |b| {
                let default_trad =
                    b.script_lang() == hanstat_reading_core::typeset::ScriptLang::ZhHant;
                let trad = match self.reader_font_script_override {
                    Some(hanstat_reading_core::typeset::ScriptLang::ZhHant) => true,
                    Some(hanstat_reading_core::typeset::ScriptLang::ZhHans) => false,
                    _ => default_trad,
                };
                (b.lang, trad)
            },
        );
        if let Some(ref name) = chosen {
            let _ = crate::fonts::ensure_reader_font_loaded(&mut self.reader_fonts, name, cx);
        }
        *crate::fonts::slot_pref_mut_for_script(&mut self.reader_prefs, slot, lang, trad) = chosen;
        self.save_reader_prefs();
        self.reader_pages_cache_key = None;
        self.reader_font_dropdown = None;
        cx.notify();
    }

    /// Optional GPUI font family for Chinese UI text (book titles, TOC labels, etc.).
    pub fn chinese_ui_font_family(&self) -> Option<SharedString> {
        crate::fonts::resolve_chinese_ui_font(
            self.store.settings.chinese_ui_font.as_deref(),
            &self.reader_fonts,
        )
        .map(SharedString::from)
    }

    /// Appearance > App icon: save the design and show it now.
    pub fn set_app_icon(
        &mut self,
        icon: hanstat::settings::AppIcon,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.store.settings.app_icon = icon;
        let _ = self.store.settings.save();
        crate::app_icon::apply(window, icon);
        cx.notify();
    }

    pub fn set_chinese_ui_font(&mut self, chosen: Option<String>, cx: &mut Context<Self>) {
        if let Some(ref name) = chosen {
            let _ = crate::fonts::ensure_reader_font_loaded(&mut self.reader_fonts, name, cx);
        }
        self.store.settings.chinese_ui_font = chosen;
        let _ = self.store.settings.save();
        self.chinese_ui_font_dropdown_open = false;
        cx.notify();
    }

    pub fn copy_reader_toc(&mut self, cx: &mut Context<Self>) {
        let Some(open) = self.store.open_book.clone() else {
            return;
        };
        let needs_bg = open
            .chapters
            .iter()
            .any(|c| !c.loaded && c.char_count == 0 && c.spine_href.is_some())
            && open.epub.is_some();
        if !needs_bg {
            let counts: Vec<usize> = open.chapters.iter().map(|c| c.char_count).collect();
            let text = open.format_toc_with_counts(&counts);
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
            self.push_toast("Table of contents copied", cx);
            return;
        }
        self.push_toast("Counting chapters…", cx);
        let book_id = open.id.clone();
        cx.spawn(async move |this, cx| {
            let (counts, text) = cx
                .background_executor()
                .spawn(async move {
                    let counts = open.compute_all_chapter_char_counts();
                    let text = open.format_toc_with_counts(&counts);
                    (counts, text)
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                if let Some(cur) = app.store.open_book.as_mut()
                    && cur.id == book_id
                    && cur.chapters.len() == counts.len()
                {
                    let mut updated = (*cur.chapters).clone();
                    for (ch, cnt) in updated.iter_mut().zip(counts.iter().copied()) {
                        if ch.char_count == 0 && cnt > 0 {
                            ch.char_count = cnt;
                        }
                    }
                    cur.chapter_prefix_chars = std::sync::Arc::new(
                        crate::store::OpenBook::build_chapter_prefix_chars(&updated),
                    );
                    cur.chapters = std::sync::Arc::new(updated);
                }
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
                app.push_toast("Table of contents copied", cx);
            });
        })
        .detach();
    }

    pub fn set_reader_body_weight(
        &mut self,
        family_name: String,
        weight: Option<u16>,
        cx: &mut Context<Self>,
    ) {
        let _ = crate::fonts::ensure_reader_font_loaded(&mut self.reader_fonts, &family_name, cx);
        self.reader_prefs.set_body_weight(&family_name, weight);
        self.save_reader_prefs();
        self.close_all_popups();
        self.reader_pages_cache_key = None;
        cx.notify();
    }

    pub fn close_reader_overlays(&mut self) {
        self.reader_contents_open = false;
        self.reader_aa_open = false;
        self.reader_more_open = false;
        self.reader_font_dropdown = None;
        self.reader_search_open = false;
        self.reader_stats_open = false;
        self.reader_tts_open = false;
        self.tts_picker = None;
        self.chapter_audio_scan = None;
        self.chapter_audio = Arc::default();
        self.vn_backlog_open = false;
        self.reader_context_menu = None;
        self.dismiss_reader_translation();
        self.close_all_popups();
    }

    pub fn exit_reader(&mut self, cx: &mut Context<Self>) {
        let target = match self.reader_return_route {
            Route::Book if self.store.open_book.is_none() => Route::Library,
            Route::Reader | Route::Comics => Route::Home,
            other => other,
        };
        self.navigate(target, cx);
    }

    pub fn push_modal(&mut self, modal: ActiveModal) {
        self.open_menu = None;
        self.home_cover_menu = None;
        self.stats_book_menu = None;
        self.lib_diff_menu_open = false;
        self.book_export_open = false;
        self.book_more_open = false;
        if let Some(prev) = self.active_modal
            && prev != modal
            && matches!(prev, ActiveModal::Settings | ActiveModal::Vocabulary)
        {
            self.modal_return = Some(prev);
        }
        self.active_modal = Some(modal);
        self.modal_epoch += 1;
    }

    pub fn close_active_modal(&mut self, window: Option<&mut Window>, cx: &mut Context<Self>) {
        self.stop_voice_preview();
        let returning_to = self.modal_return.take();
        self.active_modal = returning_to;
        if returning_to == Some(ActiveModal::SetupWizard)
            && matches!(self.wizard.mode, crate::views::wizard::WizardMode::FirstRun)
            && self.wizard.step == crate::views::wizard::WizardStep::Welcome
            && !self.store.settings.studied_languages.is_empty()
        {
            let installed_titles: Vec<String> = self
                .dict_engine
                .installed_dict_titles()
                .into_iter()
                .map(|t| t.to_lowercase())
                .collect();
            self.wizard.selected_langs = self.store.settings.studied_languages.clone();
            self.wizard.seed_recommended_selections(&installed_titles);
            self.wizard.step = crate::views::wizard::WizardStep::Models;
        }
        self.reset_stats_armed = false;
        self.reset_book_confirm = None;
        self.duplicate_book = None;
        self.comic_epub = None;
        self.comics.details = None;
        self.comics.removing = None;
        self.reading_dates = None;
        self.capturing_shortcut = None;
        self.chinese_ui_font_dropdown_open = false;
        self.settings_dict_theme_open = false;
        self.settings_dict_lang_open = None;
        self.settings_tts_lang_open = false;
        self.anki_marker_picker_idx = None;
        self.audiobook_export = None;
        self.pending_delete_books = None;
        self.pending_file_delete = None;
        self.vocab_clear_armed = false;
        self.names_clear_armed = false;
        self.forget_peer_armed = None;
        self.vocab_lang_menu_open = false;
        self.anki_picker = None;
        if self.active_modal.is_some() {
            self.modal_epoch += 1;
        } else if let Some(w) = window {
            self.focus_handle.focus(w);
        }
        cx.notify();
    }

    /// Persist the current book's exact `(raw_spine, char_offset)` reading place
    /// and book-position progress to `reading-stats.sqlite` (compatible with pre-GPUI desktop & Android sync).
    pub fn save_reading_position(&self) {
        if self.reader_peek_return.is_some() {
            return;
        }
        let Some(open) = &self.store.open_book else {
            return;
        };
        if open.chapters.is_empty() {
            return;
        }
        let ch_idx = open.current_chapter.min(open.chapters.len() - 1);
        let ch = &open.chapters[ch_idx];
        let spine = ch.spine_idx;
        let pages_match = self
            .reader_pages_cache_key
            .as_ref()
            .is_some_and(|k| k.0 == open.id && k.1 == ch_idx && k.2 == self.reader_layout);
        let vn_match = self
            .vn_slides_cache_key
            .as_ref()
            .is_some_and(|k| k.0 == open.id && k.1 == ch_idx);

        let (char_offset, ch_through_chars): (usize, u64) = if let Some(pending) =
            open.pending_restore_offset
        {
            (pending, pending as u64)
        } else {
            match self.reader_layout {
                ReaderLayoutMode::SinglePage | ReaderLayoutMode::TwoPageSpread => {
                    if pages_match && !self.reader_pages_cache.is_empty() {
                        let cur = open.current_page.min(self.reader_pages_cache.len() - 1);
                        let last_vis = if self.reader_layout == ReaderLayoutMode::TwoPageSpread {
                            (cur + 1).min(self.reader_pages_cache.len() - 1)
                        } else {
                            cur
                        };
                        let off = self.reader_pages_cache[cur].chars_before as usize;
                        let through = self.reader_pages_cache[last_vis].chars_before
                            + self.reader_pages_cache[last_vis].chars_on_page;
                        (off, through)
                    } else {
                        (0, 0)
                    }
                }
                ReaderLayoutMode::VisualNovel => {
                    if vn_match && !self.vn_slides_cache.is_empty() {
                        let cur = open.current_page.min(self.vn_slides_cache.len() - 1);
                        let s = &self.vn_slides_cache[cur];
                        (s.chars_before as usize, s.chars_before + s.chars_on_slide)
                    } else {
                        (0, 0)
                    }
                }
                ReaderLayoutMode::Vertical => {
                    let total_pages = if self
                        .last_vertical_key
                        .as_ref()
                        .is_some_and(|(id, c)| id == &open.id && *c == ch_idx)
                    {
                        self.last_vertical_total_pages.max(1)
                    } else {
                        let col_chars = 24usize;
                        let cols: usize = ch
                            .paragraphs
                            .iter()
                            .map(|p| (p.chars().count() + 2).div_ceil(col_chars).max(1))
                            .sum();
                        cols.div_ceil(18).max(1)
                    };
                    let cur = open.current_page.min(total_pages - 1);
                    // Compute exact UTF-16 offset for the first cell on this vertical page.
                    let exact_utf16 = if self
                        .last_vertical_key
                        .as_ref()
                        .is_some_and(|(id, c)| id == &open.id && *c == ch_idx)
                    {
                        self.last_vertical_para_byte_pages
                            .iter()
                            .find(|(_, _, pg)| *pg == cur)
                            .map(|(p, r, _)| ch.utf16_for_para_byte(*p, r.start) as usize)
                            .or_else(|| {
                                self.last_vertical_para_pages
                                    .iter()
                                    .find(|(_, pg)| *pg == cur)
                                    .map(|(p, _)| ch.utf16_for_para_byte(*p, 0) as usize)
                            })
                    } else {
                        None
                    };
                    let off = exact_utf16.unwrap_or_else(|| {
                        ((cur as u64 * ch.char_count as u64) / total_pages as u64) as usize
                    });
                    let through = ((cur as u64 + 1) * ch.char_count as u64) / total_pages as u64;
                    (off, through)
                }
                ReaderLayoutMode::ContinuousScroll => {
                    if let Some((_, ls)) = &self.reader_scroll_list {
                        let top_item = ls.logical_scroll_top().item_ix;
                        let block_ix = top_item.saturating_sub(1);
                        let mut first_para: Option<usize> = None;
                        let mut before = 0u64;
                        for b in ch.blocks.iter().take(block_ix) {
                            if let crate::store::ChapterBlock::Paragraph { para_idx, .. } = b
                                && let Some(p) = ch.paragraphs.get(*para_idx)
                            {
                                before += p.chars().count() as u64;
                            }
                        }
                        for b in ch.blocks.iter().skip(block_ix) {
                            if let crate::store::ChapterBlock::Paragraph { para_idx, .. } = b {
                                first_para = Some(*para_idx);
                                break;
                            }
                        }
                        let mut vis = before;
                        for b in ch.blocks.iter().skip(block_ix).take(6) {
                            if let crate::store::ChapterBlock::Paragraph { para_idx, .. } = b
                                && let Some(p) = ch.paragraphs.get(*para_idx)
                            {
                                vis += p.chars().count() as u64;
                            }
                        }
                        let exact_off = first_para
                            .map(|p| ch.utf16_for_para_byte(p, 0) as usize)
                            .unwrap_or((before as usize).min(ch.char_count));
                        (exact_off, vis.min(ch.char_count as u64))
                    } else {
                        (0, 0)
                    }
                }
            }
        };

        let ch_total = ch.char_count as u64;
        let all_loaded = open.chapters.iter().all(|c| c.loaded);
        let progress = if all_loaded {
            let book_total = open.book_total_chars();
            if book_total > 0 {
                let chars_before = open.chars_before_chapter(ch_idx);
                let through = (chars_before + ch_through_chars.min(ch_total)).min(book_total);
                Some((through as f32 / book_total as f32).clamp(0.0, 1.0))
            } else {
                None
            }
        } else {
            let existing_same = rs::left_at(&open.id).and_then(|p| {
                (p.spine as usize == spine && p.offset as usize == char_offset)
                    .then_some(p.progress)
                    .flatten()
            });
            existing_same.or_else(|| {
                let ch_frac = if ch_total > 0 {
                    (ch_through_chars.min(ch_total) as f32 / ch_total as f32).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                Some(
                    ((ch_idx as f32 + ch_frac) / open.chapters.len().max(1) as f32).clamp(0.0, 1.0),
                )
            })
        };

        let source = ch.source_for_counted_offset(char_offset).or_else(|| {
            rs::left_at(&open.id).and_then(|p| {
                (p.spine as usize == spine && p.offset as usize == char_offset)
                    .then_some(p.source)
                    .flatten()
            })
        });
        rs::set_left_at_progress(&open.id, spine, char_offset, source, progress);
        let _ = rs::save();
    }

    /// Current chapter's shared source-character offset (matching Android's `SavedItem.start`)
    /// for creating bookmarks at the exact reading spot rather than `(0, 0)`.
    pub fn current_bookmark_offset(&self) -> u32 {
        let Some(open) = &self.store.open_book else {
            return 0;
        };
        let ch_idx = open.current_chapter;
        let Some(ch) = open.chapters.get(ch_idx) else {
            return 0;
        };
        let cache_match = self
            .reader_pages_cache_key
            .as_ref()
            .is_some_and(|(id, c, ..)| id == &open.id && *c == ch_idx);
        let vn_match = self
            .vn_slides_cache_key
            .as_ref()
            .is_some_and(|(id, c, ..)| id == &open.id && *c == ch_idx);
        let char_offset: usize = match self.reader_layout {
            ReaderLayoutMode::SinglePage | ReaderLayoutMode::TwoPageSpread => {
                if cache_match && !self.reader_pages_cache.is_empty() {
                    let cur = open.current_page.min(self.reader_pages_cache.len() - 1);
                    self.reader_pages_cache[cur].chars_before as usize
                } else {
                    0
                }
            }
            ReaderLayoutMode::VisualNovel => {
                if vn_match && !self.vn_slides_cache.is_empty() {
                    let cur = open.current_page.min(self.vn_slides_cache.len() - 1);
                    self.vn_slides_cache[cur].chars_before as usize
                } else {
                    0
                }
            }
            ReaderLayoutMode::Vertical => {
                let total_pages = if self
                    .last_vertical_key
                    .as_ref()
                    .is_some_and(|(id, c)| id == &open.id && *c == ch_idx)
                {
                    self.last_vertical_total_pages.max(1)
                } else {
                    1
                };
                let cur = open.current_page.min(total_pages - 1);
                ((cur as u64 * ch.char_count as u64) / total_pages as u64) as usize
            }
            ReaderLayoutMode::ContinuousScroll => {
                if let Some((_, ls)) = &self.reader_scroll_list {
                    let block_ix = ls.logical_scroll_top().item_ix.saturating_sub(1);
                    let mut before = 0usize;
                    for b in ch.blocks.iter().take(block_ix) {
                        if let crate::store::ChapterBlock::Paragraph { para_idx, .. } = b
                            && let Some(p) = ch.paragraphs.get(*para_idx)
                        {
                            before += p.chars().count();
                        }
                    }
                    before.min(ch.char_count)
                } else {
                    0
                }
            }
        };
        ch.source_for_counted_offset(char_offset)
            .unwrap_or(char_offset as u32)
    }

    /// Compute and persist exact position-based progress for any saved places that
    /// don't have a cached `progress` yet (e.g. places saved before this update or
    /// synced from Android/Dropbox).
    pub fn backfill_place_progress_async(&self, cx: &mut Context<Self>) {
        let targets = self.store.missing_place_progress_targets();
        if targets.is_empty() {
            return;
        }
        cx.spawn(async move |this, cx| {
            let computed = cx
                .background_executor()
                .spawn(async move {
                    let mut out = Vec::with_capacity(targets.len());
                    for (id, path, spine, offset) in targets {
                        if let Some(frac) =
                            crate::store::compute_place_progress_blocking(&path, spine, offset)
                        {
                            out.push((id, spine, offset, frac));
                        }
                    }
                    out
                })
                .await;
            if computed.is_empty() {
                return;
            }
            let _ = this.update(cx, |app, cx| {
                let mut any = false;
                for (id, spine, offset, frac) in computed {
                    if rs::update_place_progress(&id, spine, offset, frac) {
                        any = true;
                    }
                }
                if any {
                    let _ = rs::save();
                    app.store.refresh_reading_summary();
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Debounced, background-thread `Ctrl+F` in-book search so typing never stalls the UI thread.
    pub fn schedule_reader_search(&mut self, query: String, cx: &mut Context<Self>) {
        self.reader_search_seq = self.reader_search_seq.wrapping_add(1);
        let seq = self.reader_search_seq;
        // A new search needs its results shown.
        if self.reader_search_panel.is_bar() {
            self.reader_search_panel = Default::default();
        }
        let norm_q = hanstat_reading_core::search::norm_query(&query);
        self.reader_search_norm_query = Arc::new(norm_q);
        self.reader_search_active_hit = None;
        self.reader_pending_search_jump = None;
        if self.reader_search_norm_query.is_empty() {
            self.reader_search_hits = Arc::new(Vec::new());
            self.reader_search_searching = false;
            cx.notify();
            return;
        }
        let Some((chapters, search_lang)) = self
            .store
            .open_book
            .as_ref()
            .map(|b| (Arc::clone(&b.chapters), b.lang))
        else {
            self.reader_search_hits = Arc::new(Vec::new());
            self.reader_search_searching = false;
            cx.notify();
            return;
        };
        self.reader_search_searching = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(120))
                .await;
            let still_current = this
                .read_with(cx, |app, _| app.reader_search_seq == seq)
                .unwrap_or(false);
            if !still_current {
                return;
            }
            let hits = cx
                .background_executor()
                .spawn(async move {
                    crate::reader_state::search_chapters_for_lang(&chapters, &query, search_lang)
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.reader_search_seq == seq {
                    app.reader_search_hits = Arc::new(hits);
                    app.reader_search_searching = false;
                    app.reader_search_scroll
                        .scroll_to_item(0, gpui::ScrollStrategy::Top);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn current_reader_peek_snapshot(&self) -> Option<ReaderPeekReturn> {
        let open = self.store.open_book.as_ref()?;
        let ch_idx = open
            .current_chapter
            .min(open.chapters.len().saturating_sub(1));
        let char_offset = match self.reader_layout {
            ReaderLayoutMode::SinglePage | ReaderLayoutMode::TwoPageSpread => {
                let pages_match = self
                    .reader_pages_cache_key
                    .as_ref()
                    .is_some_and(|k| k.0 == open.id && k.1 == ch_idx && k.2 == self.reader_layout);
                if pages_match && !self.reader_pages_cache.is_empty() {
                    let cur = open.current_page.min(self.reader_pages_cache.len() - 1);
                    Some(self.reader_pages_cache[cur].chars_before as usize)
                } else {
                    open.pending_restore_offset
                }
            }
            ReaderLayoutMode::VisualNovel => {
                let vn_match = self
                    .vn_slides_cache_key
                    .as_ref()
                    .is_some_and(|k| k.0 == open.id && k.1 == ch_idx);
                if vn_match && !self.vn_slides_cache.is_empty() {
                    let cur = open.current_page.min(self.vn_slides_cache.len() - 1);
                    Some(self.vn_slides_cache[cur].chars_before as usize)
                } else {
                    open.pending_restore_offset
                }
            }
            ReaderLayoutMode::Vertical => {
                if self
                    .last_vertical_key
                    .as_ref()
                    .is_some_and(|(id, c)| id == &open.id && *c == ch_idx)
                {
                    let ch = &open.chapters[ch_idx];
                    self.last_vertical_para_byte_pages
                        .iter()
                        .find(|(_, _, pg)| *pg == open.current_page)
                        .map(|(p, r, _)| ch.utf16_for_para_byte(*p, r.start) as usize)
                        .or_else(|| {
                            self.last_vertical_para_pages
                                .iter()
                                .find(|(_, pg)| *pg == open.current_page)
                                .map(|(p, _)| ch.utf16_for_para_byte(*p, 0) as usize)
                        })
                } else {
                    open.pending_restore_offset
                }
            }
            ReaderLayoutMode::ContinuousScroll => {
                if let Some((_, ls)) = &self.reader_scroll_list {
                    let top_item = ls.logical_scroll_top().item_ix;
                    let block_ix = top_item.saturating_sub(1);
                    let ch = &open.chapters[ch_idx];
                    ch.blocks.iter().skip(block_ix).find_map(|b| {
                        if let crate::store::ChapterBlock::Paragraph { para_idx, .. } = b {
                            Some(ch.utf16_for_para_byte(*para_idx, 0) as usize)
                        } else {
                            None
                        }
                    })
                } else {
                    open.pending_restore_offset
                }
            }
        };
        Some(ReaderPeekReturn {
            chapter: ch_idx,
            page: open.current_page,
            char_offset,
        })
    }

    /// Push a reading place onto the 16-entry navigation back stack.
    pub fn push_reader_back_stack(&mut self, snap: ReaderPeekReturn) {
        if self.reader_back_stack.last().copied() == Some(snap) {
            self.reader_peek_return = Some(snap);
            return;
        }
        self.reader_back_stack.push(snap);
        if self.reader_back_stack.len() > 16 {
            let excess = self.reader_back_stack.len() - 16;
            self.reader_back_stack.drain(0..excess);
        }
        self.reader_peek_return = self.reader_back_stack.last().copied();
    }

    /// Clear the navigation back stack ("Read here" / explicit non-peek navigation).
    pub fn clear_reader_back_stack(&mut self) {
        self.reader_back_stack.clear();
        self.reader_peek_return = None;
    }

    /// Commit the current peeked location as the new reading place ("Read here").
    pub fn accept_reader_peek_here(&mut self, cx: &mut Context<Self>) {
        self.clear_reader_back_stack();
        self.save_reading_position();
        cx.notify();
    }

    /// Return from a link/search/bookmark peek back to the previous reading place on the 16-entry stack.
    pub fn return_from_reader_peek(&mut self, cx: &mut Context<Self>) {
        let ret = self
            .reader_back_stack
            .pop()
            .or_else(|| self.reader_peek_return.take());
        self.reader_peek_return = self.reader_back_stack.last().copied();
        let Some(ret) = ret else {
            return;
        };
        self.reader_pending_search_jump = None;
        let mut need_imgs: Option<usize> = None;
        if let Some(b) = &mut self.store.open_book {
            let clamped = ret.chapter.min(b.chapters.len().saturating_sub(1));
            let chapter_changed = clamped != b.current_chapter;
            b.ensure_chapter_loaded(clamped);
            b.current_chapter = clamped;
            b.current_page = ret.page;
            b.pending_restore_offset = ret.char_offset;
            if let Some(off) = ret.char_offset
                && let Some(ch) = b.chapters.get(clamped)
                && matches!(
                    self.reader_layout,
                    ReaderLayoutMode::Vertical | ReaderLayoutMode::ContinuousScroll
                )
            {
                let (para_idx, byte_offset) = ch.para_and_byte_for_utf16(off as u32);
                self.reader_pending_search_jump = Some(PendingSearchJump {
                    chapter: clamped,
                    para_idx,
                    byte_offset,
                });
            }
            if chapter_changed {
                need_imgs = Some(clamped);
                self.reader_pages_cache_key = None;
                self.vn_slides_cache_key = None;
                self.reader_scroll_list = None;
            }
            self.vn_reveal_start = None;
            self.vn_card_hidden = false;
            self.close_all_popups();
            cx.notify();
        }
        if let Some(ch) = need_imgs {
            self.ensure_chapter_images_async(ch, cx);
        }
    }

    /// Follow an EPUB `<a href>` internal link (optional `#fragment` anchor), pushing onto the 16-entry back stack.
    pub fn jump_to_epub_link(
        &mut self,
        target_spine: Option<usize>,
        fragment: Option<&str>,
        external_url: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        if let Some(url) = external_url {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(url.to_owned()));
            self.push_toast(format!("Copied external link: {url}"), cx);
            return;
        }
        let Some(target_spine) = target_spine else {
            return;
        };
        if let Some(snap) = self.current_reader_peek_snapshot() {
            self.push_reader_back_stack(snap);
        }
        let mut need_imgs: Option<usize> = None;
        if let Some(b) = &mut self.store.open_book {
            let target_ch = b
                .chapters
                .iter()
                .position(|c| c.spine_idx == target_spine)
                .unwrap_or_else(|| target_spine.min(b.chapters.len().saturating_sub(1)));
            let chapter_changed = target_ch != b.current_chapter;
            b.ensure_chapter_loaded(target_ch);
            if chapter_changed {
                b.current_chapter = target_ch;
                b.current_page = 0;
                b.pending_restore_offset = None;
                need_imgs = Some(target_ch);
                self.reader_pages_cache_key = None;
                self.vn_slides_cache_key = None;
                self.reader_scroll_list = None;
            }
            if let Some(frag) = fragment.filter(|f| !f.is_empty())
                && let Some(para_idx) = b.chapters[target_ch].para_for_anchor(frag)
            {
                self.reader_pending_search_jump = Some(PendingSearchJump {
                    chapter: target_ch,
                    para_idx,
                    byte_offset: 0,
                });
            } else if !chapter_changed {
                b.current_page = 0;
            }
            self.vn_reveal_start = None;
            self.vn_card_hidden = false;
            self.close_all_popups();
            cx.notify();
        }
        if let Some(ch) = need_imgs {
            self.ensure_chapter_images_async(ch, cx);
        }
    }

    /// Jump to a TOC item, honoring its `#fragment` anchor when present.
    pub fn jump_to_toc_item(
        &mut self,
        chapter_idx: usize,
        fragment: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        self.jump_reader_chapter(chapter_idx, false, cx);
        if let Some(frag) = fragment.filter(|f| !f.is_empty())
            && let Some(b) = &mut self.store.open_book
        {
            let clamped = chapter_idx.min(b.chapters.len().saturating_sub(1));
            b.ensure_chapter_loaded(clamped);
            if let Some(para_idx) = b.chapters[clamped].para_for_anchor(frag) {
                self.reader_pending_search_jump = Some(PendingSearchJump {
                    chapter: clamped,
                    para_idx,
                    byte_offset: 0,
                });
                cx.notify();
            }
        }
    }

    /// Jump to an exact `(chapter, start_utf16)` position for a bookmark or saved passage.
    pub fn jump_to_saved_item(
        &mut self,
        chapter: usize,
        start_utf16: u32,
        is_peek: bool,
        cx: &mut Context<Self>,
    ) {
        if is_peek && let Some(snap) = self.current_reader_peek_snapshot() {
            self.push_reader_back_stack(snap);
        }
        let mut need_imgs: Option<usize> = None;
        if let Some(b) = &mut self.store.open_book {
            let clamped = chapter.min(b.chapters.len().saturating_sub(1));
            let chapter_changed = clamped != b.current_chapter;
            b.ensure_chapter_loaded(clamped);
            if chapter_changed {
                b.current_chapter = clamped;
                b.current_page = 0;
                need_imgs = Some(clamped);
                self.reader_pages_cache_key = None;
                self.vn_slides_cache_key = None;
                self.reader_scroll_list = None;
            }
            if !is_peek {
                self.reader_back_stack.clear();
                self.reader_peek_return = None;
            }
            if start_utf16 > 0 {
                let (para_idx, byte_offset) =
                    b.chapters[clamped].para_and_byte_for_utf16(start_utf16);
                b.pending_restore_offset = None;
                self.reader_pending_search_jump = Some(PendingSearchJump {
                    chapter: clamped,
                    para_idx,
                    byte_offset,
                });
            } else {
                b.current_page = 0;
                b.pending_restore_offset = None;
                self.reader_pending_search_jump = None;
            }
            self.vn_reveal_start = None;
            self.vn_card_hidden = false;
            self.close_all_popups();
            if !is_peek {
                self.save_reading_position();
            }
            cx.notify();
        }
        if let Some(ch) = need_imgs {
            self.ensure_chapter_images_async(ch, cx);
        }
    }

    /// Open the Private Note editor modal for a bookmark or saved passage.
    pub fn open_saved_item_note_editor(
        &mut self,
        book_id: String,
        item_id: String,
        is_bookmark: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(item) = self.bookmarks.find_item(&book_id, &item_id).cloned() else {
            return;
        };
        let initial_note = item.note.clone();
        self.reader_note_editor = Some(ReaderNoteEditor {
            book_id,
            item_id,
            is_bookmark,
            chapter_label: item.chapter_label,
            excerpt: item.excerpt,
        });
        self.reader_note_input.update(cx, |inp, cx| {
            inp.set_value(&initial_note);
            cx.notify();
        });
        cx.notify();
    }

    /// Save the edited private note back to `BookmarksStore` (synced via LAN & Dropbox).
    pub fn save_saved_item_note(&mut self, cx: &mut Context<Self>) {
        let Some(ed) = self.reader_note_editor.take() else {
            return;
        };
        let note = self.reader_note_input.read(cx).value.trim().to_owned();
        if self.bookmarks.update_note(&ed.book_id, &ed.item_id, note) {
            self.push_toast("Saved private note", cx);
        }
        cx.notify();
    }

    /// Request deletion of a bookmark or passage; prompts for confirmation when it carries a non-empty note.
    pub fn request_delete_saved_item(
        &mut self,
        book_id: String,
        item_id: String,
        is_bookmark: bool,
        cx: &mut Context<Self>,
    ) {
        if let Some(item) = self.bookmarks.find_item(&book_id, &item_id)
            && !item.note.trim().is_empty()
        {
            self.reader_delete_confirm = Some(ReaderDeleteConfirm {
                book_id,
                item_id,
                is_bookmark,
                excerpt: item.excerpt.clone(),
                note: item.note.clone(),
            });
            cx.notify();
            return;
        }
        if is_bookmark {
            self.bookmarks.remove_bookmark_by_id(&book_id, &item_id);
        } else {
            self.bookmarks.remove_passage_by_id(&book_id, &item_id);
        }
        cx.notify();
    }

    pub fn confirm_delete_saved_item(&mut self, cx: &mut Context<Self>) {
        let Some(del) = self.reader_delete_confirm.take() else {
            return;
        };
        if del.is_bookmark {
            self.bookmarks
                .remove_bookmark_by_id(&del.book_id, &del.item_id);
        } else {
            self.bookmarks
                .remove_passage_by_id(&del.book_id, &del.item_id);
        }
        cx.notify();
    }

    /// Create an Anki card directly from selected text or a saved bookmark/passage (pre-filling its note).
    pub fn create_anki_card_from_text(
        &mut self,
        text: String,
        context_sentence: Option<String>,
        note: String,
        chapter_idx: Option<usize>,
        para_idx: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return;
        }
        let (lang, book_title) = self
            .store
            .open_book
            .as_ref()
            .map(|b| (b.lang, b.title.clone()))
            .unwrap_or((self.library_lang, String::new()));
        let profile = self.dict_engine.config.anki.profile(lang);
        if !self.dict_engine.config.anki.enabled || !profile.configured() {
            self.push_toast(
                "Configure AnkiConnect deck & note type in Settings → Anki first",
                cx,
            );
            return;
        }
        let sentence = context_sentence
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| trimmed.to_owned());
        let mut cloze = hanstat_reading_core::anki_template::AnkiSentenceCloze::default();
        if let Some(pos) = sentence.find(trimmed) {
            cloze.prefix = sentence[..pos].to_owned();
            cloze.body = trimmed.to_owned();
            cloze.suffix = sentence[pos + trimmed.len()..].to_owned();
            cloze.sentence_byte_range = Some(pos..pos + trimmed.len());
        } else {
            cloze.body = trimmed.to_owned();
            cloze.suffix = sentence;
        }
        let data = AnkiCardData {
            headword: trimmed.to_owned(),
            book_word: trimmed.to_owned(),
            lang,
            typed_definition: note,
            cloze,
            book_title,
            ..Default::default()
        };
        self.anki_connect_add_lookup(data, chapter_idx, para_idx, false, cx);
    }

    /// Import a `.ttf`/`.otf`/`.ttc`/`.otc` font file via file picker into `%LOCALAPPDATA%\hanstat\fonts`.
    pub fn import_user_font_dialog(&mut self, cx: &mut Context<Self>) {
        let Some(path) = rfd::FileDialog::new()
            .set_title("Import Reader Font")
            .add_filter("Fonts", &["ttf", "otf", "ttc", "otc"])
            .pick_file()
        else {
            return;
        };
        match crate::fonts::import_user_font_file(&path) {
            Ok(dest) => {
                let name = dest
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("font")
                    .to_owned();
                crate::sync_files::note_added("font", &[&name]);
                self.push_toast(format!("Imported font {name} — rescanning…"), cx);
                self.scan_reader_fonts_async(cx);
            }
            Err(e) => {
                self.push_toast(e, cx);
            }
        }
    }

    /// Remove a user-imported font family from `%LOCALAPPDATA%\hanstat\fonts`.
    pub fn remove_user_font(
        &mut self,
        family_name: &str,
        everywhere: bool,
        cx: &mut Context<Self>,
    ) -> Result<String, String> {
        let fam = self
            .reader_fonts
            .iter()
            .find(|f| f.name.eq_ignore_ascii_case(family_name))
            .cloned()
            .ok_or("This font is no longer here.")?;
        let removed = crate::fonts::remove_user_font_family(&fam)?;
        crate::sync_files::note_deleted("font", &removed, everywhere);
        self.scan_reader_fonts_async(cx);
        Ok(format!("Removed font “{}”", fam.name))
    }

    /// Effective font size for the currently open book (per-book override if set, else global).
    pub fn effective_reader_font_size(&self) -> f32 {
        self.store
            .open_book
            .as_ref()
            .and_then(|b| self.reader_prefs.book_overrides.get(&b.id))
            .and_then(|ov| ov.size)
            .unwrap_or(self.reader_font_size)
            .clamp(12.0, 44.0)
    }

    /// Effective line spacing multiplier for the currently open book.
    pub fn effective_reader_line_height(&self) -> f32 {
        self.store
            .open_book
            .as_ref()
            .and_then(|b| self.reader_prefs.book_overrides.get(&b.id))
            .and_then(|ov| ov.line_spacing)
            .unwrap_or(self.reader_line_height)
            .clamp(1.2, 2.6)
    }

    /// Effective horizontal & vertical margin scales (`0.5..=2.0`).
    pub fn effective_reader_margins_hv(&self) -> (f32, f32) {
        let base = self.reader_prefs.margins.clamp(0.5, 2.0);
        let h = self.reader_prefs.margins_h.unwrap_or(base).clamp(0.5, 2.0);
        let v = self.reader_prefs.margins_v.unwrap_or(base).clamp(0.5, 2.0);
        (h, v)
    }

    /// Effective reader theme (honors per-book override, then `"Follow app"`, then selected reader theme).
    pub fn effective_reader_theme(&self) -> crate::theme::ReaderTheme {
        if let Some(ov_id) = self
            .store
            .open_book
            .as_ref()
            .filter(|_| self.route != Route::Comics)
            .and_then(|b| self.reader_prefs.book_overrides.get(&b.id))
            .and_then(|ov| ov.theme.as_deref())
        {
            return crate::theme::resolve_reader_theme(ov_id, &self.custom_themes);
        }
        if self.reader_prefs.follow_app_theme {
            let follow_id = if self.dark_mode {
                "catppuccin-mocha"
            } else {
                "catppuccin-latte"
            };
            return crate::theme::resolve_reader_theme(follow_id, &self.custom_themes);
        }
        crate::theme::resolve_reader_theme(&self.reader_theme_id, &self.custom_themes)
    }

    /// Jump directly to a specific `Ctrl+F` search hit (exact chapter, paragraph, and page/slide).
    pub fn jump_to_search_hit(&mut self, hit_idx: usize, cx: &mut Context<Self>) {
        let Some(hit) = self.reader_search_hits.get(hit_idx).cloned() else {
            return;
        };
        if self.reader_back_stack.is_empty()
            && let Some(snap) = self.current_reader_peek_snapshot()
        {
            self.push_reader_back_stack(snap);
        }
        let mut need_imgs: Option<usize> = None;
        if let Some(b) = &mut self.store.open_book {
            let clamped = hit.chapter.min(b.chapters.len().saturating_sub(1));
            let chapter_changed = clamped != b.current_chapter;
            b.ensure_chapter_loaded(clamped);
            if chapter_changed {
                b.current_chapter = clamped;
                b.current_page = 0;
                b.pending_restore_offset = None;
                need_imgs = Some(clamped);
                self.reader_pages_cache_key = None;
                self.vn_slides_cache_key = None;
                self.reader_scroll_list = None;
            }
            self.reader_pending_search_jump = Some(PendingSearchJump {
                chapter: clamped,
                para_idx: hit.para_idx,
                byte_offset: hit.byte_range.start,
            });
            self.reader_search_active_hit = Some(hit_idx);
            self.reader_search_jumps += 1;
            self.vn_reveal_start = None;
            self.vn_card_hidden = false;
            self.close_all_popups();
            if let Some(tr) = self.reader_translation.take() {
                tr.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            cx.notify();
        }
        if let Some(ch) = need_imgs {
            self.ensure_chapter_images_async(ch, cx);
        }
    }

    /// Step to the next (`delta > 0`) or previous (`delta < 0`) search result, wrapping around.
    pub fn step_reader_search_hit(&mut self, delta: isize, cx: &mut Context<Self>) {
        let len = self.reader_search_hits.len();
        if len == 0 {
            return;
        }
        let next = match self.reader_search_active_hit {
            Some(cur) => {
                if delta >= 0 {
                    (cur + 1) % len
                } else {
                    (cur + len - 1) % len
                }
            }
            None => {
                if delta >= 0 {
                    0
                } else {
                    len - 1
                }
            }
        };
        self.reader_search_scroll
            .scroll_to_item(next, gpui::ScrollStrategy::Center);
        self.jump_to_search_hit(next, cx);
    }

    /// Decode missing embedded images for chapter `ch_idx` on a background thread
    /// so opening books and turning to illustrated chapters never block the UI thread.
    pub fn ensure_chapter_images_async(&mut self, ch_idx: usize, cx: &mut Context<Self>) {
        let Some((book_id, epub, paths)) = self.store.open_book.as_ref().and_then(|b| {
            b.missing_chapter_image_paths(ch_idx)
                .map(|(epub, paths)| (b.id.clone(), epub, paths))
        }) else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let decoded = cx
                .background_executor()
                .spawn(async move { crate::store::decode_chapter_images_blocking(&epub, &paths) })
                .await;
            if decoded.is_empty() {
                return;
            }
            let _ = this.update(cx, |app, cx| {
                if let Some(ob) = &mut app.store.open_book
                    && ob.id == book_id
                {
                    ob.insert_decoded_images(decoded);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn jump_reader_chapter(&mut self, chapter: usize, is_peek: bool, cx: &mut Context<Self>) {
        let peek_snap = if is_peek {
            self.current_reader_peek_snapshot()
        } else {
            None
        };
        let mut need_imgs: Option<usize> = None;
        let should_jump = self.store.open_book.as_ref().is_some_and(|b| {
            let clamped = chapter.min(b.chapters.len().saturating_sub(1));
            clamped != b.current_chapter || !is_peek
        });
        if should_jump {
            if is_peek {
                if let Some(snap) = peek_snap {
                    self.push_reader_back_stack(snap);
                }
            } else {
                self.clear_reader_back_stack();
            }
        }
        if let Some(b) = &mut self.store.open_book {
            let clamped = chapter.min(b.chapters.len().saturating_sub(1));
            if should_jump {
                b.current_chapter = clamped;
                b.current_page = 0;
                b.pending_restore_offset = None;
                self.reader_pending_search_jump = None;
                need_imgs = Some(clamped);
                self.reader_pages_cache_key = None;
                self.vn_slides_cache_key = None;
                self.reader_scroll_list = None;
                self.vn_reveal_start = None;
                self.vn_card_hidden = false;
                self.close_all_popups();
                if let Some(tr) = self.reader_translation.take() {
                    tr.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                }
                if !is_peek {
                    self.save_reading_position();
                }
                cx.notify();
            }
        }
        if let Some(ch) = need_imgs {
            self.ensure_chapter_images_async(ch, cx);
        }
    }

    pub fn scan_reader_fonts_async(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let scanned = cx
                .background_executor()
                .spawn(async { crate::fonts::scan_disk_cjk_fonts_bg() })
                .await;
            let _ = this.update(cx, |app, cx| {
                let mut fams = crate::fonts::finalize_scanned_fonts(scanned, cx);
                crate::fonts::ensure_prefs_fonts_loaded(&app.reader_prefs, &mut fams, cx);
                if let Some(ref zh_ui) = app.store.settings.chinese_ui_font {
                    let _ = crate::fonts::ensure_reader_font_loaded(&mut fams, zh_ui, cx);
                }
                app.reader_fonts = fams;
                app.reader_fonts_scanned = true;
                cx.notify();
            });
        })
        .detach();
    }

    /// The 简/繁 button: the first click converts the whole book (in the background, then cached
    /// on disk); later clicks swap between the converted text and the book's own.
    pub fn toggle_reader_script(&mut self, cx: &mut Context<Self>) {
        let Some(open) = &mut self.store.open_book else {
            return;
        };
        if open.script.busy {
            return;
        }
        let id = open.id.clone();
        if open.script.shown {
            crate::script_view::set_shown(open, false);
            self.script_saved.set(&id, false);
            self.after_script_swap(cx);
        } else if open.script.conversion.is_some() {
            crate::script_view::set_shown(open, true);
            self.script_saved.set(&id, true);
            self.after_script_swap(cx);
        } else {
            self.start_script_conversion(true, cx);
        }
    }

    /// Converts the open book and shows it converted; `by_click` also saves the state.
    fn start_script_conversion(&mut self, by_click: bool, cx: &mut Context<Self>) {
        let official = self.reader_prefs.official_forms;
        let Some(open) = &mut self.store.open_book else {
            return;
        };
        if !open.lang.is_zh() {
            return;
        }
        // Unknown while only the cover is loaded: the job decides from the whole book.
        let direction =
            crate::script_view::book_direction_probing_epub(&open.chapters, open.epub.as_ref());
        let job = crate::script_view::Job::of(open, direction, official);
        open.script.busy = true;
        let id = open.id.clone();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let done = cx
                .background_executor()
                .spawn(async move { job.run() })
                .await;
            let _ = this.update(cx, |app, cx| {
                let Some(open) = app.store.open_book.as_mut().filter(|b| b.id == id) else {
                    return;
                };
                open.script.busy = false;
                match done {
                    Ok(done) => {
                        open.apply_hydrated_chapters(done.hydrated);
                        open.script.conversion = Some(Arc::new(done.conversion));
                        crate::script_view::set_shown(open, true);
                        if by_click {
                            app.script_saved.set(&id, true);
                        }
                        app.after_script_swap(cx);
                    }
                    Err(e) => app.push_toast(e, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// After a book is opened: shows it converted again if it was left that way.
    /// Shows the open book the way its saved (or synced) state says.
    pub fn restore_reader_script(&mut self, cx: &mut Context<Self>) {
        let Some(open) = &mut self.store.open_book else {
            return;
        };
        let wanted = self.script_saved.shown(&open.id);
        if !open.lang.is_zh() || open.script.busy || open.script.shown == wanted {
            return;
        }
        if !wanted {
            crate::script_view::set_shown(open, false);
            self.after_script_swap(cx);
        } else if open.script.conversion.is_some() {
            crate::script_view::set_shown(open, true);
            self.after_script_swap(cx);
        } else {
            self.start_script_conversion(false, cx);
        }
    }

    /// Official forms (臺, 祕, 瞭解) instead of the common ones in Traditional output.
    pub fn set_script_official_forms(&mut self, official: bool, cx: &mut Context<Self>) {
        if self.reader_prefs.official_forms == official {
            return;
        }
        self.reader_prefs.official_forms = official;
        self.save_reader_prefs();
        let Some(open) = &mut self.store.open_book else {
            return;
        };
        let was_shown = open.script.shown;
        crate::script_view::set_shown(open, false);
        open.script.conversion = None;
        if was_shown {
            self.start_script_conversion(false, cx);
        }
        self.after_script_swap(cx);
    }

    /// The shown text changed: drop what was laid out or found in the old one.
    fn after_script_swap(&mut self, cx: &mut Context<Self>) {
        self.reader_pages_cache_key = None;
        self.vn_slides_cache_key = None;
        crate::reader_state::invalidate_word_mark_cache();
        if self.reader_search_open {
            let q = self.reader_search_input.read(cx).value.clone();
            if !q.trim().is_empty() {
                self.schedule_reader_search(q, cx);
            }
        }
        cx.notify();
    }

    pub fn sync_tts_slot_for_book(&mut self, lang: Lang, cx: &mut Context<Self>) {
        let target = match lang {
            Lang::Ko => crate::tts_engine::VoiceLangSlot::Korean,
            Lang::Ja => crate::tts_engine::VoiceLangSlot::Japanese,
            Lang::En => crate::tts_engine::VoiceLangSlot::English,
            Lang::De => crate::tts_engine::VoiceLangSlot::German,
            Lang::Fr => crate::tts_engine::VoiceLangSlot::French,
            Lang::Es => crate::tts_engine::VoiceLangSlot::Spanish,
            Lang::Zh => match self.tts.config.active_slot {
                crate::tts_engine::VoiceLangSlot::Simplified
                | crate::tts_engine::VoiceLangSlot::Traditional => self.tts.config.active_slot,
                _ => crate::tts_engine::VoiceLangSlot::Simplified,
            },
        };
        if self.tts.config.active_slot != target {
            self.tts.config.switch_slot(target);
            self.tts_pause_for_popup = self.tts.config.pause_for_popup;
            self.azure_live_voices.clear();
            let next_instruct = self.tts.config.local_instruct.clone();
            self.local_instruct_input.update(cx, |inp, cx| {
                inp.set_value(next_instruct);
                cx.notify();
            });
        }
    }

    pub fn open_path_in_reader(
        &mut self,
        path: &std::path::Path,
        title: Option<&str>,
        navigate_to_reader: bool,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        self.tts.stop();
        self.tts.clear_error();
        self.reader_tts_playing = false;
        self.flush_reading_session();
        self.store.open_book_from_path(path, None, title)?;
        self.restore_reader_script(cx);
        let (ch_idx, open_lang_slot, rid) = match &self.store.open_book {
            Some(b) => (b.current_chapter, b.lang, b.id.clone()),
            None => return Ok(()),
        };
        self.sync_tts_slot_for_book(open_lang_slot, cx);
        self.reader_pages_cache_key = None;
        self.vn_slides_cache_key = None;
        self.reader_scroll_list = None;
        self.vn_reveal_start = None;
        self.vn_card_hidden = false;
        self.close_reader_overlays();
        self.close_all_popups();
        self.clear_reader_back_stack();
        self.reader_note_editor = None;
        self.reader_delete_confirm = None;
        self.dismiss_reader_translation();
        self.reader_revealed_spoilers.clear();
        self.reader_search_hits = Arc::new(Vec::new());
        self.reader_search_norm_query = Arc::new(Vec::new());
        self.reader_search_active_hit = None;
        self.reader_search_searching = false;
        self.reader_pending_search_jump = None;
        self.reader_search_input.update(cx, |inp, cx| {
            inp.set_value("");
            cx.notify();
        });
        self.reader_timer.reset();
        let hist_path = hanstat::history::History::path();
        let prof_path = hanstat::profile::path_in(&hist_path, &rid);
        self.book_word_counts =
            crate::dict_popup::WordCounts::of_single(&prof_path).map(std::sync::Arc::new);
        let open_lang = self
            .store
            .open_book
            .as_ref()
            .map(|b| b.lang)
            .unwrap_or(Lang::Zh);
        if open_lang.is_zh() {
            let user_names: Vec<String> = self.user_names.iter().cloned().collect();
            let pref_kind = self.store.settings.segmenter_kind();
            let prof_for_cutter = prof_path.clone();
            cx.spawn(async move |this, cx| {
                let cutter = cx
                    .background_executor()
                    .spawn(async move {
                        crate::reader_state::build_chinese_cutter_for_book(
                            &prof_for_cutter,
                            &user_names,
                            pref_kind,
                        )
                    })
                    .await;
                let _ = this.update(cx, |_, cx| {
                    crate::reader_state::set_active_chinese_cutter(cutter);
                    cx.notify();
                });
            })
            .detach();
        } else {
            crate::reader_state::set_active_chinese_cutter(None);
        }
        self.ensure_chapter_images_async(ch_idx, cx);
        self.spawn_hydrate_unloaded_chapters(cx);
        self.trigger_book_analysis(cx);
        if navigate_to_reader {
            self.navigate(Route::Reader, cx);
        }
        Ok(())
    }

    pub fn open_book_in_reader(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.reader_then.take().is_some() {
            crate::reader_state::invalidate_word_mark_cache();
        }
        let switching_book_in_reader = self.route == Route::Reader
            && self.store.open_book.as_ref().is_some_and(|b| b.id != id);
        self.tts.stop();
        self.tts.clear_error();
        self.reader_tts_playing = false;
        self.book_sessions_expanded = false;
        if switching_book_in_reader {
            self.finish_reading_session(false, true, false, cx);
        } else {
            self.flush_reading_session();
        }
        // Fast path: if this exact book is already open in memory, switch straight to Reader!
        if let Some((cur_ch, open_lang_slot)) = self
            .store
            .open_book
            .as_ref()
            .filter(|b| b.id == id)
            .map(|b| (b.current_chapter, b.lang))
        {
            self.sync_tts_slot_for_book(open_lang_slot, cx);
            self.reader_pages_cache_key = None;
            self.vn_slides_cache_key = None;
            self.vn_reveal_start = None;
            self.vn_card_hidden = false;
            self.close_reader_overlays();
            self.clear_reader_back_stack();
            self.reader_note_editor = None;
            self.reader_delete_confirm = None;
            self.dismiss_reader_translation();
            self.reader_timer.reset();
            self.ensure_chapter_images_async(cur_ch, cx);
            if self.full_analysis.as_ref().is_none_or(|a| a.id != id) {
                self.trigger_book_analysis(cx);
            }
            self.navigate(Route::Reader, cx);
            return;
        }
        let (path, rid, title) = match self.store.resolve_book_open_target(id) {
            Ok(t) => t,
            Err(e) => {
                self.push_toast(e, cx);
                return;
            }
        };
        let need_cover = !self.store.covers.contains_key(&rid);
        self.book_open_gen = self.book_open_gen.wrapping_add(1);
        let run_gen = self.book_open_gen;
        let user_names_zh: Vec<String> = self.user_names.iter().cloned().collect();
        let pref_kind = self.store.settings.segmenter_kind();
        cx.spawn(async move |this, cx| {
            let loaded = cx
                .background_executor()
                .spawn(async move {
                    let book_res = crate::store::load_open_book_blocking(
                        &path,
                        Some(&rid),
                        Some(&title),
                        need_cover,
                    );
                    let hist_path = hanstat::history::History::path();
                    let prof_path = hanstat::profile::path_in(&hist_path, &rid);
                    let word_counts = crate::dict_popup::WordCounts::of_single(&prof_path)
                        .map(std::sync::Arc::new);
                    let chinese_cutter =
                        if book_res.as_ref().is_ok_and(|(open, _)| open.lang.is_zh()) {
                            crate::reader_state::build_chinese_cutter_for_book(
                                &prof_path,
                                &user_names_zh,
                                pref_kind,
                            )
                        } else {
                            None
                        };
                    (book_res, word_counts, chinese_cutter, rid)
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.book_open_gen != run_gen {
                    return;
                }
                let (book_res, word_counts, chinese_cutter, rid) = loaded;
                match book_res {
                    Ok((open, cover)) => {
                        let ch_idx = open.current_chapter;
                        let open_lang_slot = open.lang;
                        crate::reader_state::set_active_chinese_cutter(chinese_cutter);
                        app.store.install_open_book(open, cover);
                        app.apply_layout_for_open_book();
                        app.restore_reader_script(cx);
                        app.sync_tts_slot_for_book(open_lang_slot, cx);
                        app.reader_pages_cache_key = None;
                        app.reader_scroll_list = None;
                        app.vn_slides_cache_key = None;
                        app.vn_reveal_start = None;
                        app.vn_card_hidden = false;
                        app.close_reader_overlays();
                        app.clear_reader_back_stack();
                        app.reader_note_editor = None;
                        app.reader_delete_confirm = None;
                        app.dismiss_reader_translation();
                        app.reader_revealed_spoilers.clear();
                        app.reader_search_hits = Arc::new(Vec::new());
                        app.reader_search_norm_query = Arc::new(Vec::new());
                        app.reader_search_active_hit = None;
                        app.reader_search_searching = false;
                        app.reader_pending_search_jump = None;
                        app.reader_search_input
                            .update(cx, |inp, _| inp.set_value(""));
                        app.reader_timer.reset();
                        app.book_word_counts = word_counts;
                        app.ensure_chapter_images_async(ch_idx, cx);
                        app.spawn_hydrate_unloaded_chapters(cx);
                        if app.full_analysis.as_ref().is_none_or(|a| a.id != rid) {
                            app.trigger_book_analysis(cx);
                        }
                        app.navigate(Route::Reader, cx);
                    }
                    Err(e) => app.push_toast(e, cx),
                }
            });
        })
        .detach();
    }

    pub fn open_book_in_analysis(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.store.open_book.as_ref().is_none_or(|b| b.id != id) {
            self.book_sessions_expanded = false;
        }
        if self.store.open_book.as_ref().is_some_and(|b| b.id == id) {
            self.book_tab = BookTab::Overview;
            self.navigate(Route::Book, cx);
            if self.full_analysis.as_ref().is_none_or(|a| a.id != id) {
                self.trigger_book_analysis(cx);
            }
            return;
        }
        let (path, rid, title) = match self.store.resolve_book_open_target(id) {
            Ok(t) => t,
            Err(e) => {
                self.push_toast(e, cx);
                return;
            }
        };
        let need_cover = !self.store.covers.contains_key(&rid);
        self.book_open_gen = self.book_open_gen.wrapping_add(1);
        let run_gen = self.book_open_gen;
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    crate::store::load_open_book_blocking(
                        &path,
                        Some(&rid),
                        Some(&title),
                        need_cover,
                    )
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.book_open_gen != run_gen {
                    return;
                }
                match res {
                    Ok((open, cover)) => {
                        app.store.install_open_book(open, cover);
                        app.apply_layout_for_open_book();
                        app.restore_reader_script(cx);
                        app.spawn_hydrate_unloaded_chapters(cx);
                        app.book_tab = BookTab::Overview;
                        app.navigate(Route::Book, cx);
                        app.trigger_book_analysis(cx);
                    }
                    Err(e) => app.push_toast(e, cx),
                }
            });
        })
        .detach();
    }

    pub fn handle_dropped_paths(&mut self, paths: &ExternalPaths, cx: &mut Context<Self>) {
        self.open_paths(paths.paths().to_vec(), cx);
    }

    fn open_other_paths(&mut self, all: Vec<std::path::PathBuf>, cx: &mut Context<Self>) {
        let Some(path) = all.first().cloned() else {
            return;
        };
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase)
            .unwrap_or_default();
        match ext.as_str() {
            "epub" | "txt" => {
                let extra: Vec<std::path::PathBuf> = all
                    .into_iter()
                    .skip(1)
                    .filter(|p| {
                        p.extension().and_then(|e| e.to_str()).is_some_and(|e| {
                            e.eq_ignore_ascii_case("epub") || e.eq_ignore_ascii_case("txt")
                        })
                    })
                    .collect();
                self.open_import(path, extra, cx);
            }
            "zip" => self.import_yomitan_bg(path, false, cx),
            "json" => self.import_yomitan_bg(path, true, cx),
            "hbook" => self.import_hbook_path(path, cx),
            _ => self.push_toast(
                if self.store.settings.comics {
                    "Drop an .epub, .txt, .hbook, comic, Yomitan .zip or collection .json"
                } else {
                    "Drop an .epub, .txt, .hbook, Yomitan .zip or collection .json"
                },
                cx,
            ),
        }
    }

    fn replace_edition(&mut self, old: &str, new: &str, cx: &mut Context<Self>) {
        let place = rs::left_at(old);
        self.store.covers.remove(old);
        self.store.rekey_book(old, new, &[]);
        self.lt_rekey(old, new);
        if let Err(err) = self.store.history.remove(old) {
            self.push_toast(err, cx);
        }
        if let Some(mut place) = place {
            if let Some(book) = self.store.open_book.as_mut().filter(|b| b.id == new) {
                let last = book.chapters.len().saturating_sub(1) as u32;
                if place.spine > last {
                    place.spine = last;
                    place.offset = 0;
                    place.source = None;
                }
                book.current_chapter = place.spine as usize;
                book.pending_restore_offset = Some(place.offset as usize);
            }
            rs::set_left_at_progress(
                new,
                place.spine as usize,
                place.offset as usize,
                place.source,
                place.progress,
            );
            let _ = rs::save();
        }
    }

    fn open_import(
        &mut self,
        path: std::path::PathBuf,
        extra: Vec<std::path::PathBuf>,
        cx: &mut Context<Self>,
    ) {
        let comics = self.store.settings.comics;
        cx.spawn(async move |this, cx| {
            let loaded = cx
                .background_executor()
                .spawn(async move {
                    let loaded = crate::store::load_open_book_blocking(&path, None, None, true);
                    let is_epub = path
                        .extension()
                        .is_some_and(|e| e.eq_ignore_ascii_case("epub"));
                    let comic = comics
                        && is_epub
                        && loaded.is_ok()
                        && hanstat::comics::is_comic_epub(&path);
                    loaded.map(|(open, cover)| (open, cover, comic.then_some(path)))
                })
                .await;
            let _ = this.update(cx, |app, cx| match loaded {
                Ok((open, cover, comic)) => {
                    let incoming = IncomingBook::Document(Box::new(open), cover);
                    if let Some(path) = comic {
                        app.comic_epub = Some(ComicEpub {
                            path,
                            incoming,
                            extra,
                        });
                        app.push_modal(ActiveModal::ComicEpub);
                        cx.notify();
                    } else {
                        app.finish_open_import(incoming, extra, cx);
                    }
                }
                Err(e) => app.push_toast(e, cx),
            });
        })
        .detach();
    }

    fn finish_open_import(
        &mut self,
        incoming: IncomingBook,
        extra: Vec<std::path::PathBuf>,
        cx: &mut Context<Self>,
    ) {
        if extra.is_empty() {
            self.check_duplicate(incoming, cx);
        } else {
            self.finish_manual_import(incoming, None, cx);
            self.enqueue_import_paths(extra, cx);
        }
    }

    pub fn resolve_comic_epub(&mut self, comic: bool, cx: &mut Context<Self>) {
        let Some(pending) = self.comic_epub.take() else {
            return;
        };
        self.close_active_modal(None, cx);
        if comic {
            self.add_comics(vec![pending.path], cx);
            let mut extra = pending.extra;
            if !extra.is_empty() {
                let first = extra.remove(0);
                self.open_import(first, extra, cx);
            }
        } else {
            self.finish_open_import(pending.incoming, pending.extra, cx);
        }
    }

    /// Dropped or picked files: comics go to Comics, the rest where it always
    /// went. A ZIP is looked into first, off the UI thread.
    pub fn open_paths(&mut self, paths: Vec<std::path::PathBuf>, cx: &mut Context<Self>) {
        let is_ours = |p: &std::path::PathBuf| {
            p.is_dir()
                || hanstat::comics::is_archive(&p.to_string_lossy())
                || p.extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("mokuro"))
        };
        let comics_on = self.store.settings.comics;
        if !comics_on && paths.iter().any(|p| hanstat::comics::is_comic_file(p)) {
            self.push_toast(
                "Comics are experimental. Turn them on in Settings > Comics.",
                cx,
            );
            return;
        }
        if !comics_on || !paths.iter().any(is_ours) {
            self.open_other_paths(paths, cx);
            return;
        }
        cx.spawn(async move |this, cx| {
            let sorted = cx
                .background_executor()
                .spawn(async move {
                    let sorted = paths.into_iter().map(|p| (hanstat::comics::sort(&p), p));
                    sorted.collect::<Vec<_>>()
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                use hanstat::comics::Sort;
                let (mut comics, mut others) = (Vec::new(), Vec::new());
                for (sort, path) in sorted {
                    match sort {
                        Sort::Comic => comics.push(path),
                        Sort::Dictionary | Sort::NotOurs => others.push(path),
                        Sort::Unknown => {
                            let name = path.file_name().unwrap_or_default().to_string_lossy();
                            let text =
                                format!("{name} holds neither a comic nor a Yomitan dictionary");
                            app.push_toast(text, cx);
                        }
                    }
                }
                if !comics.is_empty() {
                    app.add_comics(comics, cx);
                }
                app.open_other_paths(others, cx);
            });
        })
        .detach();
    }

    fn check_duplicate(&mut self, incoming: IncomingBook, cx: &mut Context<Self>) {
        let (id, title) = match &incoming {
            IncomingBook::Document(open, _) => (&open.id, open.title.clone()),
            IncomingBook::Package { id, title, .. } => (id, title.clone()),
        };
        let norm = conflict_title(&title);
        if self.store.history.find(id).is_none()
            && !norm.is_empty()
            && let Some(old) = self
                .store
                .books
                .iter()
                .find(|b| conflict_title(&b.title) == norm)
        {
            self.duplicate_book = Some(DuplicateBook {
                title,
                old_id: old.id.clone(),
                incoming,
            });
            self.push_modal(ActiveModal::DuplicateBook);
            cx.notify();
            return;
        }
        self.finish_manual_import(incoming, None, cx);
    }

    pub fn resolve_duplicate(&mut self, replace: bool, cx: &mut Context<Self>) {
        let Some(pending) = self.duplicate_book.take() else {
            return;
        };
        self.close_active_modal(None, cx);
        self.finish_manual_import(pending.incoming, replace.then_some(pending.old_id), cx);
    }

    fn finish_manual_import(
        &mut self,
        incoming: IncomingBook,
        replace: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let (open, cover) = match incoming {
            IncomingBook::Document(open, cover) => (open, cover),
            IncomingBook::Package { path, id, .. } => {
                self.install_hbook(path, id, replace, cx);
                return;
            }
        };
        self.flush_reading_session();
        let lang = open.lang;
        self.store.install_open_book(*open, cover);
        self.apply_layout_for_open_book();
        self.restore_reader_script(cx);
        self.spawn_hydrate_unloaded_chapters(cx);
        self.book_tab = BookTab::Overview;
        self.navigate(Route::Book, cx);
        self.analyse_import(replace, cx);
        self.maybe_prompt_new_languages(&[lang], cx);
    }

    pub fn pick_and_open_book(&mut self, cx: &mut Context<Self>) {
        self.open_menu = None;
        cx.notify();
        let comics_on = self.store.settings.comics;
        cx.spawn(async move |this, cx| {
            let comics = hanstat::comics::EXTENSIONS;
            let all = [&["epub", "txt"][..], &comics[..]].concat();
            let mut dialog = rfd::AsyncFileDialog::new();
            if comics_on {
                dialog = dialog
                    .add_filter("Books and comics", &all)
                    .add_filter("Comics", &comics);
            }
            let picked = dialog
                .add_filter("Books (EPUB, TXT)", &["epub", "txt"])
                .pick_files()
                .await;
            let Some(handles) = picked else {
                return;
            };
            let paths: Vec<std::path::PathBuf> = handles
                .into_iter()
                .map(|h| h.path().to_path_buf())
                .collect();
            let _ = this.update(cx, |app, cx| app.open_paths(paths, cx));
        })
        .detach();
    }

    /// Background-hydrate any lazy EPUB chapter stubs remaining after initial fast book open
    /// so full-book char counts, TOC, and Ctrl+F search become complete without stalling open.
    pub fn spawn_hydrate_unloaded_chapters(&self, cx: &mut Context<Self>) {
        let Some(open) = &self.store.open_book else {
            return;
        };
        let Some((epub, lang, targets)) = open.unloaded_chapter_targets() else {
            return;
        };
        let book_id = open.id.clone();
        cx.spawn(async move |this, cx| {
            let hydrated = cx
                .background_executor()
                .spawn(async move {
                    crate::store::hydrate_unloaded_chapters_blocking(&epub, lang, targets)
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                if let Some(ob) = &mut app.store.open_book
                    && ob.id == book_id
                {
                    ob.apply_hydrated_chapters(hydrated);
                    app.save_reading_position();
                    app.store.refresh_reading_summary();
                    if app.reader_search_open {
                        let q = app.reader_search_input.read(cx).value.clone();
                        if !q.trim().is_empty() {
                            app.schedule_reader_search(q, cx);
                        }
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Recompute paginated slices for the active chapter whenever viewport,
    /// layout, font size, line height, or chapter changes.
    pub fn ensure_reader_pages(&mut self, viewport: gpui::Size<gpui::Pixels>) {
        if let Some(open) = &mut self.store.open_book {
            let ch_idx = open
                .current_chapter
                .min(open.chapters.len().saturating_sub(1));
            if open.ensure_chapter_loaded(ch_idx) {
                self.reader_pages_cache_key = None;
                self.vn_slides_cache_key = None;
            }
        }
        let Some(open) = &self.store.open_book else {
            if !self.reader_pages_cache.is_empty() {
                self.reader_pages_cache = Arc::new(Vec::new());
            }
            self.reader_pages_cache_key = None;
            return;
        };
        let ch_idx = open
            .current_chapter
            .min(open.chapters.len().saturating_sub(1));
        let vw = f32::from(viewport.width).max(760.0);
        let vh = f32::from(viewport.height).max(520.0);
        // Available interior height of the tall paper sheet (top bar 44 + footer 34 + stage pad 16 + sheet pad 48)
        let content_h = (vh - 142.0).max(260.0);
        let mscale = self.reader_prefs.margins.clamp(0.5, 1.8);
        let pad_single = (48.0 * mscale).round();
        let pad_spread = (38.0 * mscale).round();
        let custom_w = self
            .reader_prefs
            .page_width
            .unwrap_or(780.0)
            .clamp(480.0, 1120.0);
        let content_w = match self.reader_layout {
            ReaderLayoutMode::SinglePage | ReaderLayoutMode::ContinuousScroll => {
                ((vw - 140.0).min(custom_w) - pad_single * 2.0).max(260.0)
            }
            ReaderLayoutMode::TwoPageSpread => {
                let spread_w = (vw - 128.0).min(1320.0);
                (((spread_w - 28.0) / 2.0) - pad_spread * 2.0).max(220.0)
            }
            ReaderLayoutMode::Vertical | ReaderLayoutMode::VisualNovel => 640.0,
        };
        // Bucket dimensions by 8px so slight resize jitter doesn't thrash
        let wb = (content_w / 8.0).round() as i32;
        let hb = (content_h / 8.0).round() as i32;
        let fs10 = (self.reader_font_size * 10.0).round() as u32;
        let lh100 = (self.reader_line_height * 100.0).round() as u32;
        let ms100 = (mscale * 100.0).round() as u32;
        let pg100 = self
            .reader_prefs
            .paragraph_spacing
            .map(|v| (v * 100.0).round() as i32)
            .unwrap_or(-1);
        let pw_key = (custom_w / 8.0).round() as i32;
        if let Some((ref id, c, lay, kw, kh, kfs, klh, kms, kpg, kpw)) = self.reader_pages_cache_key
            && id == &open.id
            && c == ch_idx
            && lay == self.reader_layout
            && kw == wb
            && kh == hb
            && kfs == fs10
            && klh == lh100
            && kms == ms100
            && kpg == pg100
            && kpw == pw_key
            && !self.reader_pages_cache.is_empty()
        {
            self.resolve_pending_layout_para();
            self.resolve_pending_search_jump_for_pages();
            return;
        }
        if self.reader_layout == ReaderLayoutMode::ContinuousScroll {
            return;
        }
        let chapter = &open.chapters[ch_idx];
        self.reader_pages_cache = Arc::new(paginate_chapter_with_ko_indent(
            chapter,
            open.lang,
            content_w,
            content_h,
            self.reader_font_size,
            self.reader_line_height,
            self.reader_prefs.paragraph_spacing,
            self.reader_prefs.ko_indent,
        ));
        self.reader_pages_cache_key = Some((
            open.id.clone(),
            ch_idx,
            self.reader_layout,
            wb,
            hb,
            fs10,
            lh100,
            ms100,
            pg100,
            pw_key,
        ));

        // Resolve saved character offset (`LeftAt.offset`) into the exact page index
        // for paginated layouts (works across font-size changes & pre-GPUI/Android places).
        if matches!(
            self.reader_layout,
            ReaderLayoutMode::SinglePage | ReaderLayoutMode::TwoPageSpread
        ) && let Some(open) = &mut self.store.open_book
            && let Some(char_off) = open.pending_restore_offset.take()
        {
            let target = self
                .reader_pages_cache
                .iter()
                .rposition(|p| p.chars_before <= char_off as u64)
                .unwrap_or(0);
            open.current_page = if self.reader_layout == ReaderLayoutMode::TwoPageSpread {
                target - (target % 2)
            } else {
                target
            };
        }
        self.resolve_pending_layout_para();
        self.resolve_pending_search_jump_for_pages();
    }

    /// Turn to the page the voice of Read Aloud is on, within a sentence
    /// too. `para_idx` is the paragraph read. `true` if the page turned.
    fn follow_spoken_page(&mut self, para_idx: usize) -> bool {
        use crate::reader_state::{SpokenPage, page_of_spoken_byte};
        let Some(open) = &mut self.store.open_book else {
            return false;
        };
        let chapter = open.current_chapter;
        // Narration without timings has no sentence: its paragraph's start.
        let (sentence, byte) = self
            .tts
            .voice_at()
            .filter(|(p, ..)| *p == para_idx)
            .and_then(|(_, r, fraction)| {
                let text = open.chapters.get(chapter)?.paragraphs.get(para_idx)?;
                let text = text.get(r.clone())?;
                let read = hanstat_reading_core::audio::spoken_byte(text, fraction);
                Some((r.start, r.start + read))
            })
            .unwrap_or((0, 0));
        let spread = self.reader_layout == ReaderLayoutMode::TwoPageSpread;
        // Pages of another chapter are still there until the next frame.
        let (page, pages) = if self.reader_layout == ReaderLayoutMode::Vertical {
            if !matches!(&self.last_vertical_key, Some((id, c)) if *id == open.id && *c == chapter)
            {
                return false;
            }
            let page = self
                .last_vertical_para_byte_pages
                .iter()
                .rfind(|(p, r, _)| *p == para_idx && r.start <= byte)
                .map(|(_, _, page)| *page)
                .or_else(|| {
                    self.last_vertical_para_pages
                        .iter()
                        .find(|(p, _)| *p == para_idx)
                        .map(|(_, page)| *page)
                });
            (page, self.last_vertical_total_pages)
        } else {
            if !self
                .reader_pages_cache_key
                .as_ref()
                .is_some_and(|k| k.0 == open.id && k.1 == chapter && k.2 == self.reader_layout)
            {
                return false;
            }
            let page = page_of_spoken_byte(&self.reader_pages_cache, para_idx, byte);
            (page, self.reader_pages_cache.len())
        };
        let Some(page) = page else {
            return false;
        };
        let left = |page: usize| if spread { page - page % 2 } else { page };
        let now = SpokenPage {
            chapter,
            para_idx,
            sentence,
            pages,
            page: left(page),
        };
        let turn = now.turn_from(self.last_spoken_page, left(open.current_page));
        self.last_spoken_page = Some(now);
        if let Some(page) = turn {
            open.current_page = page;
        }
        turn.is_some()
    }

    fn resolve_pending_layout_para(&mut self) {
        let Some(para) = self.pending_layout_para.take() else {
            return;
        };
        if matches!(
            self.reader_layout,
            ReaderLayoutMode::SinglePage | ReaderLayoutMode::TwoPageSpread
        ) && !self.reader_pages_cache.is_empty()
        {
            let target = self
                .reader_pages_cache
                .iter()
                .position(|p| {
                    p.items.iter().any(|it| {
                        matches!(
                            it,
                            crate::reader_state::PageItem::Paragraph { para_idx, .. }
                            if *para_idx >= para
                        )
                    })
                })
                .unwrap_or(0);
            if let Some(b) = &mut self.store.open_book {
                b.current_page = if self.reader_layout == ReaderLayoutMode::TwoPageSpread {
                    target - (target % 2)
                } else {
                    target
                };
            }
        }
    }

    fn resolve_pending_search_jump_for_pages(&mut self) {
        if !matches!(
            self.reader_layout,
            ReaderLayoutMode::SinglePage | ReaderLayoutMode::TwoPageSpread
        ) {
            return;
        }
        let Some(open) = &mut self.store.open_book else {
            return;
        };
        if let Some(jump) = self.reader_pending_search_jump
            && jump.chapter == open.current_chapter
        {
            self.reader_pending_search_jump = None;
            let target = crate::reader_state::find_page_for_para_byte(
                &self.reader_pages_cache,
                jump.para_idx,
                jump.byte_offset,
            )
            .unwrap_or(0);
            let next_page = if self.reader_layout == ReaderLayoutMode::TwoPageSpread {
                target - (target % 2)
            } else {
                target
            };
            if next_page != open.current_page {
                open.current_page = next_page;
            }
        }
    }

    /// Ensure cached VN slides match the active book, chapter, and VN slicing options.
    pub fn ensure_vn_slides(&mut self) {
        let Some(open) = &self.store.open_book else {
            if !self.vn_slides_cache.is_empty() {
                self.vn_slides_cache = Arc::new(Vec::new());
            }
            self.vn_slides_cache_key = None;
            return;
        };
        if open.chapters.is_empty() {
            return;
        }
        let ch_idx = open.current_chapter.min(open.chapters.len() - 1);
        let vn = &self.reader_prefs.vn;
        let hit = matches!(
            &self.vn_slides_cache_key,
            Some((id, c, grp, kd))
                if id == &open.id
                    && *c == ch_idx
                    && *grp == vn.grouping
                    && *kd == vn.keep_dialogue
        );
        if !hit || self.vn_slides_cache.is_empty() {
            self.vn_slides_cache = Arc::new(crate::vn::build_vn_slides(
                &open.chapters[ch_idx],
                open.lang,
                vn,
            ));
            self.vn_slides_cache_key =
                Some((open.id.clone(), ch_idx, vn.grouping, vn.keep_dialogue));
        }
        if let Some(open) = &mut self.store.open_book
            && let Some(char_off) = open.pending_restore_offset.take()
        {
            let target = self
                .vn_slides_cache
                .iter()
                .rposition(|s| s.chars_before <= char_off as u64)
                .unwrap_or(0);
            open.current_page = target;
        }
        if self.reader_layout == ReaderLayoutMode::VisualNovel
            && let Some(open) = &mut self.store.open_book
            && let Some(jump) = self.reader_pending_search_jump
            && jump.chapter == open.current_chapter
        {
            self.reader_pending_search_jump = None;
            let target = self
                .vn_slides_cache
                .iter()
                .position(|slide| {
                    slide.fragments().iter().any(|f| {
                        f.para == jump.para_idx
                            && (f.source_start..f.source_start + f.display.len())
                                .contains(&jump.byte_offset)
                    })
                })
                .unwrap_or_else(|| crate::vn::slide_for_para(&self.vn_slides_cache, jump.para_idx));
            if target != open.current_page {
                open.current_page = target;
            }
            self.vn_reveal_start = None;
            self.vn_card_hidden = false;
        }
    }

    /// Number of characters currently visible on the active VN slide (or `None` when fully revealed).
    pub fn vn_visible_chars(&self) -> Option<usize> {
        if !self.reader_prefs.vn.typewriter {
            return None;
        }
        let started = self.vn_reveal_start?;
        let slide_idx = self
            .store
            .open_book
            .as_ref()
            .map(|b| b.current_page)
            .unwrap_or(0);
        let text = self.vn_slides_cache.get(slide_idx).and_then(|s| s.text())?;
        let total = text.chars().count();
        if total == 0 {
            return None;
        }
        let cps = self.reader_prefs.vn.reveal_cps.clamp(15.0, 120.0);
        let shown = ((started.elapsed().as_secs_f32() * cps).floor() as usize).max(1);
        if shown >= total { None } else { Some(shown) }
    }

    pub fn vn_is_revealing(&self) -> bool {
        self.vn_visible_chars().is_some()
    }

    /// Spawn a lightweight ~30 FPS refresh loop while VN typewriter reveal is active.
    pub fn start_vn_typewriter(&mut self, cx: &mut Context<Self>) {
        if !self.reader_prefs.vn.typewriter {
            self.vn_reveal_start = None;
            return;
        }
        let started = Instant::now();
        self.vn_reveal_start = Some(started);
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(33))
                    .await;
                let cont = this
                    .update(cx, |app, cx| {
                        if app.vn_reveal_start != Some(started)
                            || app.route != Route::Reader
                            || app.reader_layout != ReaderLayoutMode::VisualNovel
                        {
                            return false;
                        }
                        if app.vn_is_revealing() {
                            cx.notify();
                            true
                        } else {
                            app.vn_reveal_start = None;
                            cx.notify();
                            false
                        }
                    })
                    .unwrap_or(false);
                if !cont {
                    break;
                }
            }
        })
        .detach();
    }

    /// 2-stage VN advance: restore hidden card -> finish typewriter reveal -> next slide.
    pub fn vn_advance(&mut self, cx: &mut Context<Self>) {
        if self.vn_card_hidden {
            self.vn_card_hidden = false;
            cx.notify();
            return;
        }
        if self.vn_is_revealing() {
            self.vn_reveal_start = None;
            cx.notify();
            return;
        }
        self.step_reader_page(1, cx);
        if self.reader_layout == ReaderLayoutMode::VisualNovel {
            self.start_vn_typewriter(cx);
            if self.reader_prefs.vn.voice_on_step && !self.vn_auto.running {
                let cur = self
                    .store
                    .open_book
                    .as_ref()
                    .map(|b| b.current_page)
                    .unwrap_or(0);
                self.vn_speak_slide_idx(cur, cx);
            }
        }
    }

    /// Jump directly to a VN slide in the current chapter (e.g. from ghost context or backlog).
    pub fn vn_jump_slide(&mut self, slide_idx: usize, cx: &mut Context<Self>) {
        self.ensure_vn_slides();
        let max_idx = self.vn_slides_cache.len().saturating_sub(1);
        let target = slide_idx.min(max_idx);
        if let Some(b) = &mut self.store.open_book {
            b.current_page = target;
            b.pending_restore_offset = None;
        }
        self.save_reading_position();
        self.vn_reveal_start = None;
        self.vn_card_hidden = false;
        self.vn_backlog_open = false;
        self.close_all_popups();
        self.dismiss_reader_translation();
        cx.notify();
    }

    /// Speak a single VN slide via Read Aloud and stop at its end.
    pub fn vn_speak_slide_idx(&mut self, slide_idx: usize, cx: &mut Context<Self>) {
        self.ensure_vn_slides();
        if self
            .vn_slides_cache
            .get(slide_idx)
            .and_then(|s| s.text())
            .is_none_or(|t| t.trim().is_empty())
        {
            self.tts.stop();
            return;
        }
        let Some(open) = &self.store.open_book else {
            return;
        };
        let book_id = open.id.clone();
        let ch_idx = open
            .current_chapter
            .min(open.chapters.len().saturating_sub(1));
        let ch = &open.chapters[ch_idx];
        let native = crate::tts_engine::NativeAudioCtx {
            book_path: open.path.clone(),
            epub: open.epub.clone(),
            spine_idx: ch.spine_idx,
            spine_href: ch.spine_href.clone(),
        };
        let open_lang = open.lang;
        let traditional = open.script_lang() == hanstat_reading_core::typeset::ScriptLang::ZhHant;
        self.tts.config.pause_for_popup = self.tts_pause_for_popup;
        self.tts.start_chapter(
            book_id,
            ch_idx,
            self.vn_slides_cache
                .iter()
                .map(|s| s.text().unwrap_or_default().to_owned())
                .collect(),
            PlaybackScope::Only(slide_idx),
            open_lang,
            traditional,
            Some(native),
        );
        self.reader_tts_playing = self.tts.is_playing();
        cx.notify();
    }

    /// Toggle attached DuChinese spoiler on the current VN slide, or translate the current slide.
    pub fn vn_toggle_spoiler_or_translate(&mut self, cx: &mut Context<Self>) {
        self.ensure_vn_slides();
        let Some(open) = &self.store.open_book else {
            return;
        };
        let ch_idx = open.current_chapter;
        let slide_idx = open
            .current_page
            .min(self.vn_slides_cache.len().saturating_sub(1));
        let tr_lang = open.lang;
        if let Some(slide) = self.vn_slides_cache.get(slide_idx).cloned() {
            if !slide.spoilers().is_empty() {
                let any_hidden = slide
                    .spoilers()
                    .iter()
                    .any(|(pi, _)| !self.reader_revealed_spoilers.contains(&(ch_idx, *pi)));
                for (pi, _) in slide.spoilers() {
                    if any_hidden {
                        self.reader_revealed_spoilers.insert((ch_idx, *pi));
                    } else {
                        self.reader_revealed_spoilers.remove(&(ch_idx, *pi));
                    }
                }
                cx.notify();
                return;
            }
            if let Some(txt) = slide.text()
                && !txt.trim().is_empty()
            {
                self.translate_reader_sentence(txt.to_owned(), None, tr_lang, None, cx);
            }
        }
    }

    fn open_book_is_ja(&self) -> bool {
        self.store
            .open_book
            .as_ref()
            .is_some_and(|b| b.lang.is_ja())
    }

    /// Japanese books keep a layout of their own (vertical by default);
    /// Chinese and Korean books share the one they always had.
    pub fn apply_layout_for_open_book(&mut self) {
        let want = if self.open_book_is_ja() {
            self.reader_layout_ja
        } else {
            self.reader_layout_main
        };
        if self.reader_layout != want {
            self.reader_layout = want;
            self.reader_pages_cache_key = None;
            self.vn_reveal_start = None;
            self.vn_card_hidden = false;
            self.vn_backlog_open = false;
        }
    }

    /// Switch reader layout while preserving approximate paragraph position across modes.
    pub fn set_reader_layout(&mut self, next: ReaderLayoutMode, cx: &mut Context<Self>) {
        if self.reader_layout == next {
            return;
        }
        if self.vn_auto.running {
            self.stop_vn_auto();
        }
        // Determine current paragraph before switching.
        let cur_para: Option<usize> =
            self.store
                .open_book
                .as_ref()
                .and_then(|open| match self.reader_layout {
                    ReaderLayoutMode::VisualNovel => self
                        .vn_slides_cache
                        .get(open.current_page)
                        .and_then(|s| s.para_idx()),
                    ReaderLayoutMode::SinglePage | ReaderLayoutMode::TwoPageSpread => self
                        .reader_pages_cache
                        .get(open.current_page)
                        .and_then(|p| {
                            p.items.iter().find_map(|it| match it {
                                crate::reader_state::PageItem::Paragraph { para_idx, .. } => {
                                    Some(*para_idx)
                                }
                                _ => None,
                            })
                        }),
                    ReaderLayoutMode::ContinuousScroll => {
                        self.reader_scroll_list.as_ref().and_then(|(_, ls)| {
                            let ch = open.chapters.get(open.current_chapter)?;
                            let top_ix = ls.logical_scroll_top().item_ix.saturating_sub(1);
                            ch.blocks.iter().skip(top_ix).find_map(|b| match b {
                                crate::store::ChapterBlock::Paragraph { para_idx, .. } => {
                                    Some(*para_idx)
                                }
                                _ => None,
                            })
                        })
                    }
                    ReaderLayoutMode::Vertical => self
                        .last_vertical_para_pages
                        .iter()
                        .find(|(_, pg)| *pg == open.current_page)
                        .map(|(p, _)| *p),
                });

        self.reader_layout = next;
        if self.open_book_is_ja() {
            self.reader_layout_ja = next;
        } else {
            self.reader_layout_main = next;
        }
        self.reader_pages_cache_key = None;
        self.vn_reveal_start = None;
        self.vn_card_hidden = false;
        self.vn_backlog_open = false;
        self.pending_layout_para = None;

        if let Some(para) = cur_para {
            if next == ReaderLayoutMode::VisualNovel {
                self.ensure_vn_slides();
                let target = crate::vn::slide_for_para(&self.vn_slides_cache, para);
                if let Some(b) = &mut self.store.open_book {
                    b.current_page = target;
                }
            } else if matches!(
                next,
                ReaderLayoutMode::SinglePage | ReaderLayoutMode::TwoPageSpread
            ) {
                self.pending_layout_para = Some(para);
            } else if next == ReaderLayoutMode::ContinuousScroll
                && let Some(open) = &self.store.open_book
                && let Some(ch) = open.chapters.get(open.current_chapter)
                && let Some(bi) = ch.blocks.iter().position(|b| {
                    matches!(
                        b,
                        crate::store::ChapterBlock::Paragraph { para_idx, .. } if *para_idx >= para
                    )
                })
                && let Some((_, ls)) = &self.reader_scroll_list
            {
                ls.scroll_to_reveal_item(bi + 1);
            }
        }

        self.save_reader_prefs();
        self.save_reading_position();
        self.close_all_popups();
        cx.notify();
    }

    /// Re-slice VN chapter after grouping/keep_dialogue changes while keeping current paragraph.
    pub fn update_vn_slicing(&mut self, cx: &mut Context<Self>) {
        let current = self.store.open_book.as_ref().map_or(0, |b| b.current_page);
        let old = &self.vn_slides_cache;
        let anchor = old
            .get(current)
            .and_then(|s| s.fragments().first())
            .cloned();
        let special = old
            .iter()
            .take(current)
            .filter(|s| s.fragments().is_empty())
            .count();
        self.stop_vn_auto();
        self.vn_slides_cache_key = None;
        self.ensure_vn_slides();
        let target = if let Some(anchor) = anchor {
            self.vn_slides_cache.iter().position(|s| {
                s.fragments().iter().any(|f| {
                    f.para == anchor.para
                        && (f.source_start..f.source_start + f.display.len())
                            .contains(&anchor.source_start)
                })
            })
        } else {
            self.vn_slides_cache
                .iter()
                .enumerate()
                .filter(|(_, s)| s.fragments().is_empty())
                .nth(special)
                .map(|(i, _)| i)
        }
        .unwrap_or(0);
        if let Some(b) = &mut self.store.open_book {
            b.current_page = target;
        }
        self.vn_reveal_start = None;
        self.save_reader_prefs();
        self.save_reading_position();
        cx.notify();
    }

    /// Turn pages cleanly inside the current chapter, seamlessly crossing chapter
    /// boundaries and recording read characters for live reading speed.
    pub fn step_reader_page(&mut self, dir: isize, cx: &mut Context<Self>) {
        if self.reader_layout == ReaderLayoutMode::VisualNovel {
            self.ensure_vn_slides();
        }
        let Some(open) = &self.store.open_book else {
            return;
        };
        let total_chapters = open.chapters.len();
        if total_chapters == 0 {
            return;
        }
        let ch_idx = open.current_chapter.min(total_chapters - 1);
        let total_pages = match self.reader_layout {
            ReaderLayoutMode::VisualNovel => self.vn_slides_cache.len().max(1),
            ReaderLayoutMode::Vertical => {
                if self
                    .last_vertical_key
                    .as_ref()
                    .is_some_and(|(id, c)| id == &open.id && *c == ch_idx)
                {
                    self.last_vertical_total_pages.max(1)
                } else {
                    let col_chars = 24usize;
                    let cols: usize = open.chapters[ch_idx]
                        .paragraphs
                        .iter()
                        .map(|p| (p.chars().count() + 2).div_ceil(col_chars).max(1))
                        .sum();
                    cols.div_ceil(18).max(1)
                }
            }
            ReaderLayoutMode::SinglePage | ReaderLayoutMode::TwoPageSpread => {
                self.reader_pages_cache.len().max(1)
            }
            ReaderLayoutMode::ContinuousScroll => 1,
        };
        let step: isize = if self.reader_layout == ReaderLayoutMode::TwoPageSpread {
            dir * 2
        } else {
            dir
        };
        let cur_page = open.current_page.min(total_pages - 1);
        let target = cur_page as isize + step;
        let can_count = self.reader_timer.can_count_chars(self.reader_tts_playing)
            && self.reader_peek_return.is_none();
        let tts_playing = self.reader_tts_playing;
        let chapter_lang = open.lang;

        // Precompute page/block char counts before mutating `open_book` or un-idling.
        let page_chars_at = |idx: usize| -> u64 {
            match self.reader_layout {
                ReaderLayoutMode::SinglePage | ReaderLayoutMode::TwoPageSpread => self
                    .reader_pages_cache
                    .get(idx)
                    .map(|p| p.chars_on_page)
                    .unwrap_or(0),
                ReaderLayoutMode::VisualNovel => self
                    .vn_slides_cache
                    .get(idx)
                    .map(|s| s.chars_on_slide)
                    .unwrap_or(0),
                ReaderLayoutMode::Vertical => {
                    (open.chapters[ch_idx].char_count as u64) / (total_pages as u64).max(1)
                }
                ReaderLayoutMode::ContinuousScroll => 0,
            }
        };
        let remaining_scroll_chars = if self.reader_layout == ReaderLayoutMode::ContinuousScroll {
            let chapter = &open.chapters[ch_idx];
            let hw = *self
                .reader_timer
                .scroll_high_water
                .get(&ch_idx)
                .unwrap_or(&0);
            let mut rem = 0u64;
            for blk in chapter.blocks.get(hw..).unwrap_or(&[]) {
                match blk {
                    crate::store::ChapterBlock::Heading {
                        text, uncounted, ..
                    } if !*uncounted => {
                        rem += crate::reader_state::count_counted_chars(text, chapter_lang);
                    }
                    crate::store::ChapterBlock::Paragraph {
                        para_idx,
                        uncounted,
                        ..
                    } if !*uncounted => {
                        if let Some(p) = chapter.paragraphs.get(*para_idx) {
                            rem += crate::reader_state::count_counted_chars(p, chapter_lang);
                        }
                    }
                    _ => {}
                }
            }
            (rem, chapter.blocks.len())
        } else {
            (0, 0)
        };

        // Always mark activity so an idle timer resumes on the next page, but only
        // credit/uncredit characters if the timer was actively running before this turn.
        self.reader_timer.note_activity();
        if can_count {
            if dir > 0 {
                let will_advance = target < total_pages as isize || ch_idx + 1 < total_chapters;
                let credit_end_of_book = !will_advance && !self.reader_timer.credited_finish;
                if will_advance || credit_end_of_book {
                    let vertical = if self
                        .last_vertical_key
                        .as_ref()
                        .is_some_and(|(book, ch)| book == &open.id && *ch == ch_idx)
                    {
                        self.last_vertical_para_byte_pages.as_slice()
                    } else {
                        &[]
                    };
                    let pages = if self.reader_layout == ReaderLayoutMode::TwoPageSpread {
                        2
                    } else {
                        1
                    };
                    crate::reader_history::Capture {
                        timer: &self.reader_timer,
                        foreground: self.history_foreground == Some(true),
                        peek: self.reader_peek_return.is_some(),
                        book: &open.id,
                        lang: open.lang,
                        index: ch_idx,
                    }
                    .forward(
                        crate::reader_history::Pages {
                            layout: self.reader_layout,
                            chapter: &open.chapters[ch_idx],
                            pages: &self.reader_pages_cache,
                            slides: &self.vn_slides_cache,
                            vertical,
                        },
                        cur_page..(cur_page + pages).min(total_pages),
                    );
                    if credit_end_of_book {
                        self.reader_timer.credited_finish = true;
                    }
                    match self.reader_layout {
                        ReaderLayoutMode::TwoPageSpread => {
                            let c0 = page_chars_at(cur_page);
                            self.reader_timer
                                .credit_page_once(ch_idx, cur_page, c0, tts_playing);
                            if cur_page + 1 < total_pages {
                                let c1 = page_chars_at(cur_page + 1);
                                self.reader_timer.credit_page_once(
                                    ch_idx,
                                    cur_page + 1,
                                    c1,
                                    tts_playing,
                                );
                            }
                        }
                        ReaderLayoutMode::ContinuousScroll => {
                            let (rem, total_blocks) = remaining_scroll_chars;
                            self.reader_timer.add_chars(rem);
                            self.reader_timer
                                .scroll_high_water
                                .insert(ch_idx, total_blocks);
                        }
                        _ => {
                            let c = page_chars_at(cur_page);
                            self.reader_timer
                                .credit_page_once(ch_idx, cur_page, c, tts_playing);
                        }
                    }
                }
            } else if dir < 0 && target >= 0 {
                let prev_page = target as usize;
                match self.reader_layout {
                    ReaderLayoutMode::TwoPageSpread => {
                        let c0 = page_chars_at(prev_page);
                        self.reader_timer
                            .uncredit_page(ch_idx, prev_page, c0, tts_playing);
                        if prev_page + 1 < total_pages {
                            let c1 = page_chars_at(prev_page + 1);
                            self.reader_timer
                                .uncredit_page(ch_idx, prev_page + 1, c1, tts_playing);
                        }
                    }
                    ReaderLayoutMode::ContinuousScroll => {}
                    _ => {
                        let c = page_chars_at(prev_page);
                        self.reader_timer
                            .uncredit_page(ch_idx, prev_page, c, tts_playing);
                    }
                }
            }
        } else if dir > 0 && self.reader_layout == ReaderLayoutMode::ContinuousScroll {
            // Advance high-water mark while paused/TTS so resuming doesn't retroactively count skipped text.
            self.reader_timer
                .scroll_high_water
                .insert(ch_idx, remaining_scroll_chars.1);
        }

        if target >= 0 && (target as usize) < total_pages {
            if let Some(b) = &mut self.store.open_book {
                b.current_page = target as usize;
                b.pending_restore_offset = None;
            }
            self.save_reading_position();
            self.vn_reveal_start = None;
            self.close_all_popups();
            self.dismiss_reader_translation();
            cx.notify();
        } else if target >= total_pages as isize {
            // Advance to next chapter, page 0
            if ch_idx + 1 < total_chapters {
                if let Some(b) = &mut self.store.open_book {
                    b.current_chapter = ch_idx + 1;
                    b.current_page = 0;
                    b.pending_restore_offset = None;
                }
                self.ensure_chapter_images_async(ch_idx + 1, cx);
                self.reader_pages_cache_key = None;
                self.vn_slides_cache_key = None;
                self.reader_scroll_list = None;
                self.save_reading_position();
                self.vn_reveal_start = None;
                self.close_all_popups();
                self.dismiss_reader_translation();
                cx.notify();
            }
        } else if ch_idx > 0 {
            // Go back to previous chapter's last page (usize::MAX clamps cleanly on next render)
            if let Some(b) = &mut self.store.open_book {
                b.current_chapter = ch_idx - 1;
                b.current_page = usize::MAX;
                b.pending_restore_offset = None;
            }
            self.ensure_chapter_images_async(ch_idx - 1, cx);
            self.reader_pages_cache_key = None;
            self.vn_slides_cache_key = None;
            self.reader_scroll_list = None;
            self.save_reading_position();
            self.vn_reveal_start = None;
            self.close_all_popups();
            self.dismiss_reader_translation();
            cx.notify();
        }
    }

    #[allow(dead_code)]
    pub fn step_reader_chapter(&mut self, delta: isize, cx: &mut Context<Self>) {
        let mut need_imgs: Option<usize> = None;
        if let Some(b) = &mut self.store.open_book {
            let max = b.chapters.len().saturating_sub(1);
            let cur_ch = b.current_chapter;
            let next = (cur_ch as isize + delta).clamp(0, max as isize) as usize;
            if next != cur_ch {
                let can_count = self.reader_timer.can_count_chars(self.reader_tts_playing)
                    && self.reader_peek_return.is_none();
                self.reader_timer.note_activity();
                if delta > 0
                    && can_count
                    && self.reader_layout == ReaderLayoutMode::ContinuousScroll
                    && let Some(ch) = b.chapters.get(cur_ch)
                {
                    let hw = *self
                        .reader_timer
                        .scroll_high_water
                        .get(&cur_ch)
                        .unwrap_or(&0);
                    crate::reader_history::Capture {
                        timer: &self.reader_timer,
                        foreground: self.history_foreground == Some(true),
                        peek: self.reader_peek_return.is_some(),
                        book: &b.id,
                        lang: b.lang,
                        index: cur_ch,
                    }
                    .scroll(ch, ch.blocks.len());
                    let mut rem = 0u64;
                    for blk in ch.blocks.get(hw..).unwrap_or(&[]) {
                        match blk {
                            crate::store::ChapterBlock::Heading {
                                text, uncounted, ..
                            } if !*uncounted => {
                                rem += crate::reader_state::count_counted_chars(text, b.lang);
                            }
                            crate::store::ChapterBlock::Paragraph {
                                para_idx,
                                uncounted,
                                ..
                            } if !*uncounted => {
                                if let Some(p) = ch.paragraphs.get(*para_idx) {
                                    rem += crate::reader_state::count_counted_chars(p, b.lang);
                                }
                            }
                            _ => {}
                        }
                    }
                    self.reader_timer.add_chars(rem);
                    self.reader_timer
                        .scroll_high_water
                        .insert(cur_ch, ch.blocks.len());
                }
                b.current_chapter = next;
                b.current_page = 0;
                b.pending_restore_offset = None;
                need_imgs = Some(next);
                self.active_lookup = None;
                self.popup_children.clear();
                if let Some(tr) = self.reader_translation.take() {
                    tr.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                }
                cx.notify();
            }
        }
        if let Some(ch) = need_imgs {
            self.finish_history_lookup();
            if self.reader_peek_return.is_none() {
                self.save_reading_position();
            }
            self.ensure_chapter_images_async(ch, cx);
        }
    }

    pub fn nested_list_scroll(&self, id: &'static str) -> gpui::UniformListScrollHandle {
        self.nested_list_scrolls
            .borrow_mut()
            .entry(id)
            .or_default()
            .clone()
    }

    pub fn select_settings_page(&mut self, page: SettingsPage, cx: &mut Context<Self>) {
        self.settings_page = page;
        if page == SettingsPage::Storage {
            self.measure_storage(false, cx);
        } else if page == SettingsPage::System {
            self.show_crash = false;
            self.crash_report = crate::diagnostics::last_crash();
        }
    }

    pub fn measure_storage(&mut self, clear: bool, cx: &mut Context<Self>) {
        if self.storage_busy {
            return;
        }
        self.storage_busy = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let (usage, result) = cx
                .background_executor()
                .spawn(async move {
                    let result = clear.then(|| {
                        hanstat::cache::Cache::at(hanstat::cache::Cache::default_dir()).clear()
                    });
                    (crate::diagnostics::Usage::scan(), result)
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.storage_busy = false;
                app.storage_usage = Some(usage);
                if let Some(result) = result {
                    app.push_toast(
                        result
                            .err()
                            .unwrap_or_else(|| "Analysis cache cleared".into()),
                        cx,
                    );
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn open_settings(&mut self, page: SettingsPage, cx: &mut Context<Self>) {
        self.anki_picker = None;
        self.mascot_picker_lang = None;
        self.select_settings_page(page, cx);
        self.settings_scroll
            .set_offset(gpui::point(gpui::px(0.0), gpui::px(0.0)));
        if page == SettingsPage::Audio {
            self.load_system_voices_async(cx);
            self.reload_cached_azure_voices_for_active_slot();
            let reg = self.tts.config.region.clone();
            self.azure_region_input.update(cx, |inp, cx| {
                inp.set_value(reg);
                cx.notify();
            });
        }
        self.sync_anki_card_inputs(cx);
        self.sync_numeric_inputs(cx);
        self.push_modal(ActiveModal::Settings);
        cx.notify();
    }

    pub fn open_vocab(&mut self, page: VocabPage, cx: &mut Context<Self>) {
        self.vocab_page = page;
        if page == VocabPage::Saved {
            self.reload_saved_manager(cx);
        }
        self.vocab_clear_armed = false;
        self.names_clear_armed = false;
        self.vocab_lang_menu_open = false;
        self.push_modal(ActiveModal::Vocabulary);
        cx.notify();
    }

    pub fn open_goal_modal(&mut self, cx: &mut Context<Self>) {
        self.goal_draft_mins = self.store.summary.goal.map(|g| g.minutes).unwrap_or(30);
        self.goal_draft_chars = self.store.summary.goal.map(|g| g.chars).unwrap_or(0);
        self.push_modal(ActiveModal::GoalEditor);
        cx.notify();
    }

    fn handle_key_down(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = ev.keystroke.key.as_str();
        if !matches!(
            key,
            "shift" | "control" | "alt" | "platform" | "super" | "meta"
        ) {
            self.lookup_key_close.on_other_input();
        }
        let mods = &ev.keystroke.modifiers;
        let cmd = mods.control || mods.platform;

        if let Some(action_id) = self.capturing_shortcut.clone() {
            if key == "escape" {
                self.capturing_shortcut = None;
                cx.notify();
                return;
            }
            if let Some(combo) = format_keystroke(ev) {
                let default = SHORTCUT_SPECS
                    .iter()
                    .find(|s| s.id == action_id)
                    .map(|s| s.default_combo)
                    .unwrap_or("");
                if combo.eq_ignore_ascii_case(default) {
                    self.store.settings.shortcuts.remove(&action_id);
                } else {
                    self.store
                        .settings
                        .shortcuts
                        .insert(action_id.clone(), combo.clone());
                }
                let _ = self.store.settings.save();
                touch_sync_settings(&["shortcuts"]);
                self.capturing_shortcut = None;
                self.push_toast(format!("Shortcut updated to {combo}"), cx);
            }
            return;
        }

        // When a child `TextInput` has focus, let non-command keystrokes (other than Escape,
        // and Enter inside Reader Ctrl+F search) propagate untouched so OS IMEs (Pinyin, Hangul,
        // Kana) and `EntityInputHandler` receive them without triggering single-letter shortcuts.
        let allow_search_enter = key == "enter"
            && self.route == Route::Reader
            && self.active_modal.is_none()
            && self.reader_search_open;
        if !self.focus_handle.is_focused(window) && !cmd && key != "escape" && !allow_search_enter {
            return;
        }

        let pressed_combo = format_keystroke(ev).unwrap_or_default();
        let matches_action = |this: &Self, id: &str| -> bool {
            let c = this.shortcut_combo(id);
            !c.is_empty() && c.eq_ignore_ascii_case(&pressed_combo)
        };

        if matches_action(self, "close-window") || key == "escape" {
            if self.active_modal == Some(ActiveModal::SetupWizard) {
                if !self.wizard.downloads_started
                    && !matches!(self.wizard.mode, crate::views::wizard::WizardMode::FirstRun)
                {
                    self.dismiss_setup_wizard(false, Some(window), cx);
                }
                return;
            }
            if self.active_modal.is_some() {
                self.close_active_modal(Some(window), cx);
            } else if self.home_cover_menu.is_some() {
                self.home_cover_menu = None;
                cx.notify();
            } else if self.stats_book_menu.is_some() {
                self.stats_book_menu = None;
                cx.notify();
            } else if self.open_menu.is_some() {
                self.open_menu = None;
                cx.notify();
            } else if self.lib_diff_menu_open || self.book_export_open || self.book_more_open {
                self.lib_diff_menu_open = false;
                self.book_export_open = false;
                self.book_more_open = false;
                cx.notify();
            } else if self.reader_context_menu.is_some() {
                self.reader_context_menu = None;
                cx.notify();
            } else if self.reader_translation.is_some() {
                self.dismiss_reader_translation();
                cx.notify();
            } else if self.clear_popup_selection(cx) {
                cx.notify();
            } else if self.reader_selection.is_some() {
                self.reader_selection = None;
                cx.notify();
            } else if !self.popup_children.is_empty() {
                self.popup_children.pop();
                self.sync_unlisted_inputs(cx);
                self.notify_dict_popup(cx);
                self.focus_handle.focus(window);
                cx.notify();
            } else if self.active_lookup.is_some() {
                self.close_all_popups();
                self.focus_handle.focus(window);
                cx.notify();
            } else if self.vn_backlog_open {
                self.vn_backlog_open = false;
                cx.notify();
            } else if self.vn_card_hidden {
                self.vn_card_hidden = false;
                cx.notify();
            } else if self.reader_aa_open
                || self.reader_more_open
                || self.reader_contents_open
                || self.reader_search_open
                || self.reader_stats_open
                || self.reader_tts_open
            {
                self.close_reader_overlays();
                self.focus_handle.focus(window);
                cx.notify();
            } else if self.route == Route::Reader {
                self.exit_reader(cx);
            } else if self.route == Route::Comics && self.comic.is_some() {
                self.comic_escape(window, cx);
            } else if self.route == Route::Comics {
                self.comics_escape(window, cx);
            } else if self.route == Route::Progress {
                // Leaves a field first, then closes what is open.
                if !self.focus_handle.is_focused(window) {
                    self.focus_handle.focus(window);
                    cx.notify();
                } else {
                    crate::views::progress::key(self, key, window, cx);
                }
            }
            return;
        }

        if cmd && self.active_modal.is_none() && self.is_reading() {
            if key == "c" && self.copy_popup_selection(cx) {
                return;
            }
            if key == "a"
                && self.focus_handle.is_focused(window)
                && self.select_all_popup_text(None, cx)
            {
                return;
            }
        }

        if cmd && key == "c" && self.route == Route::Reader && self.active_modal.is_none() {
            if let Some(sel) = &self.reader_selection
                && !sel.text.is_empty()
            {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(sel.text.clone()));
                self.push_toast("Copied selection to clipboard", cx);
            }
            return;
        }

        if key == "enter" && !cmd && self.active_modal == Some(ActiveModal::SetupWizard) {
            use crate::views::wizard::WizardStep;
            match self.wizard.step {
                WizardStep::Languages => {
                    if !self.wizard.selected_langs.is_empty() {
                        self.wizard.go_next();
                        cx.notify();
                    }
                }
                WizardStep::Finish => {
                    let installed_titles: Vec<String> = self
                        .dict_engine
                        .installed_dict_titles()
                        .into_iter()
                        .map(|t| t.to_lowercase())
                        .collect();
                    let (queued_n, _) = self.wizard.queued_summary(&installed_titles);
                    if self.wizard.downloads_finished
                        || self.wizard.downloads_started
                        || queued_n == 0
                    {
                        self.dismiss_setup_wizard(true, Some(window), cx);
                    } else {
                        self.start_wizard_downloads(cx);
                    }
                }
                _ => {
                    self.wizard.go_next();
                    cx.notify();
                }
            }
            return;
        }

        let modal_open = self.active_modal.is_some();
        if !modal_open && cmd && mods.shift && key == "p" {
            self.navigate(Route::Progress, cx);
            return;
        }
        if !modal_open
            && self.route == Route::Progress
            && !cmd
            && crate::views::progress::key(self, key, window, cx)
        {
            return;
        }
        if !modal_open && matches_action(self, "open") {
            self.pick_and_open_book(cx);
            return;
        }
        if !modal_open && matches_action(self, "settings") {
            self.open_settings(self.settings_page, cx);
            return;
        }
        if !modal_open && matches_action(self, "home") {
            self.navigate(Route::Home, cx);
            return;
        }
        if !modal_open && matches_action(self, "library") {
            self.navigate(Route::Library, cx);
            return;
        }
        if !modal_open && matches_action(self, "book") && self.store.open_book.is_some() {
            self.navigate(Route::Book, cx);
            return;
        }
        if !modal_open && matches_action(self, "reader") {
            if self.store.open_book.is_some() {
                self.navigate(Route::Reader, cx);
            } else if let Some(id) = self.store.hero_book().map(|b| b.id.clone()) {
                self.open_book_in_reader(&id, cx);
            }
            return;
        }
        if !modal_open && self.store.settings.comics && matches_action(self, "comics") {
            self.navigate(Route::Comics, cx);
            return;
        }
        if !modal_open && matches_action(self, "filter") {
            match self.route {
                Route::Reader => {
                    self.toggle_reader_search(window, cx);
                    return;
                }
                Route::Library => {
                    self.library_tab = LibraryTab::Books;
                    self.lib_search.read(cx).focus(window);
                    cx.notify();
                    return;
                }
                Route::Book => {
                    match self.book_tab {
                        BookTab::Characters => self.book_char_search.read(cx).focus(window),
                        _ => {
                            self.book_tab = BookTab::Words;
                            self.book_word_search.read(cx).focus(window);
                        }
                    }
                    cx.notify();
                    return;
                }
                Route::Comics => {
                    if self.comic.is_none() && self.comics.series.is_none() {
                        self.comics.search.read(cx).focus(window);
                    }
                    return;
                }
                Route::Home | Route::Progress => {
                    self.library_tab = LibraryTab::Books;
                    self.navigate(Route::Library, cx);
                    self.lib_search.read(cx).focus(window);
                    return;
                }
            }
        }

        if key == "enter"
            && self.route == Route::Reader
            && self.active_modal.is_none()
            && self.reader_search_open
            && !self.reader_search_hits.is_empty()
            && !self.reader_search_input.read(cx).is_composing()
        {
            let delta = if ev.keystroke.modifiers.shift { -1 } else { 1 };
            self.step_reader_search_hit(delta, cx);
            return;
        }

        if self.comic_shown().is_some() && self.active_modal.is_none() {
            let action = [
                "prev-page",
                "next-page",
                "focus-mode",
                "contents",
                "mark-known",
            ]
            .into_iter()
            .find(|id| matches_action(self, id));
            self.comic_key(action, key, mods.shift, cmd, window, cx);
            return;
        }

        if self.route == Route::Reader && self.active_modal.is_none() && !self.reader_search_open {
            let vertical = self.reader_layout == ReaderLayoutMode::Vertical;
            let in_vn = self.reader_layout == ReaderLayoutMode::VisualNovel;
            // Sentence keys act only while Read aloud is running; otherwise the key falls
            // through so a rebind onto a reader key (e.g. Left) keeps its usual meaning.
            if self.tts.is_active() && matches_action(self, "tts-prev-sentence") {
                self.tts.step_sentence(-1);
            } else if self.tts.is_active() && matches_action(self, "tts-next-sentence") {
                self.tts.step_sentence(1);
            } else if matches_action(self, "prev-page") {
                if in_vn {
                    self.vn_card_hidden = false;
                    self.step_reader_page(-1, cx);
                } else {
                    self.step_reader_page(if vertical { 1 } else { -1 }, cx);
                }
            } else if matches_action(self, "next-page") {
                if in_vn {
                    self.vn_advance(cx);
                } else {
                    self.step_reader_page(if vertical { -1 } else { 1 }, cx);
                }
            } else if matches_action(self, "pause-timing") {
                self.toggle_reader_tracking(cx);
            } else if matches_action(self, "focus-mode") {
                self.reader_prefs.autohide_bar = !self.reader_prefs.autohide_bar;
                self.reader_bar_hovered = false;
                self.save_reader_prefs();
                self.push_toast(
                    if self.reader_prefs.autohide_bar {
                        "Focus mode on — move pointer to top edge to show toolbar"
                    } else {
                        "Focus mode off"
                    },
                    cx,
                );
            } else if matches_action(self, "tts") {
                self.toggle_reader_tts(cx);
            } else if matches_action(self, "contents") {
                self.toggle_reader_contents(cx);
            } else if matches_action(self, "bookmark") {
                if let Some(open) = &self.store.open_book {
                    let bid = open.id.clone();
                    let ch_idx = open.current_chapter;
                    let label = open
                        .chapters
                        .get(ch_idx)
                        .map(|c| c.label.clone())
                        .unwrap_or_else(|| format!("Chapter {}", ch_idx + 1));
                    let excerpt = open
                        .chapters
                        .get(ch_idx)
                        .and_then(|c| c.paragraphs.first())
                        .map(|p| p.chars().take(60).collect())
                        .unwrap_or_default();
                    let offset = self.current_bookmark_offset();
                    let added = self
                        .bookmarks
                        .toggle_bookmark_at(&bid, ch_idx, offset, label, excerpt);
                    self.push_toast(
                        if added {
                            "Bookmarked chapter"
                        } else {
                            "Bookmark removed"
                        },
                        cx,
                    );
                }
            } else if matches_action(self, "translate") {
                if in_vn && self.reader_selection.is_none() {
                    self.vn_toggle_spoiler_or_translate(cx);
                } else {
                    let tr_lang = self.store.open_book.as_ref().map_or(Lang::Zh, |o| o.lang);
                    let txt = if let Some(sel) = &self.reader_selection {
                        sel.text.clone()
                    } else {
                        self.current_visible_paragraph().unwrap_or_default()
                    };
                    if !txt.is_empty() {
                        self.translate_reader_sentence(txt, None, tr_lang, None, cx);
                    }
                }
            } else if matches_action(self, "quote") {
                if let Some(open) = &self.store.open_book {
                    let quote = self
                        .reader_selection
                        .as_ref()
                        .map(|s| s.text.clone())
                        .or_else(|| self.current_visible_paragraph())
                        .unwrap_or_default();
                    let title = open.title.clone();
                    let ch = open
                        .chapters
                        .get(open.current_chapter)
                        .map(|c| c.label.clone())
                        .unwrap_or_default();
                    if !quote.is_empty() {
                        self.open_quote_modal(quote, title, ch, cx);
                    }
                }
            } else if matches_action(self, "mark-known") {
                self.toggle_popup_word_known(cx);
            } else if !cmd {
                if in_vn {
                    match key {
                        "enter" | "down" | "pagedown" => self.vn_advance(cx),
                        "space" => {
                            if ev.keystroke.modifiers.shift {
                                self.vn_card_hidden = false;
                                self.step_reader_page(-1, cx);
                            } else {
                                self.vn_advance(cx);
                            }
                        }
                        "up" | "backspace" | "pageup" => {
                            self.vn_card_hidden = false;
                            self.step_reader_page(-1, cx);
                        }
                        "home" => self.vn_jump_slide(0, cx),
                        "end" => {
                            self.ensure_vn_slides();
                            let last = self.vn_slides_cache.len().saturating_sub(1);
                            self.vn_jump_slide(last, cx);
                        }
                        "l" => {
                            let next = !self.vn_backlog_open;
                            self.close_reader_overlays();
                            self.vn_backlog_open = next;
                            cx.notify();
                        }
                        "h" => {
                            self.vn_card_hidden = !self.vn_card_hidden;
                            cx.notify();
                        }
                        "r" => {
                            let cur = self
                                .store
                                .open_book
                                .as_ref()
                                .map(|b| b.current_page)
                                .unwrap_or(0);
                            self.vn_speak_slide_idx(cur, cx);
                        }
                        _ => {}
                    }
                } else if self.reader_layout == ReaderLayoutMode::ContinuousScroll {
                    match key {
                        "pageup" => {
                            if let Some((_, ls)) = &self.reader_scroll_list {
                                let cur = ls.logical_scroll_top().item_ix;
                                ls.scroll_to_reveal_item(cur.saturating_sub(6));
                                cx.notify();
                            }
                        }
                        "pagedown" | "space" => {
                            if let Some((_, ls)) = &self.reader_scroll_list {
                                let cur = ls.logical_scroll_top().item_ix;
                                let max_ix = ls.item_count().saturating_sub(1);
                                let step = if key == "space" && ev.keystroke.modifiers.shift {
                                    cur.saturating_sub(6)
                                } else {
                                    (cur + 6).min(max_ix)
                                };
                                ls.scroll_to_reveal_item(step);
                                cx.notify();
                            }
                        }
                        _ => {}
                    }
                } else {
                    match key {
                        "pageup" => self.step_reader_page(-1, cx),
                        "pagedown" => self.step_reader_page(1, cx),
                        "space" => {
                            let step = if ev.keystroke.modifiers.shift { -1 } else { 1 };
                            self.step_reader_page(step, cx);
                        }
                        _ => {}
                    }
                }
            }
        }
    }

    /// Marks the word of the newest popup known, or takes that back.
    pub fn toggle_popup_word_known(&mut self, cx: &mut Context<Self>) {
        if let Some(word) = self
            .popup_children
            .last()
            .or(self.active_lookup.as_ref())
            .and_then(|l| l.groups.first())
            .map(|g| self.known_word_of(g).to_owned())
        {
            let lang = self.popup_lang(Lang::Zh);
            match self.word_known_state(&word, lang) {
                WordKnownState::FromAnki(st) => {
                    self.push_toast(
                        format!("“{word}” is already known in Anki ({})", st.label()),
                        cx,
                    );
                }
                WordKnownState::RemovableKnown => {
                    self.mark_word_unknown(&word, lang, cx);
                    self.notify_dict_popup(cx);
                }
                WordKnownState::Unknown => {
                    self.mark_word_known_for(&word, lang, cx);
                    self.notify_dict_popup(cx);
                }
            }
        }
    }

    fn current_visible_paragraph(&self) -> Option<String> {
        let open = self.store.open_book.as_ref()?;
        let ch = open.chapters.get(open.current_chapter)?;
        match self.reader_layout {
            ReaderLayoutMode::VisualNovel => self
                .vn_slides_cache
                .get(open.current_page)
                .and_then(|s| s.text())
                .map(str::to_owned),
            ReaderLayoutMode::SinglePage | ReaderLayoutMode::TwoPageSpread => self
                .reader_pages_cache
                .get(open.current_page)
                .and_then(|p| {
                    p.items.iter().find_map(|it| match it {
                        crate::reader_state::PageItem::Paragraph {
                            para_idx, spoiler, ..
                        } if !*spoiler => ch.paragraphs.get(*para_idx).cloned(),
                        _ => None,
                    })
                }),
            ReaderLayoutMode::ContinuousScroll => {
                self.reader_scroll_list.as_ref().and_then(|(_, ls)| {
                    let top_ix = ls.logical_scroll_top().item_ix.saturating_sub(1);
                    ch.blocks.iter().skip(top_ix).find_map(|b| match b {
                        crate::store::ChapterBlock::Paragraph { para_idx, .. } => {
                            ch.paragraphs.get(*para_idx).cloned()
                        }
                        _ => None,
                    })
                })
            }
            ReaderLayoutMode::Vertical => self
                .last_vertical_para_pages
                .iter()
                .find(|(_, pg)| *pg == open.current_page)
                .and_then(|(p, _)| ch.paragraphs.get(*p).cloned()),
        }
        .or_else(|| ch.paragraphs.first().cloned())
    }

    pub fn open_reading_day(&mut self, day_num: i32, cx: &mut Context<Self>) {
        if self.route == Route::Home && day_num <= self.store.summary.today {
            self.progress.set_day(self.library_lang, day_num);
            self.navigate(Route::Progress, cx);
            return;
        }
        self.route = Route::Library;
        self.route_epoch += 1;
        self.library_tab = LibraryTab::Stats;
        self.library_stats_sub = LibraryStatsSub::Reading;
        self.reading_unit = ReadingUnit::Day;
        self.reading_anchor_day = Some(day_num);
        self.open_menu = None;
        self.active_modal = None;
        cx.notify();
    }

    pub fn begin_mascot_drag(&mut self, ev: &MouseDownEvent) {
        let start_pos = self.store.settings.mascot_pos.unwrap_or([1.0, 1.0]);
        self.mascot_drag = Some(MascotDragState {
            start_mouse: (ev.position.x.into(), ev.position.y.into()),
            start_pos,
            moved: false,
        });
    }

    pub fn update_mascot_drag(
        &mut self,
        ev: &MouseMoveEvent,
        win: &Window,
        cx: &mut Context<Self>,
    ) {
        if self.mascot_drag.is_some() && ev.pressed_button != Some(MouseButton::Left) {
            self.finish_mascot_drag(cx);
            return;
        }
        if let Some(drag) = &mut self.mascot_drag {
            let mx: f32 = ev.position.x.into();
            let my: f32 = ev.position.y.into();
            let dx = mx - drag.start_mouse.0;
            let dy = my - drag.start_mouse.1;
            if dx.hypot(dy) > 6.0 {
                drag.moved = true;
            }
            if drag.moved {
                let vp = win.viewport_size();
                let vp_w: f32 = vp.width.into();
                let vp_h: f32 = vp.height.into();
                let (sprite_w, sprite_h) =
                    crate::mascot::sprite_logical_size(&self.store.settings, win.scale_factor());
                let room_x = (vp_w - sprite_w - 36.0).max(1.0);
                let room_y = (vp_h - sprite_h - 88.0).max(1.0);
                let nx = (drag.start_pos[0] + dx / room_x).clamp(0.0, 1.0);
                let ny = (drag.start_pos[1] + dy / room_y).clamp(0.0, 1.0);
                self.store.settings.mascot_pos = Some([nx, ny]);
                self.mascot_view.update(cx, |mv, cx| {
                    mv.state.set_dragging(true);
                    cx.notify();
                });
            }
        }
    }

    pub fn finish_mascot_drag(&mut self, cx: &mut Context<Self>) {
        if let Some(drag) = self.mascot_drag.take() {
            if drag.moved {
                self.mascot_view.update(cx, |mv, _| {
                    mv.state.set_dragging(false);
                });
                let _ = self.store.settings.save();
                touch_sync_settings(&["mascot_sound"]);
            } else {
                let settings = self.store.settings.clone();
                let custom_lines = self.mascot_custom_lines.clone();
                self.mascot_view.update(cx, |mv, cx| {
                    mv.state.set_dragging(false);
                    mv.state.on_click_for(&settings, &custom_lines);
                    cx.notify();
                });
            }
        }
    }

    pub fn begin_lib_col_resize(&mut self, drag: LibColResizeDrag, cx: &mut Context<Self>) {
        self.lib_col_resize_drag = Some(drag);
        cx.notify();
    }

    pub fn update_lib_col_resize(&mut self, ev: &MouseMoveEvent, cx: &mut Context<Self>) {
        if self.lib_col_resize_drag.is_some() && ev.pressed_button != Some(MouseButton::Left) {
            self.finish_lib_col_resize(cx);
            return;
        }
        if let Some(drag) = &mut self.lib_col_resize_drag {
            let scale = self.store.settings.text_scale().max(0.5);
            let dx_base = (f32::from(ev.position.x) - drag.start_mouse_x) / scale;
            let next_w = (drag.start_width + dx_base)
                .clamp(drag.min_width, drag.max_width)
                .round();
            let cur_w = self.store.columns.widths.get(&drag.col).copied();
            if cur_w != Some(next_w) {
                self.store.columns.widths.insert(drag.col, next_w);
                drag.moved = true;
                cx.notify();
            }
        }
    }

    pub fn finish_lib_col_resize(&mut self, cx: &mut Context<Self>) {
        if let Some(drag) = self.lib_col_resize_drag.take() {
            if drag.moved {
                let _ = self.store.columns.save();
                touch_sync_settings(&["column_layout"]);
            }
            cx.notify();
        }
    }

    pub fn close_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        crate::store::persist_window_bounds(window);
        self.tts.stop();
        self.save_reading_position();
        if let Some(save) = self.comic_place() {
            save();
        }
        self.flush_reading_session();
        hanstat::reading_stats::flush();
        hanstat::saver::flush();
        hanstat::tts_core::local::shutdown();
        hanstat::llm::shutdown();
        hanstat::ocr::shutdown();
        window.remove_window();
        if cfg!(target_os = "linux") {
            cx.quit();
        }
    }

    pub fn push_toast(&mut self, msg: impl Into<String>, cx: &mut Context<Self>) {
        self.toast = Some((msg.into(), Instant::now() + Duration::from_secs(4)));
        cx.notify();
    }

    fn render_toolbar(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let th = self.theme();
        let has_book = self.store.open_book.is_some();
        let last_book_id = self.store.hero_book().map(|b| b.id.clone());
        let left_inset = if cfg!(target_os = "macos") && !window.is_fullscreen() {
            76.0
        } else {
            12.0
        };

        let linux_csd = cfg!(target_os = "linux")
            && matches!(window.window_decorations(), Decorations::Client { .. });

        let mut bar = div()
            .w_full()
            .h(th.sz(44.0))
            .pl(px(left_inset))
            .pr(if cfg!(windows) || linux_csd {
                px(0.0)
            } else {
                px(12.0)
            })
            .bg(th.crust)
            .border_b_1()
            .border_color(th.hairline)
            .flex()
            .items_center()
            .justify_between();

        // Keep the caption controls reachable even at the minimum window width.
        let comics = self.store.settings.comics;
        let more = if comics { 90.0 } else { 0.0 };
        let short_nav = window.viewport_size().width < th.sz(970.0 + more);
        let short_actions = window.viewport_size().width < th.sz(1120.0 + more);
        let left = div()
            .flex()
            .items_center()
            .gap(px(4.0))
            .child(
                compact_button(
                    "nav-home",
                    if short_nav { "" } else { "Home" },
                    Some(Icon::House),
                    None,
                    self.route == Route::Home,
                    false,
                    &th,
                )
                .tooltip(tip("Home dashboard — continue reading, today's goal & activity (Ctrl+1)", th.dark))
                .on_click(cx.listener(|this, _, _, cx| this.navigate(Route::Home, cx))),
            )
            .child(
                compact_button(
                    "nav-library",
                    if short_nav { "" } else { "Library" },
                    Some(Icon::Books),
                    None,
                    self.route == Route::Library,
                    false,
                    &th,
                )
                .tooltip(tip("Library — Books, Reading Path & full Statistics (Ctrl+2)", th.dark))
                .on_click(cx.listener(|this, _, _, cx| this.navigate(Route::Library, cx))),
            )
            .child(
                compact_button(
                    "nav-progress",
                    if short_nav { "" } else { "Progress" },
                    Some(Icon::Calendar),
                    None,
                    self.route == Route::Progress,
                    false,
                    &th,
                )
                .tooltip(tip("Progress · Ctrl+Shift+P · F6 for a text summary", th.dark))
                .on_click(cx.listener(|this, _, _, cx| this.navigate(Route::Progress, cx))),
            )
            .child(
                compact_button(
                    "nav-book",
                    if short_nav { "" } else { "Book" },
                    Some(Icon::BookBookmark),
                    None,
                    self.route == Route::Book,
                    !has_book,
                    &th,
                )
                .tooltip(tip(
                    if has_book {
                        "Vocabulary analysis & word list for the open book (Ctrl+3)"
                    } else {
                        "Open a book from Library to inspect its vocabulary analysis"
                    },
                    th.dark,
                ))
                .when(has_book, |b| {
                    b.on_click(cx.listener(|this, _, _, cx| this.navigate(Route::Book, cx)))
                }),
            )
            .child(
                compact_button(
                    "nav-reader",
                    if short_nav { "" } else { "Reader" },
                    Some(Icon::BookOpen),
                    None,
                    self.route == Route::Reader,
                    !has_book && last_book_id.is_none(),
                    &th,
                )
                .tooltip(tip("Open the built-in EPUB/TXT Reader with dictionary lookup & Read aloud (Ctrl+4)", th.dark))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if this.store.open_book.is_some() {
                        this.navigate(Route::Reader, cx);
                    } else if let Some(id) = &last_book_id {
                        this.open_book_in_reader(id, cx);
                    }
                })),
            )
            .when(comics, |d| d.child(
                compact_button(
                    "nav-comics",
                    if short_nav { "" } else { "Comics" },
                    Some(Icon::Comic),
                    None,
                    self.route == Route::Comics,
                    false,
                    &th,
                )
                .tooltip(tip("Comics (Experimental) — read CBZ, CBR and folders of pictures with dictionary lookup (Ctrl+5)", th.dark))
                .on_click(cx.listener(|this, _, _, cx| this.navigate(Route::Comics, cx))),
            ))
            .child(divider_v(18.0, &th))
            .child(
                compact_button(
                    "menu-add-books",
                    if short_actions { "" } else { "Add books" },
                    Some(Icon::FolderOpen),
                    Some(Icon::CaretDown),
                    self.open_menu == Some(OpenMenu::AddBooks),
                    false,
                    &th,
                )
                .tooltip(tip(
                    if self.store.settings.duchinese.enabled {
                        "Import local EPUB/TXT files, .hbook packages, or browse DuChinese, JJWXC, Slow Chinese & 두루책방 (Ctrl+O)"
                    } else {
                        "Import local EPUB/TXT files, .hbook packages, or browse JJWXC, Slow Chinese & 두루책방 (Ctrl+O)"
                    },
                    th.dark,
                ))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.open_menu = if this.open_menu == Some(OpenMenu::AddBooks) {
                        None
                    } else {
                        Some(OpenMenu::AddBooks)
                    };
                    cx.notify();
                })),
            )
            .child(
                compact_button(
                    "menu-vocab",
                    if short_actions { "" } else { "Vocabulary" },
                    Some(Icon::ListChecks),
                    None,
                    self.active_modal == Some(ActiveModal::Vocabulary),
                    false,
                    &th,
                )
                .tooltip(tip("Manage known words, curriculum levels, imported lists, lookups & names", th.dark))
                .on_click(cx.listener(|this, _, _, cx| {
                    if this.active_modal == Some(ActiveModal::Vocabulary) {
                        this.modal_return = None;
                        this.close_active_modal(None, cx);
                    } else {
                        this.modal_return = None;
                        this.open_vocab(this.vocab_page, cx);
                    }
                })),
            )
            .child(
                compact_button(
                    "menu-help",
                    if short_actions { "" } else { "Help" },
                    Some(Icon::Info),
                    Some(Icon::CaretDown),
                    self.open_menu == Some(OpenMenu::Help),
                    false,
                    &th,
                )
                .tooltip(tip("What's new, how analysis works, keyboard shortcuts & updates", th.dark))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.open_menu = if this.open_menu == Some(OpenMenu::Help) {
                        None
                    } else {
                        Some(OpenMenu::Help)
                    };
                    cx.notify();
                })),
            );

        // Draggable spacer in the middle of the custom titlebar.
        // On Windows, GPUI's `WindowControlArea::Drag` returns `HTCAPTION` so dragging,
        // Aero Snap, dragging down from maximized to restore, and double-click maximize/restore
        // all work natively (and leaving a 5px top margin when windowed preserves `HTTOP` resize).
        let is_max = window.is_maximized();
        let drag_spacer = if cfg!(windows) {
            div()
                .flex_1()
                .h_full()
                .pt(if is_max { px(0.0) } else { px(5.0) })
                .child(
                    div()
                        .id("titlebar-drag")
                        .size_full()
                        .window_control_area(WindowControlArea::Drag),
                )
        } else {
            div().flex_1().h_full().child(
                div()
                    .id("titlebar-drag")
                    .size_full()
                    .on_mouse_down(MouseButton::Left, |ev, window, _| {
                        if ev.click_count == 2 {
                            window.zoom_window();
                        } else {
                            window.start_window_move();
                        }
                    })
                    .on_mouse_down(MouseButton::Right, |ev, window, _| {
                        window.show_window_menu(ev.position);
                    }),
            )
        };

        // Right utility buttons and Windows caption controls
        let mut right = div()
            .flex()
            .items_center()
            .gap(px(4.0))
            .child(
                icon_button(
                    "btn-sync-devices",
                    Icon::ArrowClockwise,
                    self.active_modal == Some(ActiveModal::Sync),
                    self.sync_needs_attention().then_some(th.yellow),
                    &th,
                )
                .tooltip(tip("Sync with a phone or Dropbox", th.dark))
                .on_click(cx.listener(|this, _, _, cx| {
                    if this.active_modal == Some(ActiveModal::Sync) {
                        this.modal_return = None;
                        this.close_active_modal(None, cx);
                    } else {
                        this.modal_return = None;
                        this.open_sync_modal(SyncTab::AndroidLan, cx);
                    }
                })),
            )
            .child(
                icon_button(
                    "btn-theme-menu",
                    Icon::Palette,
                    self.open_menu == Some(OpenMenu::Theme),
                    None,
                    &th,
                )
                .tooltip(tip(
                    format!("Choose app theme · {}", self.store.settings.theme.title()),
                    th.dark,
                ))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.open_menu =
                        (this.open_menu != Some(OpenMenu::Theme)).then_some(OpenMenu::Theme);
                    cx.notify();
                })),
            )
            .child(
                icon_button(
                    "btn-settings",
                    Icon::Gear,
                    self.active_modal == Some(ActiveModal::Settings),
                    if self.installed_update.is_some() {
                        Some(th.green)
                    } else if self.pending_update.is_some() {
                        Some(th.blue)
                    } else {
                        None
                    },
                    &th,
                )
                .tooltip(tip(
                    if let Some((_, tag)) = &self.installed_update {
                        format!(
                            "Settings — Update {} ready to restart (Ctrl+,)",
                            format_update_tag(tag)
                        )
                    } else if let Some(rel) = &self.pending_update {
                        format!(
                            "Settings — Update available ({}) (Ctrl+,)",
                            format_update_tag(&rel.tag)
                        )
                    } else {
                        "Settings — Appearance, Reader, Dictionary, Anki & Read aloud (Ctrl+,)"
                            .to_owned()
                    },
                    th.dark,
                ))
                .on_click(cx.listener(|this, _, _, cx| {
                    if this.active_modal == Some(ActiveModal::Settings) {
                        this.modal_return = None;
                        this.close_active_modal(None, cx);
                    } else {
                        this.modal_return = None;
                        let target =
                            if this.installed_update.is_some() || this.pending_update.is_some() {
                                this.settings_about_tab = AboutTab::Updates;
                                SettingsPage::About
                            } else {
                                this.settings_page
                            };
                        this.open_settings(target, cx);
                    }
                })),
            );

        if cfg!(windows) {
            // Use GPUI's native `WindowControlArea` without `.on_click` interception so
            // `HTMINBUTTON` / `HTMAXBUTTON` / `HTCLOSE` handle minimize, maximize/restore
            // toggle (plus Windows 11 Snap Layouts), and `WM_CLOSE` (`on_window_should_close`).
            right = right
                .child(divider_v(18.0, &th))
                .child(
                    div()
                        .id("win-min")
                        .w(th.sz(44.0))
                        .h(th.sz(44.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor(CursorStyle::PointingHand)
                        .hover(move |s| s.bg(th.hover_fill))
                        .window_control_area(WindowControlArea::Min)
                        .child(icon(Icon::Minus, 14.0, false, th.subtext1)),
                )
                .child(
                    div()
                        .id("win-max")
                        .w(th.sz(44.0))
                        .h(th.sz(44.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor(CursorStyle::PointingHand)
                        .hover(move |s| s.bg(th.hover_fill))
                        .window_control_area(WindowControlArea::Max)
                        .child(icon(
                            if is_max { Icon::Copy } else { Icon::Square },
                            13.0,
                            false,
                            th.subtext1,
                        )),
                )
                .child(
                    div()
                        .id("win-close")
                        .w(th.sz(46.0))
                        .h(th.sz(44.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor(CursorStyle::PointingHand)
                        .hover(|s| s.bg(hex(0xc42b1c)))
                        .window_control_area(WindowControlArea::Close)
                        .child(icon(Icon::X, 14.0, false, th.subtext1)),
                );
        } else if linux_csd {
            let controls = window.window_controls();
            right = right.child(divider_v(18.0, &th));
            if controls.minimize {
                right = right.child(
                    div()
                        .id("win-min")
                        .w(th.sz(40.0))
                        .h(th.sz(44.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor(CursorStyle::PointingHand)
                        .hover(move |s| s.bg(th.hover_fill))
                        .tooltip(tip("Minimize", th.dark))
                        .on_click(|_, window, _| window.minimize_window())
                        .child(icon(Icon::Minus, 14.0, false, th.subtext1)),
                );
            }
            if controls.maximize {
                right = right.child(
                    div()
                        .id("win-max")
                        .w(th.sz(40.0))
                        .h(th.sz(44.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor(CursorStyle::PointingHand)
                        .hover(move |s| s.bg(th.hover_fill))
                        .tooltip(tip(if is_max { "Restore" } else { "Maximize" }, th.dark))
                        .on_click(|_, window, _| window.zoom_window())
                        .child(icon(
                            if is_max { Icon::Copy } else { Icon::Square },
                            13.0,
                            false,
                            th.subtext1,
                        )),
                );
            }
            right = right.child(
                div()
                    .id("win-close")
                    .w(th.sz(44.0))
                    .h(th.sz(44.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor(CursorStyle::PointingHand)
                    .hover(|s| s.bg(hex(0xc42b1c)))
                    .tooltip(tip("Close", th.dark))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.close_window(window, cx);
                    }))
                    .child(icon(Icon::X, 14.0, false, th.subtext1)),
            );
        }

        bar = bar.child(left).child(drag_spacer).child(right);
        bar
    }

    fn render_open_dropdown(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        let menu = self.open_menu?;
        let th = self.theme();
        let reduce = self.reduce_motion;

        if menu == OpenMenu::Update {
            return Some(self.render_update_popover(&th, reduce, cx));
        }

        let left_inset = if cfg!(target_os = "macos") && !window.is_fullscreen() {
            76.0
        } else {
            12.0
        };
        let vp_w: f32 = window.viewport_size().width.into();
        let (more, more_short) = if self.store.settings.comics {
            (94.0, 38.0)
        } else {
            (0.0, 0.0)
        };
        let nav_width = if vp_w < (970.0 + more) * th.ui_scale {
            230.0 + more_short
        } else {
            456.0 + more
        };
        let actions_width = if vp_w < (1120.0 + more) * th.ui_scale {
            114.0
        } else {
            230.0
        };
        let (left_px, pop) = match menu {
            OpenMenu::Update => unreachable!(),
            OpenMenu::Theme => {
                let width = 266.0 * th.ui_scale;
                let right = if cfg!(windows) { 147.0 } else { 12.0 };
                let max_h = f32::from(window.viewport_size().height) - 44.0 * th.ui_scale - 28.0;
                (
                    (vp_w - width - right * th.ui_scale).max(12.0),
                    popover_surface(&th).w(px(width)).child(
                        div()
                            .id("theme-menu-scroll")
                            .max_h(px(max_h.max(80.0)))
                            .overflow_y_scroll()
                            .child(modals::appearance_picker(self, &th, true, cx)),
                    ),
                )
            }
            OpenMenu::AddBooks => (
                left_inset + nav_width * th.ui_scale,
                popover_surface(&th)
                    .min_w(th.sz(246.0))
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(
                        menu_row(
                            "m-add-files",
                            "From files…",
                            Some(Icon::FolderOpen),
                            Some("Ctrl+O"),
                            &th,
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.pick_and_open_book(cx))),
                    )
                    .child(divider_h(&th))
                    .when(self.store.settings.duchinese.enabled, |d| {
                        d.child(
                            menu_row("m-add-du", "DuChinese…", Some(Icon::BookOpen), None, &th)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.open_catalogue_modal(CatalogueTab::DuChinese, cx);
                                })),
                        )
                    })
                    .child(
                        menu_row(
                            "m-add-jj",
                            "JJWXC (晋江文学城)…",
                            Some(Icon::Download),
                            None,
                            &th,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.open_catalogue_modal(CatalogueTab::Jjwxc, cx);
                        })),
                    )
                    .child(
                        menu_row("m-add-sc", "Slow Chinese…", Some(Icon::Play), None, &th)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.open_catalogue_modal(CatalogueTab::SlowChinese, cx);
                            })),
                    )
                    .child(
                        menu_row(
                            "m-add-kr",
                            "두루책방 (Korean)…",
                            Some(Icon::Books),
                            None,
                            &th,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.open_catalogue_modal(CatalogueTab::Duru, cx);
                        })),
                    )
                    .child(divider_h(&th))
                    .child(
                        menu_row(
                            "m-add-hbook",
                            "Import audio package (.hbook)…",
                            Some(Icon::ArrowSquareIn),
                            None,
                            &th,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.open_menu = None;
                            this.import_hbook_dialog(cx);
                        })),
                    ),
            ),
            OpenMenu::Help => (
                left_inset + (nav_width + actions_width) * th.ui_scale,
                popover_surface(&th)
                    .min_w(th.sz(230.0))
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(
                        menu_row("m-help-whatsnew", "What’s new", Some(Icon::Star), None, &th)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.open_whats_new(cx);
                            })),
                    )
                    .child(divider_h(&th))
                    .child(
                        menu_row(
                            "m-help-method",
                            "How analysis works",
                            Some(Icon::Lightbulb),
                            None,
                            &th,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.settings_about_tab = AboutTab::HowItWorks;
                            this.open_settings(SettingsPage::About, cx);
                        })),
                    )
                    .child(
                        menu_row(
                            "m-help-keys",
                            "Keyboard shortcuts",
                            Some(Icon::List),
                            None,
                            &th,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.open_settings(SettingsPage::Shortcuts, cx);
                        })),
                    )
                    .child(
                        menu_row(
                            "m-help-about",
                            "About & updates…",
                            Some(Icon::Info),
                            None,
                            &th,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.settings_about_tab = AboutTab::Updates;
                            this.open_settings(SettingsPage::About, cx);
                        })),
                    ),
            ),
        };

        let clamped_left = left_px.min((vp_w - 260.0 * th.ui_scale).max(12.0));

        Some(
            div()
                .id("dropdown-backdrop")
                .occlude()
                .absolute()
                .top(th.sz(44.0))
                .left_0()
                .right_0()
                .bottom_0()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.open_menu = None;
                        cx.stop_propagation();
                        cx.notify();
                    }),
                )
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(|this, _, _, cx| {
                        this.open_menu = None;
                        cx.stop_propagation();
                        cx.notify();
                    }),
                )
                .child(
                    div()
                        .absolute()
                        .top(px(6.0))
                        .left(px(clamped_left))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(
                            pop.with_animation("drop-anim", motion::snappy(reduce), |el, t| {
                                el.opacity(t)
                            }),
                        ),
                ),
        )
    }

    fn render_update_popover(
        &self,
        th: &YeduTheme,
        reduce: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let ver = hanstat::update::version_string();
        let disabled_reason = hanstat::update::disabled_reason();
        let can_install = disabled_reason.is_none();

        let (title, title_color, subtitle) = if let Some((_, tag)) = &self.installed_update {
            (
                "Update ready".to_owned(),
                th.green_ink,
                format!("v{ver} → {} installed", format_update_tag(tag)),
            )
        } else if self.update_installing {
            let sub = if let Some(rel) = &self.pending_update {
                format!("v{ver} → {}", format_update_tag(&rel.tag))
            } else {
                format!("v{ver}")
            };
            ("Installing update…".to_owned(), th.blue_ink, sub)
        } else if let Some(rel) = &self.pending_update {
            (
                "Update available".to_owned(),
                th.blue_ink,
                format!(
                    "v{ver} → {} · {:.1} MB",
                    format_update_tag(&rel.tag),
                    rel.size as f64 / (1024.0 * 1024.0)
                ),
            )
        } else {
            (
                format!("夜读 v{ver}"),
                th.text,
                if self.update_checking {
                    "Checking GitHub Releases…".to_owned()
                } else {
                    "Current desktop version".to_owned()
                },
            )
        };

        let mut pop = popover_surface(th)
            .w(th.sz(316.0))
            .p(px(14.0))
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(
                        div()
                            .text_size(th.sz(13.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(title_color)
                            .child(title),
                    )
                    .child(
                        div()
                            .text_size(th.sz(11.5))
                            .text_color(th.muted)
                            .child(subtitle),
                    ),
            );

        // Release notes preview when a pending update has notes.
        if self.installed_update.is_none()
            && let Some(rel) = &self.pending_update
        {
            let notes = update_notes_preview(&rel.notes);
            if !notes.is_empty() {
                pop = pop.child(
                    div()
                        .id("update-pop-notes")
                        .w_full()
                        .max_h(th.sz(132.0))
                        .overflow_y_scroll()
                        .p(px(9.0))
                        .rounded(px(8.0))
                        .bg(th.mantle)
                        .border_1()
                        .border_color(th.hairline)
                        .text_size(th.sz(11.5))
                        .line_height(th.sz(16.5))
                        .text_color(th.subtext1)
                        .child(notes),
                );
            }
        }

        // Live progress bar while downloading / installing.
        if self.update_installing {
            let frac = match self.update_install_stage {
                Some(UpdateInstallStage::Downloading { done, total }) if total > 0 => {
                    (done as f32 / total as f32).clamp(0.0, 1.0)
                }
                Some(UpdateInstallStage::Installing) => 1.0,
                _ => 0.0,
            };
            let status_line = self
                .update_status
                .clone()
                .unwrap_or_else(|| "Downloading update…".to_owned());
            pop = pop.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(
                        div()
                            .w_full()
                            .h(px(5.0))
                            .rounded_full()
                            .bg(th.surface0)
                            .overflow_hidden()
                            .child(div().h_full().w(gpui::relative(frac)).bg(th.blue)),
                    )
                    .child(
                        div()
                            .text_size(th.sz(11.5))
                            .text_color(th.subtext1)
                            .child(status_line),
                    )
                    .when(self.update_restart_after, |d| {
                        d.child(
                            div()
                                .text_size(th.sz(11.0))
                                .text_color(th.muted)
                                .child("夜读 will restart automatically when ready."),
                        )
                    }),
            );
        } else if let Some(st) = &self.update_status {
            let redundant = (self.pending_update.is_some() && st.starts_with("Update available:"))
                || (self.installed_update.is_some() && st.starts_with("Installed "))
                || (self.update_checking && st.starts_with("Checking "));
            if !redundant {
                let is_err = st.contains("failed:") || st.contains("Cannot ");
                pop = pop.child(
                    div()
                        .w_full()
                        .p(px(9.0))
                        .rounded(px(8.0))
                        .bg(if is_err {
                            with_alpha(th.red, 0.12)
                        } else {
                            th.mantle
                        })
                        .border_1()
                        .border_color(if is_err {
                            with_alpha(th.red, 0.35)
                        } else {
                            th.hairline
                        })
                        .text_size(th.sz(11.5))
                        .line_height(th.sz(16.0))
                        .text_color(if is_err { th.red_ink } else { th.subtext1 })
                        .child(st.clone()),
                );
            }
        }

        // Primary action(s).
        if self.installed_update.is_some() {
            pop = pop.child(
                button(
                    "upd-pop-restart",
                    "Restart 夜读",
                    Some(Icon::ArrowClockwise),
                    ButtonVariant::Primary,
                    false,
                    th,
                )
                .w_full()
                .h(th.sz(32.0))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.restart_app(window, cx);
                })),
            );
        } else if self.pending_update.is_some() {
            if can_install {
                let primary_label = if self.update_installing {
                    if self.update_restart_after {
                        "Installing & restarting…"
                    } else {
                        "Restart when ready"
                    }
                } else {
                    "Install & restart"
                };
                let primary_disabled = self.update_installing && self.update_restart_after;
                pop = pop.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(
                            button(
                                "upd-pop-install-restart",
                                primary_label,
                                Some(if self.update_installing {
                                    Icon::ArrowClockwise
                                } else {
                                    Icon::Download
                                }),
                                ButtonVariant::Primary,
                                primary_disabled,
                                th,
                            )
                            .w_full()
                            .h(th.sz(32.0))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.install_pending_update_bg(true, cx);
                            })),
                        )
                        .when(!self.update_installing, |col| {
                            col.child(
                                button(
                                    "upd-pop-install-only",
                                    "Install without restarting",
                                    None,
                                    ButtonVariant::Secondary,
                                    false,
                                    th,
                                )
                                .w_full()
                                .h(th.sz(30.0))
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.install_pending_update_bg(false, cx);
                                    },
                                )),
                            )
                        }),
                );
            } else {
                if let Some(reason) = disabled_reason {
                    pop = pop.child(
                        div()
                            .w_full()
                            .p(px(9.0))
                            .rounded(px(8.0))
                            .bg(th.mantle)
                            .text_size(th.sz(11.5))
                            .line_height(th.sz(16.0))
                            .text_color(th.subtext1)
                            .child(reason),
                    );
                }
                pop = pop.child(
                    button(
                        "upd-pop-releases",
                        "Open Releases page",
                        Some(Icon::Export),
                        ButtonVariant::Primary,
                        false,
                        th,
                    )
                    .w_full()
                    .h(th.sz(32.0))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.open_menu = None;
                        cx.open_url(hanstat::update::RELEASES_PAGE);
                        cx.notify();
                    })),
                );
            }
        } else {
            pop = pop.child(
                button(
                    "upd-pop-check",
                    if self.update_checking {
                        "Checking…"
                    } else {
                        "Check for updates"
                    },
                    Some(Icon::ArrowClockwise),
                    ButtonVariant::Secondary,
                    self.update_checking,
                    th,
                )
                .w_full()
                .h(th.sz(30.0))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.check_for_updates_bg(cx);
                })),
            );
        }

        // Secondary links.
        pop = pop.child(divider_h(th)).child(
            div()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(
                    menu_row("upd-pop-whatsnew", "What’s new", Some(Icon::Star), None, th)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.open_whats_new(cx);
                        })),
                )
                .child(
                    menu_row(
                        "upd-pop-about",
                        "About & updates…",
                        Some(Icon::Info),
                        None,
                        th,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.open_settings(SettingsPage::About, cx);
                    })),
                ),
        );

        div()
            .id("dropdown-backdrop")
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .bottom(th.sz(28.0))
            .on_click(cx.listener(|this, _, _, cx| {
                this.open_menu = None;
                cx.notify();
            }))
            .child(
                div()
                    .absolute()
                    .bottom(px(6.0))
                    .right(px(14.0))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        pop.with_animation("drop-anim", motion::snappy(reduce), |el, t| {
                            el.opacity(t)
                        }),
                    ),
            )
    }

    fn render_status_version_pill(&self, th: &YeduTheme, cx: &mut Context<Self>) -> Stateful<Div> {
        let ver = hanstat::update::version_string();
        let menu_open = self.open_menu == Some(OpenMenu::Update);

        let base = div()
            .id("status-version")
            .flex_none()
            .flex()
            .items_center()
            .gap(px(6.0))
            .whitespace_nowrap()
            .cursor(CursorStyle::PointingHand)
            .on_click(cx.listener(|this, _, _, cx| {
                this.open_menu = if this.open_menu == Some(OpenMenu::Update) {
                    None
                } else {
                    Some(OpenMenu::Update)
                };
                cx.notify();
            }));

        if self.update_installing {
            let label = match self.update_install_stage {
                Some(UpdateInstallStage::Downloading { done, total }) if total > 0 => {
                    let pct = ((done as f64 / total as f64) * 100.0).round() as u32;
                    format!("v{ver} · Updating {pct}%")
                }
                Some(UpdateInstallStage::Installing) => format!("v{ver} · Installing…"),
                _ => format!("v{ver} · Updating…"),
            };
            let tip_text = self
                .update_status
                .clone()
                .unwrap_or_else(|| "Installing update… Click for details".to_owned());
            let bg_hover = with_alpha(th.blue, 0.24);
            base.px(px(8.0))
                .py(px(1.5))
                .rounded_full()
                .bg(with_alpha(th.blue, if menu_open { 0.24 } else { 0.16 }))
                .border_1()
                .border_color(with_alpha(th.blue, 0.42))
                .font_weight(FontWeight::MEDIUM)
                .text_color(th.blue_ink)
                .hover(move |s| s.bg(bg_hover))
                .tooltip(tip(tip_text, th.dark))
                .child(icon(Icon::Download, 11.5, false, th.blue_ink))
                .child(label)
        } else if let Some((_, tag)) = &self.installed_update {
            let vtag = format_update_tag(tag);
            let bg_hover = with_alpha(th.green, 0.28);
            base.px(px(8.0))
                .py(px(1.5))
                .rounded_full()
                .bg(with_alpha(th.green, if menu_open { 0.28 } else { 0.18 }))
                .border_1()
                .border_color(with_alpha(th.green, 0.46))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(th.green_ink)
                .hover(move |s| s.bg(bg_hover))
                .tooltip(tip(
                    format!("{vtag} installed — Click to restart 夜读"),
                    th.dark,
                ))
                .child(icon(Icon::ArrowClockwise, 11.5, false, th.green_ink))
                .child(format!("v{ver} · Restart to {vtag}"))
        } else if let Some(rel) = &self.pending_update {
            let vtag = format_update_tag(&rel.tag);
            let bg_hover = with_alpha(th.blue, 0.26);
            base.px(px(8.0))
                .py(px(1.5))
                .rounded_full()
                .bg(with_alpha(th.blue, if menu_open { 0.26 } else { 0.16 }))
                .border_1()
                .border_color(with_alpha(th.blue, 0.42))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(th.blue_ink)
                .hover(move |s| s.bg(bg_hover))
                .tooltip(tip(
                    format!(
                        "Update available: {vtag} ({:.1} MB) — Click to install & restart",
                        rel.size as f64 / (1024.0 * 1024.0)
                    ),
                    th.dark,
                ))
                .child(
                    div()
                        .w(px(6.0))
                        .h(px(6.0))
                        .rounded_full()
                        .bg(th.blue)
                        .flex_none(),
                )
                .child(format!("v{ver} → {vtag}"))
        } else {
            let hover_fill = th.hover_fill;
            let text_col = th.text;
            base.px(px(6.0))
                .py(px(1.5))
                .rounded(px(6.0))
                .text_color(if menu_open { th.text } else { th.muted })
                .when(menu_open, |d| d.bg(hover_fill))
                .hover(move |s| s.bg(hover_fill).text_color(text_col))
                .tooltip(tip(
                    format!("夜读 v{ver} — Click to check for updates"),
                    th.dark,
                ))
                .child(format!("v{ver}"))
        }
    }

    fn render_home_cover_menu(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        let menu = self.home_cover_menu.clone()?;
        let book = self.store.books.iter().find(|b| b.id == menu.book_id)?;
        let th = self.theme();
        let reduce = self.reduce_motion;
        let book_id = book.id.clone();
        let marked_read = book.marked_read;
        let has_place = rs::left_at(&book_id).is_some();
        let has_stats = rs::with(|st| {
            st.books.get(&book_id).is_some_and(|b| {
                let t = b.totals();
                t.read_secs >= 1.0
                    || t.read_chars > 0
                    || t.listen_secs >= 1.0
                    || b.finished.is_some()
            })
        });
        let show_recent_opt = has_place || book.last_read.is_some();
        let show_reset_opt = has_place || has_stats;

        let vp = window.viewport_size();
        let vp_w: f32 = vp.width.into();
        let vp_h: f32 = vp.height.into();
        let menu_w = 228.0_f32 * th.ui_scale;
        let row_count = 3
            + usize::from(cfg!(feature = "lastingtales"))
            + usize::from(show_recent_opt)
            + usize::from(show_reset_opt);
        let menu_h = (row_count as f32 * 34.0 + 30.0) * th.ui_scale;
        let min_top = 52.0_f32 * th.ui_scale;
        let left_px = f32::from(menu.position.x)
            .min((vp_w - menu_w - 14.0).max(14.0))
            .max(14.0);
        let top_px = (f32::from(menu.position.y) + 6.0)
            .min((vp_h - menu_h - 14.0).max(min_top))
            .max(min_top);

        let id_ov = book_id.clone();
        #[cfg(feature = "lastingtales")]
        let id_lt = book_id.clone();
        let id_mark = book_id.clone();
        let id_hide = book_id.clone();
        let id_reset = book_id.clone();
        let id_del = book_id.clone();

        let mut pop = popover_surface(&th).w(px(menu_w)).child(
            menu_row(
                "hc-overview",
                "Overview",
                Some(Icon::BookBookmark),
                None,
                &th,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.home_cover_menu = None;
                this.open_book_in_analysis(&id_ov, cx);
            })),
        );
        #[cfg(feature = "lastingtales")]
        {
            let lt_sum = self.lt_book_summary(&id_lt);
            let lt_label = match lt_sum {
                Some(s) => format!("LastingTales · {s}"),
                None => "LastingTales…".to_owned(),
            };
            let lt_active = self.lt_book_has_active_journey(&id_lt);
            let lt_fg = if lt_active { th.mauve_ink } else { th.text };
            let lt_hover = th.hover_fill;
            pop = pop.child(
                div()
                    .id("hc-lastingtales")
                    .flex()
                    .items_center()
                    .gap(th.sz(9.0))
                    .h(th.sz(30.0))
                    .px(th.sz(10.0))
                    .rounded(px(7.0))
                    .cursor(CursorStyle::PointingHand)
                    .text_size(gpui::rems(12.5 / 16.0))
                    .text_color(lt_fg)
                    .hover(move |s| s.bg(lt_hover))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.home_cover_menu = None;
                        if let Some(entry) = this.store.history.find(&id_lt).cloned() {
                            this.lt_open_book(&entry.id, &entry.path, None, cx);
                        }
                    }))
                    .child(crate::lastingtales::lt_icon(14.0, lt_fg))
                    .child(lt_label),
            );
        }
        pop = pop.child(
            menu_row(
                "hc-mark",
                if marked_read {
                    "Edit reading dates…"
                } else {
                    "Mark as read"
                },
                Some(if marked_read {
                    Icon::CheckCircle
                } else {
                    Icon::Check
                }),
                None,
                &th,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.home_cover_menu = None;
                this.edit_reading_dates(&id_mark, cx);
            })),
        );

        if show_recent_opt || show_reset_opt {
            pop = pop.child(divider_h(&th));
        }
        if show_recent_opt {
            pop = pop.child(
                menu_row(
                    "hc-hide",
                    "Remove from recently read",
                    Some(Icon::EyeSlash),
                    None,
                    &th,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.home_cover_menu = None;
                    this.hide_book_from_recent(&id_hide, cx);
                })),
            );
        }
        if show_reset_opt {
            pop = pop.child(
                menu_row(
                    "hc-reset",
                    "Reset reading data…",
                    Some(Icon::ArrowCounterClockwise),
                    None,
                    &th,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.open_reset_book_modal(&id_reset, cx);
                })),
            );
        }

        pop = pop.child(divider_h(&th)).child(
            div()
                .id("hc-delete")
                .w_full()
                .px(px(10.0))
                .py(px(7.0))
                .rounded(px(7.0))
                .cursor(CursorStyle::PointingHand)
                .hover(move |s| s.bg(with_alpha(th.red, 0.14)))
                .flex()
                .items_center()
                .gap(px(9.0))
                .text_size(th.sz(13.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(th.red_ink)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.request_remove_book_from_library(&id_del, cx);
                }))
                .child(icon(Icon::Trash, 14.5, false, th.red_ink))
                .child("Delete from Library"),
        );

        Some(
            div()
                .id("home-cover-menu-backdrop")
                .occlude()
                .absolute()
                .inset_0()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.home_cover_menu = None;
                        cx.stop_propagation();
                        cx.notify();
                    }),
                )
                .child(
                    div()
                        .absolute()
                        .left(px(left_px))
                        .top(px(top_px))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(pop.with_animation(
                            "hc-menu-anim",
                            motion::snappy(reduce),
                            |el, t| el.opacity(t),
                        )),
                ),
        )
    }

    fn render_stats_book_menu(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        let menu = self.stats_book_menu.clone()?;
        let th = self.theme();
        let reduce = self.reduce_motion;
        let book_id = menu.book_id.clone();

        let vp = window.viewport_size();
        let vp_w: f32 = vp.width.into();
        let vp_h: f32 = vp.height.into();
        let menu_w = 228.0_f32 * th.ui_scale;
        let marked = self.store.known.read_book(&book_id).is_some();
        let has_sessions = rs::with(|st| {
            st.books
                .get(&book_id)
                .is_some_and(|b| !b.days.is_empty() || b.finished.is_some())
        });
        let menu_h = (if menu.in_library { 126.0 } else { 52.0 } + if marked { 36.0 } else { 0.0 })
            * th.ui_scale;
        let min_top = 52.0_f32 * th.ui_scale;
        let left_px = f32::from(menu.position.x)
            .min((vp_w - menu_w - 14.0).max(14.0))
            .max(14.0);
        let top_px = (f32::from(menu.position.y) + 6.0)
            .min((vp_h - menu_h - 14.0).max(min_top))
            .max(min_top);

        let mut pop = popover_surface(&th).w(px(menu_w));
        if menu.in_library {
            let id_read = book_id.clone();
            let id_ov = book_id.clone();
            pop = pop
                .child(
                    menu_row("sb-open", "Open in Reader", Some(Icon::BookOpen), None, &th)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.stats_book_menu = None;
                            this.open_book_in_reader(&id_read, cx);
                        })),
                )
                .child(
                    menu_row(
                        "sb-overview",
                        "Overview",
                        Some(Icon::BookBookmark),
                        None,
                        &th,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.stats_book_menu = None;
                        this.open_book_in_analysis(&id_ov, cx);
                    })),
                )
                .child(divider_h(&th));
        }
        if marked {
            let edit_id = book_id.clone();
            pop = pop.child(
                menu_row(
                    "sb-edit-dates",
                    "Edit reading dates…",
                    Some(Icon::CheckCircle),
                    None,
                    &th,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.stats_book_menu = None;
                    this.edit_reading_dates(&edit_id, cx);
                })),
            );
        }
        let id_del = book_id;
        if !marked || has_sessions {
            pop = pop.child(
                div()
                    .id("sb-delete-stats")
                    .w_full()
                    .px(px(10.0))
                    .py(px(7.0))
                    .rounded(px(7.0))
                    .cursor(CursorStyle::PointingHand)
                    .hover(move |s| s.bg(with_alpha(th.red, 0.14)))
                    .flex()
                    .items_center()
                    .gap(px(9.0))
                    .text_size(th.sz(13.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(th.red_ink)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.open_delete_book_stats_modal(&id_del, cx);
                    }))
                    .child(icon(Icon::Trash, 14.5, false, th.red_ink))
                    .child("Delete reading stats…"),
            );
        }

        Some(
            div()
                .id("stats-book-menu-backdrop")
                .occlude()
                .absolute()
                .inset_0()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.stats_book_menu = None;
                        cx.stop_propagation();
                        cx.notify();
                    }),
                )
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(|this, _, _, cx| {
                        this.stats_book_menu = None;
                        cx.stop_propagation();
                        cx.notify();
                    }),
                )
                .child(
                    div()
                        .absolute()
                        .left(px(left_px))
                        .top(px(top_px))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(pop.with_animation(
                            "sb-menu-anim",
                            motion::snappy(reduce),
                            |el, t| el.opacity(t),
                        )),
                ),
        )
    }

    pub fn render_delete_books_confirm_dialog(&self, cx: &mut Context<Self>) -> Div {
        let th = self.theme();
        let Some(targets) = self.pending_delete_books.as_ref() else {
            return div();
        };
        let n = targets.len();
        let sync_active = self.is_sync_active();
        let delete_all = sync_active && self.pending_delete_all_devices;
        let heading = if n == 1 {
            "Delete book?".to_owned()
        } else {
            format!("Delete {n} books?")
        };
        let body = if n == 1 {
            format!(
                "Choose how to remove “{}” from your library. Reading stats stay intact.",
                targets[0].1
            )
        } else {
            let preview: Vec<&str> = targets.iter().take(3).map(|(_, t)| t.as_str()).collect();
            let extra = n.saturating_sub(3);
            let list = if extra > 0 {
                format!("{} and {extra} more", preview.join(", "))
            } else {
                preview.join(", ")
            };
            format!(
                "Choose how to remove {n} books ({list}) from your library. Reading stats stay intact."
            )
        };
        let simple_body = if n == 1 {
            format!(
                "Are you sure you want to delete “{}” from your library? Reading stats stay intact.",
                targets[0].1
            )
        } else {
            let preview: Vec<&str> = targets.iter().take(3).map(|(_, t)| t.as_str()).collect();
            let extra = n.saturating_sub(3);
            let list = if extra > 0 {
                format!("{} and {extra} more", preview.join(", "))
            } else {
                preview.join(", ")
            };
            format!(
                "Are you sure you want to delete {n} books ({list}) from your library? Reading stats stay intact."
            )
        };
        let confirm_label = if sync_active {
            if delete_all {
                "Delete on all devices"
            } else {
                "Remove from this device"
            }
        } else if n == 1 {
            "Delete book"
        } else {
            "Delete books"
        };

        let content = div()
            .p(px(20.0))
            .flex()
            .flex_col()
            .gap(px(14.0))
            .child(
                div()
                    .when_some(self.chinese_ui_font_family(), |d, f| d.font_family(f))
                    .text_size(th.sz(13.0))
                    .line_height(th.sz(19.0))
                    .text_color(th.subtext1)
                    .child(if sync_active { body } else { simple_body }),
            )
            .when(sync_active, |d| {
                d.child(delete_scope(
                    delete_all,
                    "Keeps copies on other devices and Dropbox; won’t auto-download here again.",
                    |this, all| this.pending_delete_all_devices = all,
                    &th,
                    cx,
                ))
            });

        let footer = div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(
                button(
                    "del-confirm-cancel",
                    "Cancel",
                    None,
                    ButtonVariant::Secondary,
                    false,
                    &th,
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    this.close_active_modal(Some(window), cx);
                })),
            )
            .child(
                button(
                    "del-confirm-ok",
                    confirm_label,
                    Some(Icon::Trash),
                    ButtonVariant::Danger,
                    false,
                    &th,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.confirm_pending_delete_books(cx);
                })),
            );

        let close_btn = icon_button("del-confirm-x", Icon::X, false, None, &th)
            .on_click(cx.listener(|this, _, window, cx| {
                this.close_active_modal(Some(window), cx);
            }))
            .into_any_element();

        crate::components::modal_frame(
            450.0,
            None,
            heading,
            None,
            close_btn,
            content.into_any_element(),
            Some(footer.into_any_element()),
            &th,
        )
    }

    pub fn render_delete_file_dialog(&self, cx: &mut Context<Self>) -> Div {
        let th = self.theme();
        let Some(f) = self.pending_file_delete.as_ref() else {
            return div();
        };
        let (heading, what) = match f.kind {
            "dict" => (
                "Delete dictionary?",
                format!("the dictionary “{}”", f.title),
            ),
            "font" => ("Delete font?", format!("the font “{}”", f.title)),
            "vn_bg" => ("Delete background?", "this background".to_owned()),
            _ => ("Reset goal sound?", "your goal sound".to_owned()),
        };
        let synced = crate::sync_files::is_synced(f.kind);
        let body = if synced {
            format!("Where should {what} be deleted?")
        } else {
            format!("Delete {what}? This cannot be undone.")
        };
        let content = div()
            .p(px(20.0))
            .flex()
            .flex_col()
            .gap(px(14.0))
            .child(
                div()
                    .when_some(self.chinese_ui_font_family(), |d, f| d.font_family(f))
                    .text_size(th.sz(13.0))
                    .line_height(th.sz(19.0))
                    .text_color(th.subtext1)
                    .child(body),
            )
            .when(synced, |d| {
                d.child(delete_scope(
                    f.everywhere,
                    "Stays on your other devices and in Dropbox. Sync won’t bring it back here until you add it again.",
                    |this, all| {
                        if let Some(f) = this.pending_file_delete.as_mut() {
                            f.everywhere = all;
                        }
                    },
                    &th,
                    cx,
                ))
            });
        let footer = div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(
                button(
                    "fdel-cancel",
                    "Cancel",
                    None,
                    ButtonVariant::Secondary,
                    false,
                    &th,
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    this.close_active_modal(Some(window), cx);
                })),
            )
            .child(
                button(
                    "fdel-ok",
                    match (synced, f.everywhere) {
                        (true, true) => "Delete on all devices",
                        (true, false) => "Delete from this device",
                        _ => "Delete",
                    },
                    Some(Icon::Trash),
                    ButtonVariant::Danger,
                    false,
                    &th,
                )
                .on_click(cx.listener(|this, _, _, cx| this.confirm_delete_file(cx))),
            );
        let close = icon_button("fdel-x", Icon::X, false, None, &th)
            .on_click(cx.listener(|this, _, window, cx| {
                this.close_active_modal(Some(window), cx);
            }))
            .into_any_element();
        crate::components::modal_frame(
            450.0,
            None,
            heading.to_owned(),
            None,
            close,
            content.into_any_element(),
            Some(footer.into_any_element()),
            &th,
        )
    }

    fn render_status_bar(&mut self, cx: &mut Context<Self>) -> Div {
        let th = self.theme();
        let left_text = if let Some(warn) = &self.store.load_warning {
            warn.clone()
        } else if self.route == Route::Book
            && let Some(b) = &self.store.open_book
        {
            b.path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or(&b.title)
                .to_owned()
        } else if self.store.books.is_empty() {
            "Add books to start reading.".to_owned()
        } else {
            let n = self.store.books.len();
            format!("{n} {}", if n == 1 { "book" } else { "books" })
        };

        // Collapse simultaneous background jobs into a single status pill so the right edge never overflows.
        let mut job_parts: Vec<String> = Vec::new();
        let can_stop_batch = self.batch_status.is_some();
        if let Some(st) = &self.batch_status {
            job_parts.push(st.clone());
        } else if self.book_analyzing {
            job_parts.push("Analysing book…".to_owned());
        }
        if let Some(st) = self
            .style_rater
            .as_ref()
            .and(self.style_rater_status.as_ref())
        {
            job_parts.push(st.clone());
        }
        let unified_job = (!job_parts.is_empty()).then(|| job_parts.join(" · "));

        div()
            .w_full()
            .h(th.sz(28.0))
            .px(px(14.0))
            .bg(th.crust)
            .border_t_1()
            .border_color(th.hairline)
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .text_size(gpui::rems(11.5 / 16.0))
            .text_color(th.muted)
            .child(div().min_w_0().truncate().child(left_text))
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .when_some(unified_job, |d, st| {
                        d.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .px(px(9.0))
                                .py(px(1.5))
                                .rounded_full()
                                .bg(with_alpha(th.blue, 0.16))
                                .border_1()
                                .border_color(with_alpha(th.blue, 0.36))
                                .text_color(th.blue_ink)
                                .font_weight(FontWeight::MEDIUM)
                                .child(div().max_w(px(360.0)).truncate().child(st))
                                .when(can_stop_batch, |p| {
                                    p.child(
                                        div()
                                            .id("status-batch-stop")
                                            .px(px(6.0))
                                            .py(px(0.5))
                                            .rounded(px(4.0))
                                            .bg(with_alpha(th.red, 0.20))
                                            .text_color(th.red_ink)
                                            .cursor(CursorStyle::PointingHand)
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.stop_batch_analysis(cx);
                                            }))
                                            .child("Stop"),
                                    )
                                }),
                        )
                    })
                    .child(self.render_status_version_pill(&th, cx)),
            )
    }

    /// Top-level passive notification & undo stack floating above both the Reader and modals.
    fn render_floating_notifications(
        &self,
        in_reader: bool,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let th = self.theme();
        let now = Instant::now();
        let active_toast = self
            .toast
            .as_ref()
            .filter(|(_, until)| now < *until)
            .map(|(m, _)| m.clone());
        let active_undo = self
            .pending_book_undo
            .as_ref()
            .filter(|u| now < u.until)
            .and_then(|u| {
                let taken = &u.taken;
                if taken.len() == 1 {
                    Some(format!("Removed “{}”", taken[0].1.title))
                } else if !taken.is_empty() {
                    Some(format!("Removed {} books", taken.len()))
                } else {
                    None
                }
            });

        if active_toast.is_none() && active_undo.is_none() {
            return None;
        }

        let bottom_offset = if self.comic_shown().is_some() {
            56.0
        } else if in_reader {
            if self.bottom_bar.has_any_text() {
                44.0
            } else {
                16.0
            }
        } else {
            40.0
        };

        let mut stack = div()
            .absolute()
            .right(px(16.0))
            .bottom(th.sz(bottom_offset))
            .flex()
            .flex_col()
            .items_end()
            .gap(px(8.0));

        if let Some(undo_msg) = active_undo {
            stack = stack.child(
                div()
                    .id("floating-undo-book")
                    .max_w(th.sz(420.0))
                    .px(th.sz(12.0))
                    .py(th.sz(8.0))
                    .rounded(px(10.0))
                    .bg(th.popover_bg)
                    .border_1()
                    .border_color(with_alpha(th.peach, 0.45))
                    .shadow(th.popover_shadow())
                    .flex()
                    .items_center()
                    .gap(th.sz(10.0))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(th.sz(12.5))
                            .text_color(th.text)
                            .child(undo_msg),
                    )
                    .child(
                        div()
                            .id("floating-undo-btn")
                            .flex_none()
                            .px(th.sz(9.0))
                            .py(th.sz(3.0))
                            .rounded(px(6.0))
                            .bg(with_alpha(th.peach, 0.18))
                            .border_1()
                            .border_color(with_alpha(th.peach, 0.42))
                            .cursor(CursorStyle::PointingHand)
                            .text_size(th.sz(12.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(th.peach_ink)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.undo_remove_book(cx);
                            }))
                            .child("Undo"),
                    ),
            );
        }

        if let Some(msg) = active_toast {
            stack = stack.child(
                div()
                    .id("floating-toast")
                    .max_w(th.sz(400.0))
                    .px(th.sz(12.0))
                    .py(th.sz(8.0))
                    .rounded(px(10.0))
                    .bg(th.popover_bg)
                    .border_1()
                    .border_color(with_alpha(th.mauve, 0.40))
                    .shadow(th.popover_shadow())
                    .flex()
                    .items_center()
                    .gap(th.sz(8.0))
                    .child(icon(Icon::Info, 14.0, false, th.mauve_ink))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(th.sz(12.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(th.text)
                            .child(msg),
                    ),
            );
        }

        Some(stack)
    }

    fn handle_modifiers_changed(
        &mut self,
        ev: &gpui::ModifiersChangedEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.is_reading()
            || self.active_modal.is_some()
            || self.popup_resize_drag.is_some()
            || self.popup_lookup_off()
            || self.reader_selecting
            || !self.focus_handle.is_focused(window)
        {
            self.lookup_key_close.reset();
            return;
        }
        let modifier = self.dict_engine.modifier;
        if modifier == crate::dict_popup::LookupModifier::None {
            self.lookup_key_close.reset();
            return;
        }
        let held = modifier.is_held(&ev.modifiers);
        let dismiss_enabled = self.dict_engine.config.dismiss_on_lookup_key;
        let popup_open = self.active_lookup.is_some();
        let rev = (
            self.popup_lookup_rev[0],
            self.popup_lookup_seq,
            self.popup_child_lookup_seq,
            self.popup_children.len(),
        );
        match self
            .lookup_key_close
            .on_modifier_state(held, dismiss_enabled, popup_open, rev)
        {
            crate::dict_popup::LookupKeyAction::TriggerLookup => {
                let targets = self.reader_hover_targets.clone();
                targets.trigger_lookup_at_mouse(self, window, cx);
            }
            crate::dict_popup::LookupKeyAction::DismissPopup => {
                if self.close_all_popups() {
                    self.popup_dismissed_at = Instant::now();
                    cx.notify();
                }
            }
            crate::dict_popup::LookupKeyAction::None => {}
        }
    }
}

impl Focusable for YeduApp {
    fn focus_handle(&self, _cx: &gpui::App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for YeduApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.history_foreground.is_none() {
            self.history_foreground = Some(window.is_window_active());
            cx.observe_window_activation(window, |app, w, _| {
                app.history_foreground = Some(w.is_window_active());
            })
            .detach();
        }
        let th = self.theme();
        if !self.media_controls_attempted {
            self.media_controls_attempted = true;
            self.media_controls = crate::media_controls::DesktopMediaControls::attach(window);
        }
        if self.active_modal != Some(ActiveModal::BookReport) {
            self.report_dialog = None;
        }
        window.set_rem_size(px(16.0 * th.ui_scale));
        if self.comic_shown().is_none()
            && std::mem::take(&mut self.comic_full_screen)
            && window.is_fullscreen()
        {
            window.toggle_fullscreen();
        }
        for image in self.comic_retired.drain(..) {
            let _ = window.drop_image(image);
        }
        let in_reader = self.is_reading();
        self.reader_hover_targets.clear_reader();
        let reader_has_text_input = self.active_modal.is_some()
            || self.comic.as_ref().is_some_and(|c| c.editing.is_some())
            || self.reader_search_open
            || self.reader_aa_open
            || self
                .popup_children
                .last()
                .or(self.active_lookup.as_ref())
                .is_some_and(|l| l.groups.iter().any(|g| g.unlisted));
        if in_reader && !reader_has_text_input && !self.focus_handle.is_focused(window) {
            self.focus_handle.focus(window);
        }

        if self.route != Route::Home || !self.seasonal_effects().snow {
            self.home_snow = None;
        }
        let body: AnyElement = match self.route {
            Route::Home => home::render_home(self, window, cx),
            Route::Progress => crate::views::progress::render(self, window, cx).into_any_element(),
            Route::Library => library::render_library(self, window, cx).into_any_element(),
            Route::Book => book::render_book(self, window, cx),
            Route::Reader => reader::render_reader(self, window, cx).into_any_element(),
            Route::Comics if self.comic.is_some() => {
                crate::views::comic::render_comic(self, window, cx).into_any_element()
            }
            Route::Comics => {
                crate::views::comics::render_comics(self, window, cx).into_any_element()
            }
        };

        let mut shell = div()
            .id("yedu-root")
            .on_key_down(cx.listener(Self::handle_key_down))
            .on_modifiers_changed(cx.listener(Self::handle_modifiers_changed))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, _| {
                    this.lookup_key_close.on_other_input();
                    // Return keyboard focus to the root app when clicking outside any
                    // `TextInput` (which calls `prevent_default` + `stop_propagation`),
                    // WITHOUT calling `window.prevent_default()` — GPUI's `.track_focus()`
                    // calls `prevent_default()` on every `MouseDown`, which causes GPUI's
                    // Windows `WM_NCLBUTTONDOWN` handler to swallow native titlebar drag,
                    // resize borders (`HTTOP`), and caption buttons (`Min`/`Max`/`Close`).
                    if !window.default_prevented() {
                        this.focus_handle.focus(window);
                    }
                }),
            )
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, win, cx| {
                this.update_mascot_drag(ev, win, cx);
                this.update_lib_col_resize(ev, cx);
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _, cx| {
                    this.finish_mascot_drag(cx);
                    this.finish_lib_col_resize(cx);
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _, cx| {
                    this.finish_mascot_drag(cx);
                    this.finish_lib_col_resize(cx);
                }),
            )
            .when(self.lib_col_resize_drag.is_some(), |d| {
                d.cursor(CursorStyle::ResizeLeftRight)
            })
            .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
                this.handle_dropped_paths(paths, cx);
            }))
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .font_family(SharedString::from(FONT_UI))
            .map(|mut el| {
                el.style().text.get_or_insert_default().font_fallbacks =
                    Some(crate::icons::cjk_fallbacks(self.library_lang));
                el
            })
            .text_size(th.sz(14.0))
            .bg(th.mantle)
            .text_color(th.text)
            .child(
                // Zero-size off-screen anchor keeps `self.focus_handle` in the dispatch
                // tree under `yedu-root` for global shortcuts without intercepting mouse hits.
                div()
                    .absolute()
                    .top(px(-10.0))
                    .left(px(-10.0))
                    .w(px(0.0))
                    .h(px(0.0))
                    .track_focus(&self.focus_handle),
            );

        if !in_reader {
            shell = shell.child(self.render_toolbar(window, cx));
        }

        shell = shell.child(body);

        if !in_reader {
            shell = shell.child(self.render_status_bar(cx));
        }

        let mascot_above_settings = self.active_modal == Some(ActiveModal::Settings);
        let mascot_el = if self.active_modal.is_none() || mascot_above_settings {
            Some(self.mascot_view.clone())
        } else {
            None
        };

        if mascot_above_settings {
            // Render modal first, then float the mascot crisp & un-dimmed above Settings
            // so users can judge size & design live and drag/click without closing Settings.
            if let Some(dropdown) = self.render_open_dropdown(window, cx) {
                shell = shell.child(dropdown);
            }
            if let Some(modal) = modals::render_modal_overlay(self, window, cx) {
                shell = shell.child(modal);
            }
            if let Some(m) = mascot_el {
                shell = shell.child(m);
            }
        } else {
            if let Some(m) = mascot_el {
                shell = shell.child(m);
            }
            if let Some(dropdown) = self.render_open_dropdown(window, cx) {
                shell = shell.child(dropdown);
            }
            if let Some(cover_menu) = self.render_home_cover_menu(window, cx) {
                shell = shell.child(cover_menu);
            }
            if let Some(stats_menu) = self.render_stats_book_menu(window, cx) {
                shell = shell.child(stats_menu);
            }
            if let Some(modal) = modals::render_modal_overlay(self, window, cx) {
                shell = shell.child(modal);
            }
        }

        if let Some(notifs) = self.render_floating_notifications(in_reader, cx) {
            shell = shell.child(notifs);
        }

        if cfg!(target_os = "linux")
            && let Decorations::Client { tiling } = window.window_decorations()
            && !window.is_fullscreen()
            && !window.is_maximized()
        {
            let edge = 5.0_f32;
            let corner = 10.0_f32;
            if !tiling.top && !tiling.bottom && !tiling.left && !tiling.right {
                shell = shell.border_1().border_color(th.hairline);
            }
            if !tiling.top {
                shell = shell.child(
                    div()
                        .id("linux-resize-top")
                        .absolute()
                        .top_0()
                        .left(px(corner))
                        .right(px(corner))
                        .h(px(edge))
                        .cursor(CursorStyle::ResizeUpDown)
                        .on_mouse_down(MouseButton::Left, |_, window, cx| {
                            cx.stop_propagation();
                            window.start_window_resize(ResizeEdge::Top);
                        }),
                );
            }
            if !tiling.bottom {
                shell = shell.child(
                    div()
                        .id("linux-resize-bottom")
                        .absolute()
                        .bottom_0()
                        .left(px(corner))
                        .right(px(corner))
                        .h(px(edge))
                        .cursor(CursorStyle::ResizeUpDown)
                        .on_mouse_down(MouseButton::Left, |_, window, cx| {
                            cx.stop_propagation();
                            window.start_window_resize(ResizeEdge::Bottom);
                        }),
                );
            }
            if !tiling.left {
                shell = shell.child(
                    div()
                        .id("linux-resize-left")
                        .absolute()
                        .left_0()
                        .top(px(corner))
                        .bottom(px(corner))
                        .w(px(edge))
                        .cursor(CursorStyle::ResizeLeftRight)
                        .on_mouse_down(MouseButton::Left, |_, window, cx| {
                            cx.stop_propagation();
                            window.start_window_resize(ResizeEdge::Left);
                        }),
                );
            }
            if !tiling.right {
                shell = shell.child(
                    div()
                        .id("linux-resize-right")
                        .absolute()
                        .right_0()
                        .top(px(corner))
                        .bottom(px(corner))
                        .w(px(edge))
                        .cursor(CursorStyle::ResizeLeftRight)
                        .on_mouse_down(MouseButton::Left, |_, window, cx| {
                            cx.stop_propagation();
                            window.start_window_resize(ResizeEdge::Right);
                        }),
                );
            }
            if !tiling.top && !tiling.left {
                shell = shell.child(
                    div()
                        .id("linux-resize-tl")
                        .absolute()
                        .top_0()
                        .left_0()
                        .w(px(corner))
                        .h(px(corner))
                        .cursor(CursorStyle::ResizeUpLeftDownRight)
                        .on_mouse_down(MouseButton::Left, |_, window, cx| {
                            cx.stop_propagation();
                            window.start_window_resize(ResizeEdge::TopLeft);
                        }),
                );
            }
            if !tiling.top && !tiling.right {
                shell = shell.child(
                    div()
                        .id("linux-resize-tr")
                        .absolute()
                        .top_0()
                        .right_0()
                        .w(px(corner))
                        .h(px(corner))
                        .cursor(CursorStyle::ResizeUpRightDownLeft)
                        .on_mouse_down(MouseButton::Left, |_, window, cx| {
                            cx.stop_propagation();
                            window.start_window_resize(ResizeEdge::TopRight);
                        }),
                );
            }
            if !tiling.bottom && !tiling.left {
                shell = shell.child(
                    div()
                        .id("linux-resize-bl")
                        .absolute()
                        .bottom_0()
                        .left_0()
                        .w(px(corner))
                        .h(px(corner))
                        .cursor(CursorStyle::ResizeUpRightDownLeft)
                        .on_mouse_down(MouseButton::Left, |_, window, cx| {
                            cx.stop_propagation();
                            window.start_window_resize(ResizeEdge::BottomLeft);
                        }),
                );
            }
            if !tiling.bottom && !tiling.right {
                shell = shell.child(
                    div()
                        .id("linux-resize-br")
                        .absolute()
                        .bottom_0()
                        .right_0()
                        .w(px(corner))
                        .h(px(corner))
                        .cursor(CursorStyle::ResizeUpLeftDownRight)
                        .on_mouse_down(MouseButton::Left, |_, window, cx| {
                            cx.stop_propagation();
                            window.start_window_resize(ResizeEdge::BottomRight);
                        }),
                );
            }
        }

        shell
    }
}

#[cfg(test)]
mod import_tests {
    #[test]
    fn catalogue_selections_survive_restart() {
        let prefs = super::CataloguePrefs {
            levels: ["Newbie".to_owned(), "Advanced".to_owned()]
                .into_iter()
                .collect(),
            kind: Some("Course".into()),
            sort: super::DuSort::Newest,
            hide_imported: true,
            include_notes: Some(false),
            duru_hide_imported: true,
        };
        let saved: super::CataloguePrefs =
            serde_json::from_slice(&serde_json::to_vec(&prefs).unwrap()).unwrap();
        assert_eq!(saved.levels, prefs.levels);
        assert_eq!(saved.sort, prefs.sort);
        assert_eq!(saved.kind, prefs.kind);
        assert_eq!(saved.include_notes, Some(false));
        assert!(saved.hide_imported && saved.duru_hide_imported);
    }

    #[test]
    fn package_uses_embedded_title_or_original_txt_name() {
        use std::io::{Cursor, Write};
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        let mut epub = zip::ZipWriter::new(Cursor::new(Vec::new()));
        epub.start_file("content.opf", opts).unwrap();
        epub.write_all("<package><metadata><title>第一卷</title></metadata></package>".as_bytes())
            .unwrap();
        let data = epub.finish().unwrap().into_inner();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("renamed.hbook");
        for (bytes, filename, expected) in [
            (data.as_slice(), "book.epub", "第一卷"),
            (b"text".as_slice(), "第二卷.txt", "第二卷"),
        ] {
            let mut bundle = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
            bundle.start_file("book", opts).unwrap();
            bundle.write_all(bytes).unwrap();
            bundle.finish().unwrap();
            assert_eq!(super::package_title(&path, filename), expected);
        }
    }

    #[test]
    fn title_matching() {
        assert_eq!(
            super::conflict_title(" 《One　 TWO》 "),
            super::conflict_title("「one two」")
        );
        assert_ne!(
            super::conflict_title("第一卷"),
            super::conflict_title("第二卷")
        );
    }
}

#[cfg(test)]
mod update_ui_tests {
    use super::*;

    #[test]
    fn format_update_tag_normalises_v_prefix() {
        assert_eq!(format_update_tag("2026.12.11.03"), "v2026.12.11.03");
        assert_eq!(format_update_tag("v0.8.0"), "v0.8.0");
        assert_eq!(format_update_tag("v2026.12.11.03"), "v2026.12.11.03");
    }

    #[test]
    fn update_notes_preview_truncates_on_char_boundary() {
        assert_eq!(
            update_notes_preview("  ### Fixed\n- Bug  "),
            "### Fixed\n- Bug"
        );
        let long_cjk = "更新说明。".repeat(200);
        let preview = update_notes_preview(&long_cjk);
        assert!(preview.ends_with('…'));
        assert_eq!(preview.chars().count(), 601);
    }
}

#[cfg(test)]
mod shortcut_spec_tests {
    use super::*;

    #[test]
    fn shortcut_ids_and_default_combos_are_unique() {
        let mut ids = std::collections::HashSet::new();
        let mut combos = std::collections::HashSet::new();
        for spec in SHORTCUT_SPECS {
            assert!(ids.insert(spec.id), "duplicate shortcut id {}", spec.id);
            assert!(
                combos.insert(spec.default_combo.to_ascii_lowercase()),
                "default combo {} reused by {}",
                spec.default_combo,
                spec.id
            );
        }
    }
}

/// Resolve a saved reader theme ID (including legacy `"oled-black"` → `"black"`
/// and custom themes with or without the `"custom-"` prefix).
fn resolve_saved_reader_theme_id(
    saved: &str,
    custom_themes: &[crate::theme::CustomThemeSpec],
    dark_mode: bool,
) -> String {
    if let Some(t) = hanstat_reading_core::theme::reader_theme_by_id_opt(saved) {
        t.id.to_owned()
    } else if let Some(ct) = custom_themes
        .iter()
        .find(|t| t.id == saved || t.id.strip_prefix("custom-") == Some(saved))
    {
        ct.id.clone()
    } else if dark_mode {
        "catppuccin-mocha".to_owned()
    } else {
        "catppuccin-latte".to_owned()
    }
}

/// Resolve saved word-highlight mode from `reader.json`, checking GPUI's `"marks"`
/// first and falling back to pre-GPUI's `"words"` object.
fn resolve_saved_word_highlights(
    extra: &serde_json::Map<String, serde_json::Value>,
) -> WordHighlightMode {
    let mode = extra
        .get("marks")
        .or_else(|| extra.get("words"))
        .and_then(|m| m.get("mode"))
        .and_then(|v| v.as_str());
    match mode {
        Some("Unknown" | "unknown") => WordHighlightMode::UnknownOnly,
        Some("Anki" | "anki") => WordHighlightMode::ByAnkiStatus,
        _ => WordHighlightMode::Off,
    }
}

/// The read-status filter that builds before the GPUI app kept as the Read
/// column's filter in the columns file: "not read" or "read" only.
fn legacy_read_filter(columns: &hanstat::library_columns::Columns) -> ReadFilter {
    match columns.filter(HistCol::Read) {
        Some(f) if !f.values && f.blanks => ReadFilter::Unread,
        Some(f) if f.values && !f.blanks => ReadFilter::Read,
        _ => ReadFilter::All,
    }
}

#[cfg(test)]
mod library_view_state_tests {
    use super::{LibrarySort, legacy_read_filter};
    use hanstat::library_columns::{Columns, FieldType, Filter, HistCol};
    use hanstat::settings::ReadFilter;

    #[test]
    fn saved_sort_survives_only_while_its_column_is_shown() {
        let mut cols = Columns::default();
        let fid = cols.add_field("Rating", FieldType::Rating);
        cols.set_shown(HistCol::Field(fid), true);
        for s in [
            LibrarySort::Recent,
            LibrarySort::Col(HistCol::Title),
            LibrarySort::Col(HistCol::Read),
            LibrarySort::Col(HistCol::Field(fid)),
        ] {
            assert_eq!(LibrarySort::from_saved(s.saved_key().as_deref(), &cols), s);
        }
        cols.set_shown(HistCol::Field(fid), false);
        let key = LibrarySort::Col(HistCol::Field(fid)).saved_key();
        assert_eq!(
            LibrarySort::from_saved(key.as_deref(), &cols),
            LibrarySort::Recent
        );
        assert_eq!(
            LibrarySort::from_saved(Some("Field:999"), &cols),
            LibrarySort::Recent
        );
        assert_eq!(
            LibrarySort::from_saved(Some("NoSuchColumn"), &cols),
            LibrarySort::Recent
        );
    }

    #[test]
    fn old_read_column_filter_becomes_the_read_filter() {
        let mut cols = Columns::default();
        assert_eq!(legacy_read_filter(&cols), ReadFilter::All);
        let not_read = Filter {
            values: false,
            ..Filter::default()
        };
        cols.set_filter(HistCol::Read, not_read);
        assert_eq!(legacy_read_filter(&cols), ReadFilter::Unread);
        let read = Filter {
            blanks: false,
            ..Filter::default()
        };
        cols.set_filter(HistCol::Read, read);
        assert_eq!(legacy_read_filter(&cols), ReadFilter::Read);
    }

    #[test]
    fn saved_reader_theme_maps_legacy_oled_black_and_custom_themes() {
        use super::resolve_saved_reader_theme_id;
        use crate::theme::CustomThemeSpec;
        let custom = vec![CustomThemeSpec {
            id: "custom-ink".to_owned(),
            name: "Ink".to_owned(),
            ..CustomThemeSpec::default()
        }];
        assert_eq!(
            resolve_saved_reader_theme_id("oled-black", &custom, false),
            "black"
        );
        assert_eq!(
            resolve_saved_reader_theme_id("solarized-light", &custom, true),
            "solarized-light"
        );
        assert_eq!(
            resolve_saved_reader_theme_id("ink", &custom, true),
            "custom-ink"
        );
        assert_eq!(
            resolve_saved_reader_theme_id("missing-theme", &custom, false),
            "catppuccin-latte"
        );
    }

    #[test]
    fn saved_word_highlights_falls_back_to_legacy_words_key() {
        use super::{WordHighlightMode, resolve_saved_word_highlights};
        let legacy: serde_json::Map<String, serde_json::Value> =
            serde_json::from_str(r#"{"words":{"mode":"Anki"}}"#).unwrap();
        assert_eq!(
            resolve_saved_word_highlights(&legacy),
            WordHighlightMode::ByAnkiStatus
        );
        let both: serde_json::Map<String, serde_json::Value> =
            serde_json::from_str(r#"{"words":{"mode":"Anki"},"marks":{"mode":"Unknown"}}"#)
                .unwrap();
        assert_eq!(
            resolve_saved_word_highlights(&both),
            WordHighlightMode::UnknownOnly
        );
    }
}

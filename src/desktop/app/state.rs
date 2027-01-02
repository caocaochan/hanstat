//! What the app shows and keeps while it runs: routes, dialogs, shortcuts.

use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    Home,
    Progress,
    Library,
    Book,
    Reader,
    /// The shelf, or the comic that is open.
    Comics,
    /// Flashcards.
    Review,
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
    Custom,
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

pub(super) fn layout_name(l: ReaderLayoutMode) -> &'static str {
    match l {
        ReaderLayoutMode::SinglePage => "Pages",
        ReaderLayoutMode::TwoPageSpread => "Spread",
        ReaderLayoutMode::ContinuousScroll => "Scroll",
        ReaderLayoutMode::Vertical => "Vertical",
        ReaderLayoutMode::VisualNovel => "VisualNovel",
    }
}

pub(super) fn layout_from_name(s: &str) -> Option<ReaderLayoutMode> {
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

/// Told by the job that gets an update, read by the window.
#[derive(Default)]
pub struct UpdateProgress {
    pub done: AtomicU64,
    pub total: AtomicU64,
    pub installing: AtomicBool,
}

impl UpdateProgress {
    pub fn set(&self, done: u64, total: u64) {
        self.done.store(done, Ordering::Relaxed);
        self.total.store(total, Ordering::Relaxed);
    }

    pub fn stage(&self) -> UpdateInstallStage {
        if self.installing.load(Ordering::Relaxed) {
            UpdateInstallStage::Installing
        } else {
            UpdateInstallStage::Downloading {
                done: self.done.load(Ordering::Relaxed),
                total: self.total.load(Ordering::Relaxed),
            }
        }
    }
}

pub fn format_update_tag(tag: &str) -> String {
    format!("v{}", tag.trim_start_matches('v'))
}

pub(super) fn update_notes_preview(notes: &str) -> String {
    let trimmed = notes.trim();
    let preview: String = trimmed.chars().take(600).collect();
    if preview.len() < trimmed.len() {
        format!("{preview}…")
    } else {
        preview
    }
}

pub(super) enum ReportState {
    Idle,
    Preparing,
    Ready(Arc<BookReportData>),
    Failed(String),
}

pub struct ReportDialog {
    pub(super) analysis: FullBookAnalysis,
    pub(super) title: String,
    pub theme: &'static str,
    pub personal: bool,
    pub(super) general_data: ReportState,
    pub(super) personal_data: ReportState,
    pub preview: Option<Arc<RenderImage>>,
    pub(super) cancel: Arc<std::sync::atomic::AtomicBool>,
}

impl ReportDialog {
    pub(super) fn state(&self) -> &ReportState {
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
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
    ReplaceFile,
    /// An EPUB made of pictures: as a comic or as a book?
    ComicEpub,
    ReadingDates,
    EditBook,
    DeleteBooksConfirm,
    DeleteFileConfirm,
    SetupWizard,
    SessionSummary,
    RemoveSessionConfirm,
    AnkiCardPreview,
    BookAudioDashboard,
    BookAnalysisOptions,
    ComicDetails,
    RemoveComics,
    /// Writes or changes a flashcard.
    CardEditor,
    CardImport,
    CardDeck,
    /// Per-part flashcard typography editor (fonts, weights, sizes, per-deck overrides).
    CardTypography,
    /// Choose cards for a custom study or practice round.
    ReviewChoose,
    /// Welcome back after a break.
    ReviewCatchUp,
    /// Chapter preparation: make cards for a chapter's unknown words.
    ReviewPrepare,
    #[cfg(feature = "lastingtales")]
    LastingTales,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ResizableModal {
    Active(ActiveModal),
    ControlGuide,
    ReviewControls,
    ReviewLeech,
    ReaderNoteEditor,
    ReaderDeleteConfirm,
    ReaderVnBacklog,
}

impl ResizableModal {
    pub const SETTINGS: Self = Self::Active(ActiveModal::Settings);
    pub const CARD_TYPOGRAPHY: Self = Self::Active(ActiveModal::CardTypography);
}

#[derive(Clone, Copy, Debug, Default)]
pub struct ModalResizeEdges {
    pub left: bool,
    pub right: bool,
    pub top: bool,
    pub bottom: bool,
    pub moving: bool,
}

impl ModalResizeEdges {
    pub fn cursor(self) -> gpui::CursorStyle {
        if self.moving {
            return gpui::CursorStyle::ClosedHand;
        }
        match (self.left || self.right, self.top || self.bottom) {
            (true, true) if (self.left && self.top) || (self.right && self.bottom) => {
                gpui::CursorStyle::ResizeUpLeftDownRight
            }
            (true, true) => gpui::CursorStyle::ResizeUpRightDownLeft,
            (true, false) => gpui::CursorStyle::ResizeLeftRight,
            (false, true) => gpui::CursorStyle::ResizeUpDown,
            (false, false) => gpui::CursorStyle::Arrow,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct ModalPlacement {
    /// User-resized logical width (before `ui_scale`), or `None` for modal default width.
    pub width: Option<f32>,
    /// User-resized logical height (before `ui_scale`), or `None` for modal default/auto height.
    pub height: Option<f32>,
    /// Logical `[left, top]` (before `ui_scale`), or `None` for centered.
    pub pos: Option<[f32; 2]>,
}

#[derive(Clone, Copy, Debug)]
pub struct ModalResizeDrag {
    pub modal: ResizableModal,
    pub edges: ModalResizeEdges,
    pub start_mouse: gpui::Point<gpui::Pixels>,
    /// Logical `[left, top, width, height]` (before `ui_scale`) at drag start.
    pub start_rect: [f32; 4],
    pub min_size: [f32; 2],
    pub moved: bool,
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
    pub picture: Option<crate::dict_popup::CardPicture>,
    /// The same, once it is made.
    pub picture_shown: Option<Arc<gpui::Image>>,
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
    pub session_ids: Vec<String>,
    pub book_id: String,
    pub book_title: String,
    pub lang: hanstat_reading_core::lang::Lang,
    pub is_past_session: bool,
    pub can_resume_reader: bool,
    pub start_unix: u64,
    pub end_unix: u64,
    pub segment_count: u32,
    pub totals: hanstat_stats::stats::SessionTotals,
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
pub struct RemoveSessionConfirm {
    pub session_ids: Vec<String>,
    pub book_title: String,
    pub lang: hanstat_reading_core::lang::Lang,
    pub date_label: String,
    pub duration_secs: f64,
    pub chars: u64,
    pub segment_count: u32,
    pub from_summary: bool,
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
    pub fallback_profiles: Vec<hanstat_media::audio::Speech>,
    pub chapters: Vec<AudiobookChapterChoice>,
    pub scanning: bool,
    pub scan: Option<hanstat_media::audio::AudiobookScanResult>,
    pub selected_voice_idx: usize,
    pub include_srt: bool,
    pub include_vtt: bool,
    pub exporting: bool,
    pub error: Option<String>,
}

impl AudiobookExportDialog {
    pub fn selected_voice(&self) -> Option<&hanstat_media::audio::AudiobookVoiceOption> {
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
    pub lang: Lang,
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
    Gongzicp,
    Myrics,
    SlowChinese,
    Duru,
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub(super) struct CataloguePrefs {
    pub(super) levels: HashSet<String>,
    pub(super) kind: Option<String>,
    pub(super) sort: DuSort,
    pub(super) hide_imported: bool,
    pub(super) include_notes: Option<bool>,
    pub(super) blank_lines: Option<bool>,
    pub(super) cp_include_notes: Option<bool>,
    pub(super) cp_blank_lines: Option<bool>,
    pub(super) my_blank_lines: Option<bool>,
    pub(super) duru_hide_imported: bool,
}

impl CataloguePrefs {
    pub(super) fn path() -> std::path::PathBuf {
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
    Review,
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
    Notes,
    Names,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AaTab {
    Presets,
    Layout,
    Text,
    Theme,
    Vn,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DictSettingsTab {
    Popup,
    Controls,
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
    /// Where in the paragraph the text the bytes below count in starts.
    pub text_start: usize,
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
    /// The source position in the chapter (see `place`).
    pub source: Option<u32>,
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
    /// The text is in the note card, not in the chapter.
    pub in_note: bool,
    pub para_idx: usize,
    pub text: String,
    pub context: Option<String>,
    pub saved_item_id: Option<String>,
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

/// The chapter number of lookups and selections in the note card.
pub const NOTE_CHAPTER: usize = usize::MAX;

#[derive(Clone)]
pub struct ReaderFootnote {
    /// The note as a chapter of its own, a paragraph for each line, in the script shown.
    pub view: std::sync::Arc<crate::store::ChapterView>,
    pub spine: usize,
    pub fragment: Option<String>,
    pub can_jump: bool,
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
        id: "review",
        group: "NAVIGATION & WORKSPACE",
        label: "Review",
        default_combo: "Ctrl+6",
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
    ShortcutSpec {
        id: "review-answer",
        group: "REVIEW",
        label: "Show the answer, then Good",
        default_combo: "Space",
    },
    ShortcutSpec {
        id: "review-again",
        group: "REVIEW",
        label: "Again",
        default_combo: "1",
    },
    ShortcutSpec {
        id: "review-hard",
        group: "REVIEW",
        label: "Hard, with four buttons",
        default_combo: "2",
    },
    ShortcutSpec {
        id: "review-good",
        group: "REVIEW",
        label: "Good, with four buttons",
        default_combo: "3",
    },
    ShortcutSpec {
        id: "review-easy",
        group: "REVIEW",
        label: "Easy, with four buttons",
        default_combo: "4",
    },
    ShortcutSpec {
        id: "review-undo",
        group: "REVIEW",
        label: "Undo",
        default_combo: "Ctrl+Z",
    },
    ShortcutSpec {
        id: "review-audio",
        group: "REVIEW",
        label: "Play the sound",
        default_combo: "R",
    },
    ShortcutSpec {
        id: "review-book",
        group: "REVIEW",
        label: "Open in the book",
        default_combo: "O",
    },
    ShortcutSpec {
        id: "review-edit",
        group: "REVIEW",
        label: "Edit the card",
        default_combo: "E",
    },
    ShortcutSpec {
        id: "review-pause",
        group: "REVIEW",
        label: "Pause the card",
        default_combo: "P",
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

pub(super) enum BatchJob {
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
pub(super) fn delete_scope(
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

pub(super) fn record_manual_book_addition(id: &str) {
    use hanstat::android_lan_core::tombstones::{LocalSyncTombstones, now_unix_ms};
    let _ = LocalSyncTombstones::update(|ts| ts.record_book_added_manual(id, now_unix_ms()));
}

pub(super) type ReaderPagesKey = (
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
    u64,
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
    pub(super) path: std::path::PathBuf,
    pub(super) incoming: IncomingBook,
    pub(super) extra: Vec<std::path::PathBuf>,
}

pub struct DuplicateBook {
    pub title: String,
    pub(super) old_id: String,
    pub(super) incoming: IncomingBook,
}

pub(super) enum IncomingBook {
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

pub(super) fn package_title(path: &std::path::Path, filename: &str) -> String {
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

pub(super) fn conflict_title(title: &str) -> String {
    title
        .trim()
        .trim_start_matches(['《', '「'])
        .trim_end_matches(['》', '」'])
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

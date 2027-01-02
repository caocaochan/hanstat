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
use crate::gongzicp_backend::{
    GongzicpDownloadOutcome, GongzicpNovelPreview, check_gongzicp_session,
    download_gongzicp_chapters, fetch_gongzicp_novel, open_gongzicp_signin_webview,
    parse_gongzicp_novel_id, sign_out_gongzicp,
};
use crate::icons::{FONT_UI, Icon, icon};
use crate::mascot::{
    CustomMascotLine, MascotOverlayView, achievement_cheer, add_custom_line_blocking,
    delete_custom_line, load_custom_lines, play_goal_met_voice,
};
use crate::motion;
use crate::myrics_backend::{
    MyricsDownloadOutcome, MyricsNovelPreview, check_myrics_session, download_myrics_chapters,
    fetch_myrics_novel, parse_myrics_novel_id, sign_in_myrics_cookie, sign_in_myrics_email,
    sign_out_myrics,
};
use crate::quote_export::{QuoteAspect, QuoteOptions, rgba_to_render_image, save_quote_card_png};
use crate::reader_state::{
    BookmarksStore, BottomBarConfig, ContentsTab, FuriganaMode, PageSlice, ReaderSessionTimer,
    SearchHit, WordHighlightMode, paginate_chapter_with_indent,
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
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

#[path = "app/books.rs"]
mod books;
#[path = "app/catalogues.rs"]
mod catalogues;
#[path = "app/chrome.rs"]
mod chrome;
#[path = "app/control_guide.rs"]
mod control_guide;
#[path = "app/data.rs"]
mod data;
#[path = "app/dictionaries.rs"]
mod dictionaries;
#[path = "app/edit_book.rs"]
pub mod edit_book;
#[path = "app/keys.rs"]
mod keys;
#[path = "app/library_ui.rs"]
mod library_ui;
#[path = "app/mascot_ui.rs"]
mod mascot_ui;
#[path = "app/open.rs"]
mod open;
#[path = "app/pages.rs"]
mod pages;
#[path = "app/popup.rs"]
mod popup;
#[path = "app/popup_anki.rs"]
mod popup_anki;
#[path = "app/popup_cards.rs"]
pub mod popup_cards;
#[path = "app/presets_ui.rs"]
mod presets_ui;
#[path = "app/reader_ui.rs"]
mod reader_ui;
#[path = "app/reminders.rs"]
pub mod reminders;
#[path = "app/replace_ui.rs"]
pub mod replace_ui;
#[path = "app/reports.rs"]
mod reports;
#[path = "app/session.rs"]
mod session;
#[path = "app/settings_ui.rs"]
mod settings_ui;
#[path = "app/setup.rs"]
mod setup;
#[path = "app/state.rs"]
mod state;
#[path = "app/sync_ui.rs"]
mod sync_ui;
#[path = "app/translate.rs"]
mod translate;
#[path = "app/tts.rs"]
mod tts;

pub use state::*;

pub struct AppToast {
    pub msg: String,
    pub until: Instant,
    pub reminder_kind: Option<hanstat_reading_core::reminders::Kind>,
    /// A new flashcard, which can be taken back.
    pub card: Option<popup_cards::AddedCard>,
    /// A changed book or comic, which can be changed back.
    pub edit: Option<edit_book::EditUndo>,
}

pub type PaintedModalBounds =
    std::rc::Rc<std::cell::Cell<Option<(ResizableModal, gpui::Bounds<gpui::Pixels>)>>>;

pub struct YeduApp {
    pub duplicate_book: Option<DuplicateBook>,
    pub replace_file: Option<replace_ui::ReplaceFile>,
    following_replacements: bool,
    pub comic_epub: Option<ComicEpub>,
    pub focus_handle: FocusHandle,
    pub store: YeduStore,
    pub dark_mode: bool,
    pub system_dark: bool,
    pub reduce_motion: bool,
    pub mascot_last_shuffle: Instant,
    pub local_date: jiff::civil::Date,
    pub home_scenery: Option<home::Scenery>,
    pub route: Route,
    pub progress: crate::views::progress::ProgressState,
    pub reader_return_route: Route,
    pub route_epoch: usize,
    pub open_menu: Option<OpenMenu>,
    pub active_modal: Option<ActiveModal>,
    guide: Option<control_guide::Guide>,
    pub modal_return: Option<ActiveModal>,
    pub modal_epoch: usize,
    pub modal_placements: std::collections::BTreeMap<ResizableModal, ModalPlacement>,
    pub modal_painted_bounds: PaintedModalBounds,
    pub modal_resize_drag: Option<ModalResizeDrag>,
    pub modal_scrim_down: bool,
    pub home_hovered_cover: Option<String>,
    pub home_cover_menu: Option<HomeCoverMenu>,
    pub stats_book_menu: Option<StatsBookMenu>,
    pub reset_book_confirm: Option<ResetBookConfirm>,
    pub reading_dates: Option<ReadingDates>,
    pub book_edit: Option<edit_book::BookEdit>,
    pub authors_loading: bool,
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
    pub reading_custom_from: Option<i32>,
    pub reading_custom_to: Option<i32>,
    pub reading_custom_from_input: Entity<TextInput>,
    pub reading_custom_to_input: Entity<TextInput>,
    pub reading_custom_error: Option<String>,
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
    pub kiwi_warming: bool,
    pub sudachi_warming: bool,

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
    pub comic_clock: hanstat_comics::sitting::Clock,
    pub reminder_clock: hanstat_reading_core::reminders::Clock,
    pub reminder_last_ms: Option<u64>,
    pub comics: crate::comics_tab::ComicsTab,
    pub review: crate::review_tab::ReviewTab,
    /// Pictures to take off the graphics card.
    pub comic_retired: Vec<Arc<gpui::RenderImage>>,
    /// A comic left the window in full screen.
    pub comic_full_screen: bool,
    /// Text recognition was asked for before it was downloaded.
    pub comic_waits: bool,
    pub web: crate::web_tab::WebTab,
    pub bili: crate::bilibili_tab::BiliTab,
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
    pub remove_session_confirm: Option<RemoveSessionConfirm>,
    pub book_sessions_expanded: bool,
    pub reader_pages_cache_key: Option<ReaderPagesKey>,
    pub reader_pages_cache: Arc<Vec<PageSlice>>,
    pub page_place: Option<crate::reader_state::PagePlace>,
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
    pub reader_footnote: Option<ReaderFootnote>,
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
    pub popup_ko_grammar: std::collections::HashMap<String, crate::dict_popup::KoreanGrammarCard>,
    pub popup_word_audio_stop: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    pub popup_word_audio_gen: u64,
    pub popup_word_audio_active: Option<(usize, usize)>,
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
    /// The popup whose nested ones are about to close, as the pointer is back on it.
    pub popup_child_hide: Option<usize>,
    pub popup_child_hide_seq: u64,
    pub lookup_key_close: crate::dict_popup::LookupKeyCloseTracker,
    pub popup_scan_seq: u64,
    pub popup_child_scan: crate::app::popup::ChildPopupScan,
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
    pub reader_presets: crate::presets::ReaderPresetsStore,
    pub reader_global_backup: Option<crate::presets::GlobalReaderBackup>,
    /// `(book_id, preset_id)` when the currently open book is rendering from a bound preset.
    pub active_book_preset: Option<(String, String)>,
    pub preset_editor: Option<crate::presets::PresetEditorDraft>,
    pub preset_name_input: Entity<TextInput>,
    /// `true` = filter Presets list to presets tagged `Desktop` or untagged (`All devices`).
    pub preset_filter_desktop: bool,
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
    pub review_storage: crate::review_tab::ReviewStorageState,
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
    pub notes: crate::views::notes::NotesPage,
    pub vocab_page: VocabPage,
    pub vocab_lang: Lang,
    pub vocab_lang_menu_open: bool,
    pub vocab_zh_curriculum: ZhCurriculum,
    pub vocab_clear_armed: bool,
    pub names_clear_armed: bool,
    pub vocab_ui: crate::views::vocab_modal::VocabModalState,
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
    pub clear_synced_armed: bool,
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
    /// The patch of `pending_update` is being downloaded, unasked.
    pub update_preparing: bool,
    /// …and has been: only the swap is left.
    pub update_ready: bool,
    pub update_progress: Arc<UpdateProgress>,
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
    /// How many review media files are here, and their size.
    pub sync_review_media: Option<(usize, u64)>,
    pub lan_server: Option<LanSyncServer>,
    pub lan_error: Option<String>,
    /// Whether phones get through Windows Firewall; see [`Self::check_firewall`].
    pub firewall: crate::firewall::Firewall,
    pub firewall_busy: bool,
    /// Windows is asking the user whether 夜读 may change the firewall.
    pub firewall_asking: bool,
    /// Why the button to let them through did not work.
    pub firewall_error: Option<String>,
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
    pub left_places: Vec<hanstat_sync::lan::LeftPlace>,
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
    /// The author's blank lines, in the book shown now.
    pub jj_blank_lines: bool,
    /// The user's last choice of them, for books not yet in the Library.
    pub jj_blank_lines_new: bool,
    pub jj_loading: bool,
    pub jj_signed_in: bool,
    pub jj_session_checked: bool,
    pub jj_checking_session: bool,
    pub jj_signing_in: bool,
    pub jj_downloading: bool,
    pub jj_download_progress: Option<(usize, usize, String)>,
    pub jj_download_stop: Arc<std::sync::atomic::AtomicBool>,
    pub jj_status_message: Option<(String, bool)>,
    pub cp_input: Entity<TextInput>,
    pub cp_novel: Option<GongzicpNovelPreview>,
    pub cp_selected_chapters: HashSet<u64>,
    pub cp_include_notes: bool,
    pub cp_blank_lines: bool,
    pub cp_blank_lines_new: bool,
    pub cp_loading: bool,
    pub cp_signed_in: bool,
    pub cp_nickname: String,
    pub cp_session_checked: bool,
    pub cp_checking_session: bool,
    pub cp_signing_in: bool,
    pub cp_downloading: bool,
    pub cp_download_progress: Option<(usize, usize, String)>,
    pub cp_download_stop: Arc<std::sync::atomic::AtomicBool>,
    pub cp_status_message: Option<(String, bool)>,
    pub my_input: Entity<TextInput>,
    pub my_email_input: Entity<TextInput>,
    pub my_password_input: Entity<TextInput>,
    pub my_cookie_input: Entity<TextInput>,
    pub my_show_signin: bool,
    pub my_cookie_open: bool,
    pub my_novel: Option<MyricsNovelPreview>,
    pub my_selected_chapters: HashSet<u64>,
    pub my_blank_lines: bool,
    pub my_blank_lines_new: bool,
    pub my_loading: bool,
    pub my_loading_page: Option<(u32, u32)>,
    pub my_signed_in: bool,
    pub my_email: String,
    pub my_session_checked: bool,
    pub my_checking_session: bool,
    pub my_signing_in: bool,
    pub my_downloading: bool,
    pub my_download_progress: Option<(usize, usize, String)>,
    pub my_download_stop: Arc<std::sync::atomic::AtomicBool>,
    pub my_status_message: Option<(String, bool)>,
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
    pub toast: Option<AppToast>,
}

impl YeduApp {
    pub fn new(initial_route: Route, cx: &mut Context<Self>) -> Self {
        let focus_handle = cx.focus_handle();
        let is_fresh_install = hanstat::settings::Settings::is_fresh_install();
        let mut store = YeduStore::load();
        let existing_langs = store.book_langs();
        let mut init_settings_dirty = false;
        if !is_fresh_install && !store.settings.first_run_completed {
            // Existing profile created before the Setup Wizard existed: never interrupt,
            // and pre-seed prompted languages so only genuinely new languages prompt later.
            store.settings.first_run_completed = true;
            store
                .settings
                .mark_languages_prompted(existing_langs.iter().copied());
            init_settings_dirty = true;
        }
        // Older profiles that have not set studied_languages yet: seed from existing library books.
        let studied_sync_ts =
            crate::sync_backend::SettingsSyncTimestamps::load().get("studied_languages");
        if store
            .settings
            .seed_studied_languages_from_library(&existing_langs, studied_sync_ts)
        {
            init_settings_dirty = true;
        }
        let default_lang = store.settings.default_visible_language(&existing_langs);
        let init_visible_langs = store.settings.visible_languages(&existing_langs);
        let mut library_lang = store.settings.library_lang();
        if !init_visible_langs.contains(&library_lang) {
            library_lang = default_lang;
            store.settings.set_library_lang(library_lang);
            init_settings_dirty = true;
        }
        if init_settings_dirty {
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
                Some(Icon::Folder),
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
            TextInput::new(
                "Search or add (comma or newline separated)…",
                Some(Icon::Find),
                cx,
            )
            .on_change(move |_, _, cx| {
                let _ = parent_for_add_word_change.update(cx, |_, cx| cx.notify());
            })
            .on_submit(move |val, _, cx| {
                let terms = crate::views::vocab_modal::parse_batch_terms(val);
                if terms.is_empty() {
                    return;
                }
                let added = parent_for_add_word_submit
                    .update(cx, |app, cx| match app.vocab_page {
                        VocabPage::Manual => {
                            let unknown = app.vocab_ui.manual_tab
                                == crate::views::vocab_modal::ManualSubTab::Unknown;
                            app.add_vocab_manual_words_batch(&terms, app.vocab_lang, unknown, cx)
                                > 0
                        }
                        VocabPage::Names => {
                            app.add_vocab_names_batch(&terms, app.vocab_lang, cx) > 0
                        }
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
        let init_aa_fs = format!(
            "{:.0}",
            hanstat_sync::lan::clamp_text_size(reader_prefs.size)
        );
        let aa_font_size_input = cx.new(|cx| {
            let mut t = TextInput::new("22", None, cx).on_change(move |v, _, cx| {
                if let Ok(fs) = v.trim().parse::<f32>()
                    && hanstat_sync::lan::clamp_text_size(fs) == fs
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
        let reader_presets = crate::presets::ReaderPresetsStore::load();
        let reader_theme_id =
            resolve_saved_reader_theme_id(&reader_prefs.theme, &custom_themes, dark_mode);
        let reader_layout = match reader_prefs.extra.get("view_mode").and_then(|v| v.as_str()) {
            Some("Scroll" | "scroll") => ReaderLayoutMode::ContinuousScroll,
            Some("VisualNovel" | "visual_novel") => ReaderLayoutMode::VisualNovel,
            _ if reader_prefs.vertical => ReaderLayoutMode::Vertical,
            _ if reader_prefs.spread => ReaderLayoutMode::TwoPageSpread,
            _ => ReaderLayoutMode::SinglePage,
        };
        let reader_font_size = hanstat_sync::lan::clamp_text_size(reader_prefs.size);
        let reader_line_height = reader_prefs.line_spacing.clamp(1.2, 2.6);
        let reader_word_highlights = resolve_saved_word_highlights(&reader_prefs.extra);
        let bottom_bar = reader_prefs.bottom_bar;
        let user_names: HashSet<String> = hanstat::load_user_dict().0.into_iter().collect();

        let initial_route = match initial_route {
            Route::Comics if !store.settings.comics => Route::Home,
            Route::Review if !store.settings.review => Route::Home,
            route => route,
        };
        let comics = crate::comics_tab::ComicsTab::new(&store.settings.comics_sort, cx);
        let web = crate::web_tab::WebTab::new(
            crate::web_tab::Section::from_tag(&store.settings.comics_section),
            cx,
        );
        let parent_for_lib = cx.entity().downgrade();
        let lib_search = cx.new(|cx| {
            TextInput::new("Filter books by title…", Some(Icon::Find), cx).on_change(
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
            TextInput::new("Search all known words…", Some(Icon::Find), cx).on_change(
                move |_, _, cx| {
                    let _ = parent_for_vall.update(cx, |_, cx| cx.notify());
                },
            )
        });
        let parent_for_vlrn = cx.entity().downgrade();
        let vocab_learned_search_input = cx.new(|cx| {
            TextInput::new("Filter learned words…", Some(Icon::Find), cx).on_change(
                move |_, _, cx| {
                    let _ = parent_for_vlrn.update(cx, |_, cx| cx.notify());
                },
            )
        });
        let parent_for_vlk = cx.entity().downgrade();
        let vocab_looked_search_input = cx.new(|cx| {
            TextInput::new("Filter looked-up words…", Some(Icon::Find), cx).on_change(
                move |_, _, cx| {
                    let _ = parent_for_vlk.update(cx, |_, cx| cx.notify());
                },
            )
        });
        let parent_for_words = cx.entity().downgrade();
        let book_word_search = cx.new(|cx| {
            TextInput::new("Filter words…", Some(Icon::Find), cx).on_change(move |_, _, cx| {
                let _ = parent_for_words.update(cx, |_, cx| cx.notify());
            })
        });
        let parent_for_chars = cx.entity().downgrade();
        let book_char_search = cx.new(|cx| {
            TextInput::new("Filter characters…", Some(Icon::Find), cx).on_change(move |_, _, cx| {
                let _ = parent_for_chars.update(cx, |_, cx| cx.notify());
            })
        });
        let parent_for_sug = cx.entity().downgrade();
        let book_sug_search = cx.new(|cx| {
            TextInput::new("Filter suggested names…", Some(Icon::Find), cx).on_change(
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
            TextInput::new("Filter decks…", Some(Icon::Find), cx).on_change(move |_, _, cx| {
                let _ = parent_for_anki_decks.update(cx, |_, cx| cx.notify());
            })
        });
        let parent_for_anki_models = cx.entity().downgrade();
        let anki_model_search = cx.new(|cx| {
            TextInput::new("Filter note types…", Some(Icon::Find), cx).on_change(move |_, _, cx| {
                let _ = parent_for_anki_models.update(cx, |_, cx| cx.notify());
            })
        });
        let parent_for_reader_search = cx.entity().downgrade();
        let reader_search_input = cx.new(|cx| {
            TextInput::new("Search in book…", Some(Icon::Find), cx).on_change(move |q, _, cx| {
                let query = q.to_owned();
                let _ = parent_for_reader_search.update(cx, |app, cx| {
                    app.schedule_reader_search(query, cx);
                });
            })
        });
        let parent_for_saved_search = cx.entity().downgrade();
        let reader_saved_search_input = cx.new(|cx| {
            TextInput::new("Filter saved items…", Some(Icon::Find), cx).on_change(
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
            TextInput::new("Paste JJWXC novel URL or ID…", Some(Icon::Find), cx).on_change(
                move |_, _, cx| {
                    let _ = parent_for_jj.update(cx, |_, cx| cx.notify());
                },
            )
        });
        let parent_for_cp = cx.entity().downgrade();
        let cp_input = cx.new(|cx| {
            TextInput::new("Paste Gongzicp novel URL or CP ID…", Some(Icon::Find), cx).on_change(
                move |_, _, cx| {
                    let _ = parent_for_cp.update(cx, |_, cx| cx.notify());
                },
            )
        });
        let parent_for_my = cx.entity().downgrade();
        let my_input = cx.new(|cx| {
            TextInput::new("Paste Myrics novel URL or ID…", Some(Icon::Find), cx).on_change(
                move |_, _, cx| {
                    let _ = parent_for_my.update(cx, |_, cx| cx.notify());
                },
            )
        });
        let my_email_input = cx.new(|cx| TextInput::new("Myrics email…", None, cx));
        let my_password_input = cx.new(|cx| TextInput::new("Password…", None, cx));
        let my_cookie_input = cx.new(|cx| TextInput::new("Or paste sessionid cookie…", None, cx));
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
                TextInput::new(label, Some(Icon::Find), cx).on_change(move |_, _, cx| {
                    let _ = parent.update(cx, |_, cx| cx.notify());
                })
            })
        };
        let slow_search = search_field("Search episodes or categories…");
        let duru_search = search_field("Search titles or credits…");
        let parent_for_du_search = cx.entity().downgrade();
        let du_search_input = cx.new(|cx| {
            TextInput::new("Filter DuChinese titles…", Some(Icon::Find), cx).on_change(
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
                app.ensure_card_typography_loaded();
                for name in app.review.typography.all_custom_families() {
                    let _ = crate::fonts::ensure_reader_font_loaded(&mut fams, &name, cx);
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
        let parent_for_preset_submit = cx.entity().downgrade();
        let preset_name_input = cx.new(|cx| {
            TextInput::new("Preset name (e.g. Night Novel)…", None, cx).on_submit(
                move |_, _, cx| {
                    let _ = parent_for_preset_submit.update(cx, |app, cx| {
                        app.commit_preset_editor(cx);
                    });
                },
            )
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
        let init_tts_slot = crate::tts_engine::VoiceLangSlot::from_lang(default_lang);
        cx.spawn(async move |this, cx| {
            let (tts_cfg, bookmarks, saved_words) = cx
                .background_executor()
                .spawn(async move {
                    (
                        crate::tts_engine::TtsConfig::load_for_slot(init_tts_slot),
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
                let comes_out = app.mascot_view.read(cx).state.comes_out();
                let in_settings = app.active_modal == Some(ActiveModal::Settings);
                let visible = app.store.settings.mascot
                    && (in_settings
                        || !app.is_reading()
                        || app.store.settings.mascot_in_reader
                        || comes_out);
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
                        // Auto-resume Read Aloud after goal celebration or spoken reminder finishes.
                        if let Some(resume_at) = app.goal_sound_resume_at
                            && Instant::now() >= resume_at
                        {
                            app.goal_sound_resume_at = None;
                            app.tts.set_goal_sound_pause(false);
                            changed = true;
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
                                            && let Some(bi) = ch.block_of_para(tts_idx)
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
                        // The user may be answering Windows' own question, or
                        // changing its settings.
                        if is_second
                            && app.active_modal == Some(ActiveModal::Sync)
                            && app.sync_tab == SyncTab::AndroidLan
                        {
                            app.check_firewall(cx);
                        }
                        if is_second {
                            let date = hanstat::reading_stats::local_now().date();
                            if date != app.local_date {
                                app.local_date = date;
                                changed = true;
                            }
                            app.maybe_auto_sync_dropbox(cx);
                            changed |= app.tick_comic_clock() && app.comic_menu_open();
                            let mut reader_counted = false;
                            let mut reader_taken_back_ms = 0u64;
                            if app.route == Route::Reader {
                                for sentence in app.tts.drain_completed_sentences() {
                                    app.record_audio(sentence);
                                }
                                if app.reader_layout == ReaderLayoutMode::ContinuousScroll {
                                    app.sync_continuous_scroll_chars(false);
                                }
                                let menus = app.guide.is_some()
                                    || app.active_modal.is_some()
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
                                        // A read mark has its own dates.
                                        if app.store.known.read_book(&b.id).is_none()
                                            && app.store.books.iter().any(|row| row.id == b.id)
                                            && rs::start_with_tracking(&b.id)
                                        {
                                            let _ = rs::save();
                                        }
                                    }
                                }
                                app.reader_timer.tick(
                                    menus,
                                    app.reader_peek_return.is_some(),
                                    app.reader_tts_playing,
                                    idle_mins,
                                );
                                reader_counted = app.reader_timer.last_counted;
                                reader_taken_back_ms = app.reader_timer.last_taken_back_ms;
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
                            if app.tick_break_reminders(reader_counted, reader_taken_back_ms, cx) {
                                changed = true;
                            }
                            if app.poll_style_rater(cx) {
                                changed = true;
                            }
                            if app.check_goal_celebration(cx) {
                                changed = true;
                            }
                            if crate::reader_state::take_kiwi_warm_request() {
                                app.prewarm_lang_analyzer(Lang::Ko, cx);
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
                                .is_some_and(|t| Instant::now() >= t.until)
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

        // Pre-warm Jieba off the UI thread so the first Chinese hover/page
        // never stalls. Heavy morphological models (Kiwi, Sudachi) are warmed
        // lazily when a Korean or Japanese book is opened.
        cx.background_executor()
            .spawn(async {
                crate::reader_state::prewarm_reader_jieba();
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

        let reading_custom_from_input = cx.new(|cx| TextInput::new("YYYY-MM-DD", None, cx));
        let reading_custom_to_input = cx.new(|cx| TextInput::new("YYYY-MM-DD", None, cx));

        let mut app = Self {
            focus_handle,
            store,
            dark_mode,
            system_dark: dark_mode,
            reduce_motion: init_reduce_motion,
            mascot_last_shuffle: Instant::now(),
            local_date: hanstat::reading_stats::local_now().date(),
            home_scenery: None,
            route: initial_route,
            progress: crate::views::progress::ProgressState::new(library_lang, cx),
            reader_return_route: Route::Home,
            route_epoch: 1,
            open_menu: None,
            active_modal: None,
            guide: None,
            modal_return: None,
            modal_epoch: 1,
            modal_placements: std::collections::BTreeMap::new(),
            modal_painted_bounds: std::rc::Rc::new(std::cell::Cell::new(None)),
            modal_resize_drag: None,
            modal_scrim_down: false,
            home_hovered_cover: None,
            home_cover_menu: None,
            stats_book_menu: None,
            reset_book_confirm: None,
            duplicate_book: None,
            replace_file: None,
            following_replacements: false,
            comic_epub: None,
            reading_dates: None,
            book_edit: None,
            authors_loading: false,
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
            reading_custom_from: None,
            reading_custom_to: None,
            reading_custom_from_input,
            reading_custom_to_input,
            reading_custom_error: None,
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
            kiwi_warming: false,
            sudachi_warming: false,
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
            comic_clock: Default::default(),
            reminder_clock: hanstat_reading_core::reminders::Clock::new(
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_nanos() as u64)
                    .unwrap_or(1),
            ),
            reminder_last_ms: None,
            comics,
            review: Default::default(),
            comic_retired: Vec::new(),
            comic_full_screen: false,
            comic_waits: false,
            web,
            bili: crate::bilibili_tab::BiliTab::new(cx),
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
            remove_session_confirm: None,
            book_sessions_expanded: false,
            reader_pages_cache_key: None,
            reader_pages_cache: Arc::new(Vec::new()),
            page_place: None,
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
            reader_footnote: None,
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
            popup_ko_grammar: std::collections::HashMap::new(),
            popup_word_audio_stop: None,
            popup_word_audio_gen: 0,
            popup_word_audio_active: None,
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
            popup_child_hide: None,
            popup_child_hide_seq: 0,
            lookup_key_close: crate::dict_popup::LookupKeyCloseTracker::default(),
            popup_scan_seq: 0,
            popup_child_scan: crate::app::popup::ChildPopupScan::default(),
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
            anki_card_lang: default_lang,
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
            reader_presets,
            reader_global_backup: None,
            active_book_preset: None,
            preset_editor: None,
            preset_name_input,
            preset_filter_desktop: false,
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
            review_storage: crate::review_tab::ReviewStorageState::default(),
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
            notes: crate::views::notes::NotesPage::new(cx),
            vocab_page: VocabPage::Overview,
            vocab_lang: library_lang,
            vocab_lang_menu_open: false,
            vocab_zh_curriculum: ZhCurriculum::Hsk3_2025,
            vocab_clear_armed: false,
            names_clear_armed: false,
            vocab_ui: crate::views::vocab_modal::VocabModalState::default(),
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
            clear_synced_armed: false,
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
            vd_lang: default_lang,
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
            update_preparing: false,
            update_ready: false,
            update_progress: Arc::default(),
            whats_new_since: None,
            capturing_shortcut: None,
            style_rater: None,
            style_rater_status: None,
            style_recompute_at: Instant::now() - Duration::from_secs(10),
            reader_prefs,
            sync_tab: SyncTab::AndroidLan,
            sync_open: Default::default(),
            sync_dictionaries: None,
            sync_review_media: None,
            lan_server: None,
            lan_error: None,
            firewall: Default::default(),
            firewall_busy: false,
            firewall_asking: false,
            firewall_error: None,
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
            left_places: crate::sync_backend::left_places().0,
            catalogue_tab: if init_visible_langs.contains(&Lang::Zh) {
                if du_enabled {
                    CatalogueTab::DuChinese
                } else {
                    CatalogueTab::Jjwxc
                }
            } else if init_visible_langs.contains(&Lang::Ko) {
                CatalogueTab::Duru
            } else if du_enabled {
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
            jj_blank_lines: catalogue.blank_lines.unwrap_or(true),
            jj_blank_lines_new: catalogue.blank_lines.unwrap_or(true),
            jj_loading: false,
            jj_signed_in: false,
            jj_session_checked: false,
            jj_checking_session: false,
            jj_signing_in: false,
            jj_downloading: false,
            jj_download_progress: None,
            jj_download_stop: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            jj_status_message: None,
            cp_input,
            cp_novel: None,
            cp_selected_chapters: HashSet::new(),
            cp_include_notes: catalogue.cp_include_notes.unwrap_or(true),
            cp_blank_lines: catalogue.cp_blank_lines.unwrap_or(true),
            cp_blank_lines_new: catalogue.cp_blank_lines.unwrap_or(true),
            cp_loading: false,
            cp_signed_in: false,
            cp_nickname: String::new(),
            cp_session_checked: false,
            cp_checking_session: false,
            cp_signing_in: false,
            cp_downloading: false,
            cp_download_progress: None,
            cp_download_stop: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            cp_status_message: None,
            my_input,
            my_email_input,
            my_password_input,
            my_cookie_input,
            my_show_signin: false,
            my_cookie_open: false,
            my_novel: None,
            my_selected_chapters: HashSet::new(),
            my_blank_lines: catalogue.my_blank_lines.unwrap_or(true),
            my_blank_lines_new: catalogue.my_blank_lines.unwrap_or(true),
            my_loading: false,
            my_loading_page: None,
            my_signed_in: false,
            my_email: String::new(),
            my_session_checked: false,
            my_checking_session: false,
            my_signing_in: false,
            my_downloading: false,
            my_download_progress: None,
            my_download_stop: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            my_status_message: None,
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
        // A restart is not a rule edit. Preserve the words selected at mark time.
        app.trigger_read_rule_reconcile(false, 0, false, cx);
        app.startup_updates_and_whats_new(cx);
        app.init_lan_sync_async(cx);
        app.open_review(cx);
        if is_fresh_install && !app.store.settings.first_run_completed {
            app.open_setup_wizard(crate::views::wizard::WizardMode::FirstRun, cx);
        }
        app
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
            cx.observe_window_activation(window, |app, w, cx| {
                app.history_foreground = Some(w.is_window_active());
                if w.is_window_active() {
                    app.web_activated();
                    if let Some(panel) = app.cover_panel() {
                        panel.update(cx, |p, cx| p.look_at_clipboard(cx));
                    }
                }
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
        self.web.above.borrow_mut().clear();
        if self.comic_shown().is_none()
            && !self.studying()
            && std::mem::take(&mut self.comic_full_screen)
            && window.is_fullscreen()
        {
            window.toggle_fullscreen();
        }
        if let Some(panel) = self.cover_panel() {
            let old = panel.update(cx, |p, _| std::mem::take(&mut p.retired));
            self.comic_retired.extend(old);
        }
        for image in self.comic_retired.drain(..) {
            let _ = window.drop_image(image);
        }
        let on_web = self.web_shown().is_some();
        let in_reader = self.fills_window();
        self.reader_hover_targets.clear_reader();
        if std::mem::take(&mut self.review.wants_keys) {
            self.focus_handle.focus(window);
        }
        let reader_has_text_input = self.guide.is_some()
            || self.active_modal.is_some()
            || self.comic.as_ref().is_some_and(|c| c.editing.is_some())
            || self.review_typing(cx)
            || self.reader_search_open
            || self.reader_aa_open
            || self
                .popup_children
                .last()
                .or(self.active_lookup.as_ref())
                .is_some_and(|l| l.groups.iter().any(|g| g.unlisted));
        if in_reader && !on_web && !reader_has_text_input && !self.focus_handle.is_focused(window) {
            self.focus_handle.focus(window);
        }

        if self.route != Route::Home || self.season().is_none() {
            self.home_scenery = None;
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
            Route::Comics if self.web.section == crate::web_tab::Section::Bilibili => {
                crate::views::bilibili::render(self, window, cx).into_any_element()
            }
            Route::Comics if self.web.section == crate::web_tab::Section::Web => {
                crate::views::web::render_web(self, window, cx).into_any_element()
            }
            Route::Comics => {
                crate::views::comics::render_comics(self, window, cx).into_any_element()
            }
            Route::Review if self.studying() => {
                crate::views::review::study::render(self, window, cx).into_any_element()
            }
            Route::Review if self.review.study.is_some() => {
                crate::views::review::study::finished(self, window, cx).into_any_element()
            }
            Route::Review => {
                crate::views::review::today::render(self, window, cx).into_any_element()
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
                this.update_modal_resize(ev, win, cx);
                this.drag_cover(ev, cx);
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _, cx| {
                    this.finish_mascot_drag(cx);
                    this.finish_lib_col_resize(cx);
                    this.finish_modal_resize(cx);
                    this.end_cover_drag(cx);
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _, cx| {
                    this.finish_mascot_drag(cx);
                    this.finish_lib_col_resize(cx);
                    this.finish_modal_resize(cx);
                    this.end_cover_drag(cx);
                }),
            )
            .when(self.lib_col_resize_drag.is_some(), |d| {
                d.cursor(CursorStyle::ResizeLeftRight)
            })
            .when_some(self.modal_resize_drag, |d, drag| {
                d.cursor(drag.edges.cursor())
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
            // A website is under the window, and seen where nothing is painted.
            .when(!on_web, |d| d.bg(th.mantle))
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

        if !in_reader && !on_web {
            shell = shell.child(self.render_status_bar(cx));
        }

        // Over a website and Bilibili's lists, but under windows like the card preview.
        let popup = ((on_web || self.bili_text_shown()) && self.active_lookup.is_some())
            .then(|| self.dict_popup_view.clone());
        let mascot_above_settings = self.active_modal == Some(ActiveModal::Settings)
            && self.settings_page == SettingsPage::Appearance;
        // Review's own pages show the mascot themselves.
        let mascot_there = self.route == Route::Review && !in_reader;
        let mascot_el = if self.active_modal.is_none() && !mascot_there || mascot_above_settings {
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
            if let Some(popup) = popup {
                shell = shell.child(popup);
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
            if let Some(popup) = popup {
                shell = shell.child(popup);
            }
            if let Some(modal) = modals::render_modal_overlay(self, window, cx) {
                shell = shell.child(modal);
            }
        }

        if let Some(panel) = crate::views::review::plus::panel(self, window, cx) {
            shell = shell.child(panel);
        }

        if self.review.controls_open {
            shell = shell.child(crate::views::review::controls::render(
                self, &th, window, cx,
            ));
        }

        if self.web.page.is_some() {
            shell = shell.child(crate::views::web::place_page(cx));
        }

        if let Some(notifs) = self.render_floating_notifications(in_reader, window, cx) {
            shell = shell.child(notifs);
        }

        if let Some(guide) = &self.guide {
            shell = shell.child(guide.render(self, window, cx));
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
            blank_lines: Some(false),
            cp_include_notes: Some(true),
            cp_blank_lines: Some(false),
            my_blank_lines: Some(false),
            duru_hide_imported: true,
        };
        let saved: super::CataloguePrefs =
            serde_json::from_slice(&serde_json::to_vec(&prefs).unwrap()).unwrap();
        assert_eq!(saved.levels, prefs.levels);
        assert_eq!(saved.sort, prefs.sort);
        assert_eq!(saved.kind, prefs.kind);
        assert_eq!(saved.include_notes, Some(false));
        assert_eq!(saved.blank_lines, Some(false));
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
                // Keys for cards count only while a card is shown.
                combos.insert((
                    spec.group == "REVIEW",
                    spec.default_combo.to_ascii_lowercase()
                )),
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

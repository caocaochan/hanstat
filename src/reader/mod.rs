//! The EPUB reader: a paginated view of a Chinese book with its own layout,
//! styles and images, on a page in the colour theme chosen (`theme.rs`).
//!
//! Chapters are parsed and styled on a background thread (the open one
//! first); the open chapter is laid out on the UI thread when it is shown,
//! with the fonts chosen in the reader, and drawn page by page.

mod anki;
mod app_dict;
mod css;
mod dicts_ui;
pub(crate) mod epub;
pub(crate) mod fonts;
mod goal_sound;
mod mascot_lines;
pub(crate) use crate::icons;
mod images;
mod layout;
#[cfg(test)]
mod markup;
mod pinyin;
mod popup;
mod preferences;
#[cfg(test)]
mod preview;
mod quote;
mod render;
mod screen_lookup;
mod scroll;
mod search;
mod stats_ui;
mod style;
mod theme;
mod tracker;
mod translate;
mod tree;
pub(crate) use preferences::Preferences;
mod tts;
mod vn;
pub(crate) mod word_info;
mod words;
pub(crate) use app_dict::AppDict;
pub(crate) use stats_ui::mins as stats_mins;
pub(crate) use tts::audiobook::hbook;
pub(crate) use tts::audiobook::{Action as AudiobookAction, Audiobook};
pub(crate) use tts::local::shutdown as shutdown_tts;
pub(crate) use tts::local::unload as unload_tts;

pub(crate) fn recording_duration_ms(mp3: &[u8]) -> Result<usize, String> {
    let (samples, rate) = tts::audio::decode_mp3(mp3.to_vec())?;
    if samples.is_empty() || rate == 0 {
        return Err("The MP3 has no playable audio".into());
    }
    Ok(((samples.len() as u64 * 1000) / u64::from(rate)).max(1) as usize)
}

use eframe::egui::{self, Color32, Key, Pos2, Rect, RichText, Vec2, pos2, vec2};
use epub::Epub;
use layout::{ChapterLayout, Item, Params};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

#[cfg(test)]
pub(crate) use goal_sound::decode_clip;
pub(crate) use goal_sound::{Voice, clip_secs, say_clip};
pub(crate) use mascot_lines::{MascotLine, MascotLines, load as load_mascot_lines, say_file};
#[cfg(test)]
use popup::DictionarySession;
pub(crate) use words::Setup as WordSetup;

/// Today's goal was met in the reader: what the mascot says.
pub(crate) struct GoalCheer {
    /// What the sound says (also when it is off).
    pub(crate) text: String,
    /// How long it takes to say.
    pub(crate) secs: f64,
    /// The sound playing, if it is on.
    pub(crate) voice: Option<Arc<Voice>>,
}

/// The reader theme's bar, secondary text, interface text and accent, for
/// what the mascot says over the pages.
pub(crate) fn mascot_colors(ctx: &egui::Context) -> [Color32; 4] {
    let th = theme::get(ctx);
    [th.bar, th.subtle, th.text, th.accent]
}

/// Whether the reader's pages are dark.
pub(crate) fn dark_pages(ctx: &egui::Context) -> bool {
    theme::get(ctx).dark
}

use style::LineStyle;
use tree::Chapter;

use theme::Theme;

/// Wheel movement that turns a page, in points (one notch of a mouse wheel).
const WHEEL_PAGE: f32 = 60.0;
/// A wheel pause this long (seconds) starts the count toward a page turn again.
const WHEEL_PAUSE: f64 = 0.4;

/// Characters of text in the EPUB file `path` as the reader counts them:
/// what its places' offsets are counted in (the reading path turns a place
/// into a share of the file with it).
/// Whether the reader opens books of this Library format: EPUBs, and plain
/// text as chapter pages ([`Epub::from_text`]).
pub(crate) fn opens(format: &str) -> bool {
    matches!(format, "EPUB" | "TXT")
}

pub(crate) fn chapter_text_len(epub: &Epub, path: &str) -> usize {
    tree::build(epub, path, &mut tree::SheetCache::default()).text_len
}

/// Text lengths of every chapter in `epub`, sharing one [`tree::SheetCache`].
pub(crate) fn chapter_text_lens(epub: &Epub) -> Vec<usize> {
    let mut sheets = tree::SheetCache::default();
    epub.spine
        .iter()
        .map(|href| tree::build(epub, href, &mut sheets).text_len)
        .collect()
}

fn group_digits(n: usize) -> String {
    crate::fmt_int(n as u64)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Position {
    spine: usize,
    offset: usize,
}

/// Which items are shown in the reader's bottom bar / margin.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct BottomBarSettings {
    /// Page / slide number (e.g. `3 / 12`).
    pub(super) page_number: bool,
    /// Session reading time (and paused/listening state).
    pub(super) session_time: bool,
    /// Session Chinese characters read.
    pub(super) session_chars: bool,
    /// Session reading speed (`300/min`).
    pub(super) session_speed: bool,
    /// Estimated time left in the current chapter.
    pub(super) chapter_time_left: bool,
    /// Estimated time left in the book.
    pub(super) book_time_left: bool,
    /// Character position at the end of this page and total characters in the chapter.
    pub(super) chapter_chars: bool,
    /// Character position at the end of this page and total characters in the book.
    pub(super) book_chars: bool,
    /// Percentage of the chapter read through the end of this page.
    pub(super) chapter_percent: bool,
    /// Percentage of the book read through the end of this page.
    pub(super) book_percent: bool,
    /// Daily reading goal hairline along the foot of the pages.
    pub(super) goal_bar: bool,
}

impl Default for BottomBarSettings {
    fn default() -> Self {
        BottomBarSettings {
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

impl BottomBarSettings {
    /// Any item of the stats line (all but the page number).
    pub(super) fn any_stats(&self) -> bool {
        self.session_time
            || self.session_chars
            || self.session_speed
            || self.chapter_time_left
            || self.book_time_left
            || self.chapter_chars
            || self.book_chars
            || self.chapter_percent
            || self.book_percent
            || self.goal_bar
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Settings {
    /// Chosen families; `None`: the default for the book's script.
    serif: Option<String>,
    sans: Option<String>,
    /// Kai (楷) face, for the book's kai and fangsong text and Chinese in
    /// italics; `None`: the default.
    kai: Option<String>,
    /// Korean books' families, apart from the Chinese ones; `None`: the
    /// default ([`fonts::default_korean`]).
    ko_serif: Option<String>,
    ko_sans: Option<String>,
    /// Where Korean lines may break: between syllables or at spaces.
    ko_breaks: layout::KoBreaks,
    ko_indent: layout::KoIndent,
    /// Text whose style names no family is set in sans-serif.
    sans_default: bool,
    /// Normal body weight, remembered independently for each chosen family.
    body_weights: std::collections::BTreeMap<String, u16>,
    /// Text size in points.
    size: f32,
    /// Lines at least this many times the text size apart.
    line_spacing: f32,
    /// Space between paragraphs in text heights, in place of the book's;
    /// `None`: as the book sets it.
    paragraph_spacing: Option<f32>,
    /// Punctuation marks side by side (。」, ，「) take one and a half
    /// characters' room instead of two, and a line can end in a squeezed
    /// mark rather than push a character down.
    squeeze_punct: bool,
    /// A quarter of a character's room between Chinese and Latin letters or
    /// digits.
    latin_gap: bool,
    /// Page margins, as a factor of the default.
    margins: f32,
    /// Custom page width in points; `None`: automatic for the window and text size.
    page_width: Option<f32>,
    /// Custom page height in points; `None`: automatic for the window and text size.
    page_height: Option<f32>,
    /// Two pages side by side when the window is wide enough.
    spread: bool,
    /// Traditional vertical-rl reading mode on a landscape page.
    vertical: bool,
    /// Reading presentation: traditional pages or Visual Novel cards.
    view_mode: vn::ViewMode,
    /// Visual Novel reading mode settings.
    vn: vn::VnSettings,
    /// Use the mouse wheel to turn pages / slides.
    mouse_wheel: bool,
    /// Click the left/right margins beside the pages to turn back/forward.
    click_margins: bool,
    /// Which items appear in the bottom bar under the pages.
    bottom_bar: BottomBarSettings,
    /// The colour theme's id.
    theme: String,
    /// Words marked on the pages: unknown ones, or all by Anki status.
    words: words::MarkSettings,
    /// Where each book was left, by its Library id: kept from before the
    /// reading-stats database, and used again only if it can't be read.
    positions: HashMap<String, Position>,
    translation_popup_size: Option<[f32; 2]>,
    /// Reading aloud.
    tts: tts::TtsProfiles,
    /// The search sidebar's width.
    search_width: f32,
    /// The search sidebar stays open after going to a result.
    search_keep_open: bool,
    /// Last layout chosen in the quote PNG exporter.
    quote_layout: quote::QuoteLayout,
    /// Text direction chosen in the quote PNG exporter; `None` follows the reader's mode.
    quote_direction: Option<quote::TextDirection>,
    /// Theme chosen in the quote PNG exporter; `None` follows the reader's theme.
    quote_theme: Option<String>,
    /// Quote text font chosen in the quote PNG exporter; `None` follows the reader's font.
    quote_font: Option<String>,
    /// Book title font chosen in the quote PNG exporter; `None` uses the bundled WenKai,
    /// `Some("")` matches the quote font, otherwise a system font family name.
    quote_title_font: Option<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            serif: None,
            sans: None,
            kai: None,
            ko_serif: None,
            ko_sans: None,
            ko_breaks: layout::KoBreaks::Auto,
            ko_indent: layout::KoIndent::None,
            sans_default: false,
            body_weights: Default::default(),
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
            view_mode: vn::ViewMode::Pages,
            vn: vn::VnSettings::default(),
            mouse_wheel: true,
            click_margins: true,
            bottom_bar: BottomBarSettings::default(),
            theme: theme::THEMES[0].id.clone().into_owned(),
            words: words::MarkSettings::default(),
            positions: HashMap::new(),
            translation_popup_size: None,
            tts: tts::TtsProfiles::default(),
            search_width: 340.0,
            search_keep_open: false,
            quote_layout: quote::QuoteLayout::default(),
            quote_direction: None,
            quote_theme: None,
            quote_font: None,
            quote_title_font: None,
        }
    }
}

impl Settings {
    fn path() -> std::path::PathBuf {
        hanstat::models::app_dir().join("reader.json")
    }
    /// Missing → defaults; unreadable → defaults, the file kept aside and
    /// reported ([`hanstat::saver::load_json`]).
    fn load() -> Settings {
        hanstat::saver::load_json(&Self::path()).unwrap_or_default()
    }
    fn save(&self) -> Result<(), String> {
        hanstat::saver::write(&Self::path(), serde_json::to_vec_pretty(self).unwrap())
    }
}

/// The font boxes of the settings panel.
#[derive(Clone, Copy, PartialEq)]
enum FontSlot {
    Serif,
    Sans,
    Kai,
}

struct FontDownload {
    slot: FontSlot,
    family: &'static str,
    result: std::sync::mpsc::Receiver<Result<(), String>>,
}

/// Drop legacy places in `reader.json` when resetting the reader's saved places.
pub(crate) fn forget_positions<'a>(ids: impl IntoIterator<Item = &'a str>) -> Result<(), String> {
    if cfg!(test) {
        return Ok(());
    }
    let mut settings = Settings::load();
    let mut changed = false;
    for id in ids {
        changed |= settings.positions.remove(id).is_some();
    }
    if changed { settings.save() } else { Ok(()) }
}

/// Export the selected portable reader settings groups for LAN or cloud sync.
pub(crate) fn portable_settings(
    ctx: &egui::Context,
    choice: hanstat_reading_core::lan::SettingsChoice,
) -> hanstat_reading_core::lan::PortableSettings {
    use hanstat_reading_core::lan::{
        DirectionSettings, PortableSettings, ThemeSettings, TypographySettings,
    };
    let s = Settings::load();
    let direction = choice.direction.then_some(DirectionSettings {
        vertical: s.vertical,
        spread: s.spread,
        continuous_scroll: s.view_mode == vn::ViewMode::Scroll,
    });
    let typography = choice.typography.then_some(TypographySettings {
        sans_default: s.sans_default,
        font_size: s.size.round().clamp(12.0, 48.0) as u16,
        line_spacing_hundredths: (s.line_spacing * 100.0).round().clamp(100.0, 300.0) as u16,
        paragraph_spacing_hundredths: s
            .paragraph_spacing
            .map(|p| (p * 100.0).round().clamp(0.0, 300.0) as u16),
        margins_hundredths: (s.margins * 100.0).round().clamp(30.0, 300.0) as u16,
    });
    let theme = choice.theme.then(|| {
        let resolved = theme::resolve(ctx, &s.theme);
        ThemeSettings {
            id: resolved.id.clone().into_owned(),
            dark: resolved.dark,
            paper: theme::color_to_hex(resolved.page),
            ink: theme::color_to_hex(resolved.ink),
        }
    });
    PortableSettings {
        direction,
        typography,
        theme,
        dictionaries: None,
        vocabulary: None,
        ..Default::default()
    }
}

/// Apply confirmed portable reader settings to `reader.json` and any open reader.
pub(crate) fn apply_portable_settings(
    ctx: &egui::Context,
    incoming: &hanstat_reading_core::lan::PortableSettings,
    choice: hanstat_reading_core::lan::SettingsChoice,
    open: Option<&mut Reader>,
) -> Result<hanstat_reading_core::lan::SettingsChoice, String> {
    use hanstat_reading_core::lan::SettingsChoice;
    let mut s = Settings::load();
    let mut applied = SettingsChoice::default();
    if choice.direction
        && let Some(dir) = incoming.direction
    {
        s.vertical = dir.vertical;
        s.spread = dir.spread;
        if dir.continuous_scroll {
            s.view_mode = vn::ViewMode::Scroll;
        } else if s.view_mode == vn::ViewMode::Scroll {
            s.view_mode = vn::ViewMode::Pages;
        }
        applied.direction = true;
    }
    if choice.typography
        && let Some(typo) = incoming.typography
    {
        s.sans_default = typo.sans_default;
        s.size = (typo.font_size as f32).clamp(12.0, 48.0);
        s.line_spacing = (typo.line_spacing_hundredths as f32 / 100.0).clamp(1.0, 3.0);
        s.paragraph_spacing = typo
            .paragraph_spacing_hundredths
            .map(|p| (p as f32 / 100.0).clamp(0.0, 3.0));
        s.margins = (typo.margins_hundredths as f32 / 100.0).clamp(0.3, 3.0);
        applied.typography = true;
    }
    if choice.theme
        && let Some(th) = &incoming.theme
    {
        let resolved_id = if theme::THEMES.iter().any(|t| t.id == th.id)
            || theme::custom_themes(ctx).iter().any(|t| t.id == th.id)
        {
            th.id.clone()
        } else if th.id == "follow-app" {
            if th.dark {
                "catppuccin-mocha".to_owned()
            } else {
                "catppuccin-latte".to_owned()
            }
        } else if let (Some(paper), Some(ink)) =
            (theme::parse_hex(&th.paper), theme::parse_hex(&th.ink))
        {
            let base = if th.dark {
                &theme::THEMES[theme::index("paper-dark")]
            } else {
                &theme::THEMES[theme::index("paper")]
            };
            let mut custom = base.clone();
            let id = format!("{}android-sync", theme::CUSTOM_PREFIX);
            custom.id = std::borrow::Cow::Owned(id.clone());
            custom.name = std::borrow::Cow::Borrowed("Android Sync");
            custom.dark = th.dark;
            custom.page = paper;
            custom.desk = paper;
            custom.bar = paper;
            custom.ink = ink;
            custom.text = ink;
            let mut list: Vec<theme::Theme> = theme::custom_themes(ctx).as_ref().clone();
            list.retain(|t| t.id != id);
            list.push(custom);
            theme::save_custom_themes(ctx, list, !cfg!(test))?;
            id
        } else {
            return Err("The phone sent an invalid reader theme.".into());
        };
        s.theme = resolved_id;
        applied.theme = true;
    }
    if applied.any() {
        s.save()?;
        if let Some(reader) = open {
            if applied.direction {
                let prev_mode = reader.settings.view_mode;
                reader.settings.vertical = s.vertical;
                reader.settings.spread = s.spread;
                reader.settings.view_mode = s.view_mode;
                if prev_mode != s.view_mode {
                    reader.on_view_mode_changed(prev_mode);
                }
            }
            if applied.typography {
                reader.settings.sans_default = s.sans_default;
                reader.settings.size = s.size;
                reader.settings.line_spacing = s.line_spacing;
                reader.settings.paragraph_spacing = s.paragraph_spacing;
                reader.settings.margins = s.margins;
            }
            if applied.theme {
                reader.settings.theme = s.theme.clone();
                let egui_theme = reader
                    .prev_style
                    .as_ref()
                    .map_or(ctx.theme(), |prev| prev.0);
                apply_theme_by_id(ctx, egui_theme, &reader.settings.theme);
            }
            reader.dirty = true;
        }
    }
    Ok(applied)
}

/// Widgets of the settings panel as drawn in the last frame.
#[cfg(test)]
#[derive(Default)]
struct Probe {
    /// The menu bar, when drawn this frame.
    bar: Option<Rect>,
    /// The Back bar (a search result shown), when drawn this frame.
    back_bar: Option<Rect>,
    aa: Option<Rect>,
    /// The theme box, while the panel is open.
    theme_box: Option<Rect>,
    /// The theme list is open: its entries, their themes and whether each
    /// is in full view (not scrolled away).
    theme_items: Vec<(Rect, usize, bool)>,
    /// The serif font box, while the panel is open.
    serif_box: Option<Rect>,
    /// The serif list is open: one of its entries and its family.
    serif_item: Option<(Rect, String)>,
    /// The Vertical radio button, while the panel is open.
    vertical: Option<Rect>,
    /// The word marks' radio buttons and boxes, by label, while the panel is open.
    marks: Vec<(&'static str, Rect)>,
    contents: Option<Rect>,
    /// The contents menu is open: its sixth entry.
    toc_item: Option<Rect>,
    /// The pages shown: (page, flow → screen offset).
    sides: Vec<(usize, Vec2)>,
    text_menu: [Option<Rect>; 2],
    /// The active VN dialogue card rect.
    vn_card: Option<Rect>,
    /// The VN Backlog button rect.
    vn_backlog_btn: Option<Rect>,
}

/// Cached widths and formatted lengths for the Contents menu.
struct TocCache {
    has_lengths: bool,
    name_w: Vec<f32>,
    numbers: Vec<String>,
    number_w: Vec<f32>,
    ellipsis_w: f32,
    names_col: f32,
    numbers_col: f32,
}

/// A line the app puts in the reader's bar, with an optional button.
pub struct Notice {
    pub text: String,
    pub button: Option<&'static str>,
    pub hover: String,
}

/// Where to go once a chapter is laid out.
#[derive(Clone, Debug)]
enum Target {
    Offset(usize),
    /// Reflow keeping `offset` as the saved anchor while targeting `src` when
    /// `offset` is shared with a preceding zero-text page (e.g. a cover image).
    ReflowSrc {
        offset: usize,
        src: u32,
    },
    /// A character of [`Chapter::chars`] (the sentence read aloud or search hit).
    Src(u32),
    Anchor(String),
    Last,
}

/// Page geometry for a window size.
#[derive(Clone, Copy, PartialEq)]
struct Geometry {
    /// The pages' outer rectangles.
    pages: [Rect; 2],
    spread: bool,
    /// Text area offset inside a page.
    inset: Vec2,
    content: Vec2,
}

#[derive(Clone, Copy)]
struct TextMenu {
    position: Pos2,
    target: Option<popup::Spot>,
    /// The sentence under the pointer (`start..end` in `Chapter::chars`), if any.
    sentence: Option<(u32, u32)>,
}

pub struct Reader {
    epub: Arc<Epub>,
    book_id: String,
    traditional: bool,
    settings: Settings,
    tts_settings: tts::TtsSettings,
    saved_tts: tts::TtsSettings,
    /// Opening a cached audio profile applies it for this session.
    temporary_tts: bool,
    imported_voice: Option<tts::Speech>,
    /// Chapters built by the worker, by spine index.
    chapters: Arc<Mutex<Vec<Option<Arc<Chapter>>>>>,
    /// How many chapters the background worker has built so far.
    chapters_built: Arc<AtomicUsize>,
    /// Prefix sums and total text characters once every chapter is built.
    text_totals: Option<(Vec<usize>, Vec<usize>, usize)>,
    /// Prefix sums and total Chinese characters once every chapter is built.
    han_totals: Option<(Vec<u64>, u64)>,
    want: Arc<AtomicUsize>,
    stop: Arc<AtomicBool>,
    layouts: HashMap<usize, Arc<ChapterLayout>>,
    layout_work: Option<(usize, layout::LayoutWork)>,
    params: Option<Params>,
    font_atlas_epoch: Option<u64>,
    images: images::Images,
    fonts: Option<fonts::Installed>,
    font_download: Option<FontDownload>,
    font_download_error: Option<(FontSlot, String)>,
    spine: usize,
    page: usize,
    target: Option<Target>,
    /// Direction of the last move (skipping empty chapters).
    forward: bool,
    offset: usize,
    /// Last known resolved, non-peek reading position, so saving while a
    /// cross-chapter non-offset target is still loading never pairs a new
    /// `spine` with an old chapter's `offset`.
    last_valid_pos: Position,
    /// Flush the reading position to the database once the pending target settles.
    position_needs_save: bool,
    /// When the reading position first changed in memory without a DB flush yet.
    position_dirty_at: Option<f64>,
    prev_style: Option<(egui::Theme, Arc<egui::Style>)>,
    /// Wheel movement toward the next page turn, in points.
    scroll: f32,
    /// When the wheel last moved (a pause starts the count again).
    scroll_at: f64,
    resized_at: f64,
    last_geom: Option<Geometry>,
    /// The geometry the laid-out pages were made for (kept while the
    /// window is resized or a slider dragged).
    drawn: Option<Geometry>,
    /// Settings changed and not yet saved; `persist`: save at all (tests).
    dirty: bool,
    #[cfg(test)]
    persist: bool,
    /// Table of contents entries as shown: numbered when the book repeats names.
    toc_labels: Vec<String>,
    /// Cached widths and formatted lengths for the Contents menu.
    toc_cache: Option<TocCache>,
    /// The contents menu was open last frame.
    contents_shown: bool,
    /// The Aa panel is open.
    settings_open: bool,
    /// Where the settings' widgets were drawn this frame (for tests that click them).
    #[cfg(test)]
    probe: Probe,
    error: Option<String>,
    status_message: Option<(&'static str, f64)>,
    text_was_focused: bool,
    /// The time of this frame, and of the last page turn.
    now: f64,
    turned_at: f64,
    /// Local sentence/selection translation popup.
    translator: translate::Translator,
    /// Pending request from helper methods (`search_go`, `peek_back`, etc.) to
    /// close the shared dictionary popup.
    close_dict_next: bool,
    /// The central page panel's layer id from the last frame, skipped by
    /// universal screen lookup because pages have their own hit-testing.
    page_layer: Option<egui::LayerId>,
    /// Whether universal screen lookup may open a new popup this frame.
    allow_screen_lookup: bool,
    /// Reading aloud.
    tts: tts::Tts,
    /// The primary press and the selected range, in chapter characters.
    selection_anchor: Option<u32>,
    selection: Option<Range<u32>>,
    /// The click position and its sentence, fixed for the life of the menu.
    text_menu: Option<TextMenu>,
    /// The "Export quote" PNG dialog, when open.
    quote_export: Option<quote::QuoteDialog>,
    /// The "Custom themes" editor window, when open.
    theme_editor: Option<theme::ThemeEditor>,
    /// Reading stats: the tracker, the Stats panel and what they show.
    tracker: tracker::Tracker,
    stats_open: bool,
    pub(crate) requested_preferences: Option<crate::Preferences>,
    pub(crate) show_activity: bool,
    stats: stats_ui::Cache,
    /// The app's reading speed (Chinese characters a minute: measured, or
    /// set by hand in Settings), set by the app each frame.
    pub cpm: f32,
    pub cpm_by_hand: bool,
    /// Paged past the book's last page for the first time.
    finished: bool,
    /// A line the app shows in the bar (a DuChinese story's new chapters),
    /// set by the app each frame, and its button clicked.
    pub notice: Option<Notice>,
    notice_clicked: bool,
    /// The words marked on the pages.
    words: words::Words,
    /// The book's words as the popup offers those no dictionary has: cut as
    /// the marks are.
    popup_words: words::Words,
    /// The popup has dictionaries: its words are wanted.
    popup_words_wanted: bool,
    /// The Korean dictionaries' default download was asked for (or the book
    /// is not Korean): [`AppDict::korean_book_open`].
    korean_default_asked: bool,
    /// Ctrl+F: the search sidebar and its results.
    search: search::Search,
    /// A search result is shown: where reading was. Until Back (or "Keep
    /// reading here") the place, reading time and stats stay there.
    peek: Option<Position>,
    /// The match shown, highlighted on its page.
    search_hit: Option<(usize, Range<u32>)>,
    /// Each chapter's name in the table of contents (empty: none).
    chapter_names: Vec<String>,
    /// Where the pages are drawn this frame (the sidebar goes over its left).
    page_area: Option<Rect>,
    /// DuChinese sentence translations revealed by clicking: `(spine, spoiler_id)`.
    revealed_spoilers: HashSet<(usize, u32)>,
    /// Visual Novel mode state (slide index, caches, reveal timer, backlog).
    vn: vn::VnState,
    /// Continuous scroll mode state (scroll offset, bounds, scrollbar drag).
    scroll_state: scroll::ScrollState,
    /// Customizable reader keyboard shortcuts, synced from the app each frame.
    pub shortcuts: crate::shortcuts::ReaderShortcuts,
}

impl Drop for Reader {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// The inner margin of the menu bar's frame.
const BAR_MARGIN: egui::Margin = egui::Margin::symmetric(10, 6);

impl Reader {
    pub fn open(
        path: &Path,
        book_id: Option<&str>,
        traditional: bool,
        ctx: &egui::Context,
    ) -> Result<Reader, String> {
        Self::open_at(path, book_id, traditional, None, ctx)
    }

    fn open_with_voice(
        path: &Path,
        book_id: &str,
        traditional: bool,
        spine: usize,
        speech: &tts::Speech,
        ctx: &egui::Context,
    ) -> Result<Reader, String> {
        Self::open_at(path, Some(book_id), traditional, Some((spine, speech)), ctx)
    }

    fn open_at(
        path: &Path,
        book_id: Option<&str>,
        traditional: bool,
        start: Option<(usize, &tts::Speech)>,
        ctx: &egui::Context,
    ) -> Result<Reader, String> {
        let epub = Arc::new(Epub::open_for_id(path, book_id)?);
        let duru = match book_id {
            Some(id) => crate::duru::by_hash(id).is_some(),
            None => {
                epub.korean
                    && hanstat::history::file_id(path)
                        .is_ok_and(|id| crate::duru::by_hash(&id).is_some())
            }
        };
        let voice_slot = tts::VoiceSlot::for_book(traditional, epub.korean);
        let settings = Settings::load();
        let book_id = book_id
            .map(str::to_owned)
            .unwrap_or_else(|| path.display().to_string());
        let audio_dir = tts::book_dir(&epub.title, &book_id);
        let imported_voice = if start.is_none() {
            hbook::imported_voice(&audio_dir)
        } else {
            None
        };
        let saved_tts = settings.tts.for_language(voice_slot);
        let mut tts_settings = saved_tts.clone();
        if let Some(speech) = start.map(|(_, speech)| speech).or(imported_voice.as_ref()) {
            tts_settings.use_speech(speech);
        }
        // The database first; reader.json has places saved before it.
        let saved_place = start
            .is_none()
            .then(|| crate::reading_stats::left_at(&book_id))
            .flatten();
        let pos = if let Some((spine, _)) = start {
            Position { spine, offset: 0 }
        } else {
            let saved = saved_place.map(|p| Position {
                spine: p.spine as usize,
                offset: p.offset as usize,
            });
            saved
                .or_else(|| settings.positions.get(&book_id).copied())
                .unwrap_or_default()
        };
        let spine = pos.spine.min(epub.spine.len() - 1);
        let target = match saved_place
            .filter(|_| spine == pos.spine)
            .and_then(|place| place.source)
        {
            Some(src) if src > 0 => Target::ReflowSrc {
                offset: pos.offset,
                src,
            },
            _ => Target::Offset(pos.offset),
        };
        let n = epub.spine.len();
        let chapters = Arc::new(Mutex::new(vec![None; n]));
        let chapters_built = Arc::new(AtomicUsize::new(0));
        let want = Arc::new(AtomicUsize::new(spine));
        let stop = Arc::new(AtomicBool::new(false));
        {
            let (epub, chapters, chapters_built, want, stop, ctx) = (
                epub.clone(),
                chapters.clone(),
                chapters_built.clone(),
                want.clone(),
                stop.clone(),
                ctx.clone(),
            );
            std::thread::Builder::new()
                .name("reader-chapters".into())
                .spawn(move || {
                    let mut sheets = tree::SheetCache::default();
                    loop {
                        if stop.load(Ordering::Relaxed) {
                            return;
                        }
                        let cur = want.load(Ordering::Relaxed) as isize;
                        let next = {
                            let c = chapters.lock().unwrap();
                            (0..c.len())
                                .filter(|i| c[*i].is_none())
                                // Ahead before behind.
                                .min_by_key(|i| {
                                    (
                                        (*i as isize - cur).abs() * 2
                                            + (*i < cur as usize) as isize,
                                        *i,
                                    )
                                })
                        };
                        let Some(i) = next else { return };
                        let mut ch = tree::build(&epub, &epub.spine[i], &mut sheets);
                        tts::prepare_sentences(&mut ch);
                        chapters.lock().unwrap()[i] = Some(Arc::new(ch));
                        chapters_built.fetch_add(1, Ordering::Release);
                        if (i as isize - want.load(Ordering::Relaxed) as isize).abs() <= 1 {
                            ctx.request_repaint();
                        }
                    }
                })
                .map_err(|e| e.to_string())?;
        }
        let toc_labels = toc_labels(&epub.toc);
        let du_audio = if epub.duchinese {
            Some(tts::duchinese::DuBook::open(
                path,
                &epub.spine,
                traditional,
                &audio_dir,
            ))
        } else if duru || epub.korean || epub.slow_chinese {
            tts::duchinese::DuBook::from_overlay(epub.clone())
        } else {
            None
        };
        let recorded_only = epub.duchinese || duru || (epub.slow_chinese && du_audio.is_some());
        let tts = tts::Tts::new(
            chapters.clone(),
            chapter_labels(&epub, &toc_labels),
            voice_slot,
            &epub.title,
            &book_id,
            ctx,
        )
        .with_narration(du_audio, recorded_only);
        fonts::prefetch();
        if epub.korean {
            fonts::want_korean_font(ctx);
        }
        // The reader's colours for every widget and popup while it is open.
        let theme = ctx.theme();
        let prev = ctx.style_of(theme);
        apply_theme_by_id(ctx, theme, &settings.theme);
        let tracker = crate::reading_stats::with(|s| {
            tracker::Tracker::new(&book_id, &epub.title, s, crate::reading_stats::now())
                .korean(epub.korean)
        });
        let mut search = search::Search::new(chapters.clone(), ctx, settings.search_width);
        search.keep_open = settings.search_keep_open;
        let dirty = crate::reading_stats::is_hidden_recent(&book_id);
        let chapter_names = chapter_labels(&epub, &toc_labels);
        let words = words::Words::new(chapters.clone(), chapters_built.clone(), traditional, ctx)
            .korean(epub.korean);
        let popup_words =
            words::Words::new(chapters.clone(), chapters_built.clone(), traditional, ctx)
                .korean(epub.korean);
        Ok(Reader {
            words,
            popup_words,
            popup_words_wanted: false,
            korean_default_asked: !epub.korean,
            search,
            peek: None,
            search_hit: None,
            chapter_names,
            page_area: None,
            revealed_spoilers: HashSet::new(),
            vn: vn::VnState::default(),
            scroll_state: scroll::ScrollState::default(),
            shortcuts: crate::shortcuts::ReaderShortcuts::default(),
            tracker,
            stats_open: false,
            requested_preferences: None,
            show_activity: false,
            stats: stats_ui::Cache::default(),
            cpm: 300.0,
            cpm_by_hand: false,
            finished: false,
            notice: None,
            notice_clicked: false,
            images: images::Images::new(epub.clone()),
            epub,
            book_id,
            traditional,
            settings,
            tts_settings,
            saved_tts,
            temporary_tts: start.is_some(),
            imported_voice,
            chapters,
            chapters_built,
            text_totals: None,
            han_totals: None,
            want,
            stop,
            layouts: HashMap::new(),
            layout_work: None,
            params: None,
            font_atlas_epoch: None,
            fonts: None,
            font_download: None,
            font_download_error: None,
            spine,
            page: 0,
            target: Some(target),
            forward: true,
            offset: pos.offset,
            last_valid_pos: Position {
                spine,
                offset: pos.offset,
            },
            position_needs_save: false,
            position_dirty_at: None,
            prev_style: Some((theme, prev)),
            scroll: 0.0,
            scroll_at: 0.0,
            resized_at: 0.0,
            last_geom: None,
            drawn: None,
            dirty,
            #[cfg(test)]
            persist: true,
            toc_labels,
            toc_cache: None,
            contents_shown: false,
            settings_open: false,
            #[cfg(test)]
            probe: Probe::default(),
            error: None,
            status_message: None,
            text_was_focused: false,
            now: 0.0,
            turned_at: 0.0,
            translator: translate::Translator::default(),
            close_dict_next: false,
            page_layer: None,
            allow_screen_lookup: true,
            tts,
            selection_anchor: None,
            selection: None,
            text_menu: None,
            quote_export: None,
            theme_editor: None,
        })
    }

    #[inline]
    pub(super) fn should_persist(&self) -> bool {
        #[cfg(test)]
        {
            self.persist
        }
        #[cfg(not(test))]
        {
            true
        }
    }

    /// Populate cached prefix sums once every chapter has finished building.
    fn sync_chapter_totals(&mut self) {
        if self.text_totals.is_some() {
            return;
        }
        let n = self.epub.spine.len();
        if self.chapters_built.load(Ordering::Acquire) < n {
            return;
        }
        let c = self.chapters.lock().unwrap();
        let mut text_before = Vec::with_capacity(n);
        let mut text_lens = Vec::with_capacity(n);
        let mut text_total = 0usize;
        let mut han_before = Vec::with_capacity(n);
        let mut han_total = 0u64;
        for ch in c.iter() {
            let Some(ch) = ch.as_ref() else {
                return;
            };
            text_before.push(text_total);
            text_lens.push(ch.text_len);
            text_total += ch.text_len;
            han_before.push(han_total);
            han_total += ch.han_len as u64;
        }
        self.text_totals = Some((text_before, text_lens, text_total));
        self.han_totals = Some((han_before, han_total));
    }

    /// Restore the app's look and remember the place.
    pub fn close(mut self, ctx: &egui::Context) {
        egui::Popup::close_id(ctx, egui::Id::unique("reader-text-menu"));
        // Closed while a search result was shown: reading was elsewhere.
        if let Some(p) = self.peek.take() {
            self.spine = p.spine;
            self.offset = p.offset;
            self.target = None;
            self.last_valid_pos = p;
        }
        self.end_stats();
        self.save();
        if self.should_persist() {
            self.sync_chapter_totals();
            if let Some((_, lengths, _)) = self.text_totals.take() {
                crate::chapter_lengths::remember(&self.book_id, lengths);
            }
        }
        if let Some((theme, style)) = self.prev_style.take() {
            ctx.set_style_of(theme, style);
        }
    }

    /// The reading position that should be persisted right now.
    /// Never returns a search-peek location or an unresolved cross-chapter
    /// `(new_spine, old_offset)` pair.
    fn persistent_position(&self) -> Position {
        if let Some(p) = self.peek {
            return p;
        }
        let Some(t) = &self.target else {
            return Position {
                spine: self.spine,
                offset: self.offset,
            };
        };
        match t {
            Target::Offset(o) | Target::ReflowSrc { offset: o, .. } => Position {
                spine: self.spine,
                offset: *o,
            },
            Target::Last | Target::Anchor(_) | Target::Src(_) => {
                if self.settings.view_mode == vn::ViewMode::VisualNovel
                    && let Some(vn_ch) = self
                        .vn
                        .cached_chapter(self.spine, self.settings.vn.slice_opts())
                    && !vn_ch.slides.is_empty()
                {
                    let idx = match t {
                        Target::Last => vn_ch.slides.len() - 1,
                        Target::Anchor(a) => vn_ch.slide_of_anchor(a).unwrap_or(0),
                        Target::Src(s) => vn_ch.slide_of_src(*s).unwrap_or(vn_ch.slides.len() - 1),
                        Target::Offset(_) | Target::ReflowSrc { .. } => unreachable!(),
                    };
                    return Position {
                        spine: self.spine,
                        offset: vn_ch.slide_offset(idx),
                    };
                }
                if self.settings.view_mode == vn::ViewMode::Scroll
                    && let Some(l) = self.layouts.get(&self.spine)
                    && !l.pages.is_empty()
                {
                    let y = match t {
                        Target::Last => self.scroll_state.max_y,
                        Target::Anchor(a) => l.flow_y_of_anchor(a).unwrap_or(0.0),
                        Target::Src(s) => l.flow_y_of_src(*s).unwrap_or(self.scroll_state.max_y),
                        Target::Offset(_) | Target::ReflowSrc { .. } => unreachable!(),
                    };
                    return Position {
                        spine: self.spine,
                        offset: l.flow_offset_at_y(y),
                    };
                }
                if let Some(l) = self.layouts.get(&self.spine)
                    && !l.pages.is_empty()
                {
                    let step = self.drawn.or(self.last_geom).map_or(1, |g| self.step(&g));
                    let mut p = match t {
                        Target::Last => l.pages.len() - 1,
                        Target::Anchor(a) => l.page_of_anchor(a).unwrap_or(0),
                        Target::Src(s) => l.page_of_src(*s).unwrap_or(l.pages.len() - 1),
                        Target::Offset(_) | Target::ReflowSrc { .. } => unreachable!(),
                    };
                    p -= p % step;
                    return Position {
                        spine: self.spine,
                        offset: l.page_offset(p),
                    };
                }
                if let Some(ch) = self.chapter(self.spine) {
                    match t {
                        Target::Last => {
                            let end = ch.chars.iter().filter(|&&c| c != '\0' && c != ' ').count();
                            return Position {
                                spine: self.spine,
                                offset: end,
                            };
                        }
                        Target::Src(s) => {
                            let off = ch.chars[..(*s as usize).min(ch.chars.len())]
                                .iter()
                                .filter(|&&c| c != '\0' && c != ' ')
                                .count();
                            return Position {
                                spine: self.spine,
                                offset: off,
                            };
                        }
                        _ => {}
                    }
                }
                self.last_valid_pos
            }
        }
    }

    fn save_settings(&mut self) {
        let slot = tts::VoiceSlot::for_book(self.traditional, self.epub.korean);
        // A deliberate voice change in the reader supersedes the imported selection.
        let current = &self.tts_settings;
        if let Some(voice) = &self.imported_voice
            && *voice != current.speech(current.source, slot)
        {
            if let Err(e) = hbook::forget_voice(&tts::book_dir(&self.epub.title, &self.book_id)) {
                self.error = Some(e.to_string());
                return;
            }
            self.imported_voice = None;
        }
        let mut profiles = Settings::load().tts;
        let mut to_save = self.saved_tts.clone();
        if !self.temporary_tts {
            if self.imported_voice.is_some() {
                to_save.region.clone_from(&current.region);
                to_save.playback = current.playback;
                to_save.pause_for_popup = current.pause_for_popup;
                to_save.prefer_duchinese_audio = current.prefer_duchinese_audio;
            } else {
                to_save.clone_from(current);
            }
            profiles.update(slot, &self.saved_tts, &to_save);
        }
        self.settings.tts = profiles;
        if let Err(e) = self.settings.save() {
            self.error = Some(e);
        } else {
            self.saved_tts = to_save;
        }
    }

    /// Record the reading position in memory and optionally flush it to disk.
    fn sync_position(&mut self, flush_db: bool) {
        if !flush_db && self.peek.is_some() {
            return;
        }
        let pos = self.persistent_position();
        if self.peek.is_none()
            && !matches!(
                self.target,
                Some(Target::Last | Target::Anchor(_) | Target::Src(_))
            )
        {
            self.last_valid_pos = pos;
        }
        if !self.should_persist() {
            self.position_dirty_at = None;
            return;
        }
        // The place goes to the reading-stats database; to reader.json only
        // while that can't be read (it is never written to then).
        if crate::reading_stats::problem().is_none() {
            let source = self.position_source(pos);
            crate::reading_stats::set_left_at(&self.book_id, pos.spine, pos.offset, source);
            if flush_db {
                self.position_dirty_at = None;
                if let Err(e) = crate::reading_stats::save() {
                    self.error = Some(e);
                }
            } else {
                self.position_dirty_at.get_or_insert(self.now);
            }
        } else {
            self.position_dirty_at = None;
            if self.settings.positions.get(&self.book_id) != Some(&pos) {
                self.settings.positions.insert(self.book_id.clone(), pos);
                if flush_db {
                    self.save_settings();
                } else {
                    self.dirty = true;
                }
            }
        }
    }

    fn position_source(&self, pos: Position) -> Option<u32> {
        let existing = crate::reading_stats::left_at(&self.book_id)
            .filter(|place| {
                place.spine as usize == pos.spine && place.offset as usize == pos.offset
            })
            .and_then(|place| place.source);
        if existing.is_some() {
            return existing;
        }
        if pos.offset == 0 {
            return Some(0);
        }
        if self.peek.is_none() && self.target.is_none() && self.spine == pos.spine {
            if self.settings.view_mode == vn::ViewMode::VisualNovel {
                if let Some(source) = self
                    .vn
                    .cached_chapter(pos.spine, self.settings.vn.slice_opts())
                    .and_then(|chapter| chapter.slide_first_src(self.vn.slide))
                {
                    return Some(source);
                }
            } else if self.settings.view_mode == vn::ViewMode::Scroll {
                if let Some(source) = self
                    .layouts
                    .get(&pos.spine)
                    .and_then(|layout| layout.flow_first_src_at_y(self.scroll_state.y))
                {
                    return Some(source);
                }
            } else if let Some(source) = self
                .layouts
                .get(&pos.spine)
                .filter(|layout| layout.page_offset(self.page) == pos.offset)
                .and_then(|layout| layout.page_first_src(self.page))
            {
                return Some(source);
            }
        }
        self.chapter(pos.spine)
            .map(|chapter| chapter.source_for_text_offset(pos.offset))
    }

    pub fn save(&mut self) {
        self.dirty = false;
        if !self.should_persist() {
            return;
        }
        self.sync_position(true);
        self.save_settings();
    }

    fn chapter(&self, i: usize) -> Option<Arc<Chapter>> {
        self.chapters.lock().unwrap().get(i).cloned().flatten()
    }

    /// Build a reflow target that preserves the current reading position
    /// across layout changes (fonts, size, margins, window resize, spread).
    fn reflow_target(&self) -> Target {
        if self.settings.view_mode == vn::ViewMode::Scroll {
            if let Some(l) = self.layouts.get(&self.spine)
                && let Some(src) = l.flow_first_src_at_y(self.scroll_state.y)
            {
                return Target::ReflowSrc {
                    offset: self.offset,
                    src,
                };
            }
            return Target::Offset(self.offset);
        }
        if self.page > 0
            && let Some(l) = self.layouts.get(&self.spine)
            && self.offset == l.page_offset(self.page)
            && l.page_offset(self.page - 1) == self.offset
            && let Some(src) = l.page_first_src(self.page)
        {
            return Target::ReflowSrc {
                offset: self.offset,
                src,
            };
        }
        Target::Offset(self.offset)
    }

    /// Drop cached chapter layouts and ensure the current reading position is
    /// restored once the open chapter lays out again.
    fn invalidate_layouts(&mut self) {
        if self.settings.view_mode != vn::ViewMode::VisualNovel && self.target.is_none() {
            self.target = Some(self.reflow_target());
        }
        self.layouts.clear();
        self.layout_work = None;
        self.vn.invalidate_layouts();
    }

    /// Fonts as chosen; reinstalled when the choice changes. `None` until the
    /// font scan is done and egui has the families.
    fn fonts_ready(&mut self, ctx: &egui::Context) -> Option<fonts::Installed> {
        if let Some(download) = &self.font_download {
            use std::sync::mpsc::TryRecvError;
            let result = match download.result.try_recv() {
                Ok(result) => Some(result),
                Err(TryRecvError::Disconnected) => Some(Err("Font download stopped".into())),
                Err(TryRecvError::Empty) => None,
            };
            if let Some(result) = result {
                let download = self.font_download.take().unwrap();
                match result {
                    Ok(()) => {
                        *self.font_setting_mut(download.slot) = Some(download.family.into());
                        self.save_settings();
                    }
                    Err(error) => self.font_download_error = Some((download.slot, error)),
                }
            }
        }
        let Some(fams) = fonts::families() else {
            ctx.request_repaint_after(std::time::Duration::from_millis(16));
            return None;
        };
        let serif = self.font_choice(&fams, FontSlot::Serif);
        let sans = self.font_choice(&fams, FontSlot::Sans);
        let kai = self
            .settings
            .kai
            .clone()
            .unwrap_or_else(|| fonts::default_kai(&fams, self.traditional));
        if self
            .fonts
            .as_ref()
            .is_none_or(|f| f.key != (serif.clone(), sans.clone(), kai.clone()))
        {
            self.fonts = Some(fonts::install(ctx, &fams, &serif, &sans, &kai));
            self.invalidate_layouts();
        }
        let mut f = self.fonts.clone()?;
        let body = if self.settings.sans_default {
            &sans
        } else {
            &serif
        };
        f.body_weight = self.settings.body_weights.get(body).copied();
        let active = ctx.fonts(|v| v.definitions().families.contains_key(&f.serif));
        if !active {
            ctx.request_repaint();
            return None;
        }
        Some(f)
    }

    fn download_font(
        &mut self,
        ctx: &egui::Context,
        slot: FontSlot,
        font: &fonts::DownloadableFont,
    ) {
        let (send, result) = std::sync::mpsc::channel();
        let family = font.family;
        let model = font.model;
        self.font_download = Some(FontDownload {
            slot,
            family,
            result,
        });
        self.font_download_error = None;
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let result = model.ensure(&|_, _| {}).and_then(|dir| {
                fonts::add_downloaded(&dir);
                if fonts::families().is_some_and(|fams| {
                    fams.iter()
                        .any(|f| f.name.eq_ignore_ascii_case(family) && f.fits(true))
                }) {
                    Ok(())
                } else {
                    Err(format!("{family} could not be loaded"))
                }
            });
            let _ = send.send(result);
            ctx.request_repaint();
        });
    }

    fn geometry(&self, area: Rect) -> Geometry {
        geometry(&self.settings, area)
    }

    /// The family chosen for `slot`, else the default; a Korean book has
    /// serif and sans-serif choices of its own.
    fn font_choice(&self, fams: &[fonts::FamilyInfo], slot: FontSlot) -> String {
        self.font_setting(slot)
            .clone()
            .unwrap_or_else(|| match slot {
                FontSlot::Kai => fonts::default_kai(fams, self.traditional),
                _ if self.epub.korean => fonts::default_korean(fams, slot == FontSlot::Serif),
                _ => fonts::default_choice(fams, slot == FontSlot::Serif, self.traditional),
            })
    }

    /// The setting `slot` is chosen in (a Korean book's own for serif and
    /// sans-serif).
    fn font_setting(&self, slot: FontSlot) -> &Option<String> {
        let s = &self.settings;
        match (slot, self.epub.korean) {
            (FontSlot::Serif, false) => &s.serif,
            (FontSlot::Sans, false) => &s.sans,
            (FontSlot::Serif, true) => &s.ko_serif,
            (FontSlot::Sans, true) => &s.ko_sans,
            (FontSlot::Kai, _) => &s.kai,
        }
    }

    fn font_setting_mut(&mut self, slot: FontSlot) -> &mut Option<String> {
        let korean = self.epub.korean;
        let s = &mut self.settings;
        match (slot, korean) {
            (FontSlot::Serif, false) => &mut s.serif,
            (FontSlot::Sans, false) => &mut s.sans,
            (FontSlot::Serif, true) => &mut s.ko_serif,
            (FontSlot::Sans, true) => &mut s.ko_sans,
            (FontSlot::Kai, _) => &mut s.kai,
        }
    }

    fn step(&self, g: &Geometry) -> usize {
        if g.spread { 2 } else { 1 }
    }

    /// Advance the layout of chapter `i` if its tree is ready.
    fn layout(
        &mut self,
        ctx: &egui::Context,
        i: usize,
        deadline: std::time::Instant,
    ) -> Option<Arc<ChapterLayout>> {
        if let Some(l) = self.layouts.get(&i) {
            return Some(l.clone());
        }
        let ch = self.chapter(i)?;
        let params = self.params.clone()?;
        if self
            .layout_work
            .as_ref()
            .is_none_or(|(spine, _)| *spine != i)
        {
            self.layout_work = Some((i, layout::LayoutWork::default()));
        }
        let (_, work) = self.layout_work.as_mut().unwrap();
        let l = ctx.fonts_mut(|f| work.advance(&ch, &params, f, &mut self.images, Some(deadline)));
        let Some(l) = l else {
            ctx.request_repaint();
            return None;
        };
        self.layout_work = None;
        let l = Arc::new(l);
        self.layouts.insert(i, l.clone());
        // Keep the open chapter and its neighbours.
        let keep = self.spine;
        self.layouts
            .retain(|k, _| (*k as isize - keep as isize).abs() <= 2);
        Some(l)
    }

    fn go_chapter(&mut self, i: usize, target: Target) {
        self.turned_at = self.now;
        let spine = i.min(self.epub.spine.len() - 1);
        if self.spine != spine {
            self.selection = None;
            self.selection_anchor = None;
        }
        self.spine = spine;
        self.want.store(self.spine, Ordering::Relaxed);
        match &target {
            Target::Offset(o) | Target::ReflowSrc { offset: o, .. } => {
                self.offset = *o;
                if self.peek.is_none() {
                    self.last_valid_pos = Position { spine, offset: *o };
                }
            }
            Target::Src(_) | Target::Anchor(_) | Target::Last => {}
        }
        self.target = Some(target);
    }

    /// Today's goal was met (since last asked).
    pub fn take_goal_cheer(&mut self) -> Option<GoalCheer> {
        self.stats.cheer.take()
    }

    /// Something is said for `secs`: read aloud waits until it is over.
    pub fn pause_for(&mut self, secs: f64) {
        self.tts.pause_until(crate::reading_stats::now() + secs);
    }

    /// The book was just finished (paged past its end), the first time.
    pub fn take_finished(&mut self) -> bool {
        std::mem::take(&mut self.finished)
    }

    /// The book is Korean: read, not analysed.
    pub fn is_korean(&self) -> bool {
        self.epub.korean
    }

    pub fn book_id(&self) -> &str {
        &self.book_id
    }

    /// The last chapter is shown.
    pub fn on_last_chapter(&self) -> bool {
        self.spine + 1 >= self.epub.spine.len()
    }

    /// The search sidebar and, while a result is shown, the Back bar.
    fn search_frame(&mut self, ctx: &egui::Context, th: &Theme) {
        let Some(area) = self.page_area else { return };
        let w = self.search.width;
        if let Some(search::Action::Go(h)) =
            self.search.ui(ctx, area, th, &self.chapter_names, self.now)
        {
            self.search_go(h);
        }
        if self.search.width != w {
            self.settings.search_width = self.search.width;
            self.dirty = true;
        }
        if self.search.keep_open != self.settings.search_keep_open {
            self.settings.search_keep_open = self.search.keep_open;
            self.dirty = true;
        }
        if self.peek.is_some() {
            self.back_bar(ctx, area, th);
        }
    }

    /// Show a search result's page: reading stays where it was (the first
    /// result's peek keeps the place for all that follow).
    fn search_go(&mut self, h: search::Hit) {
        if self.peek.is_none() {
            self.peek = Some(self.persistent_position());
        }
        self.close_dict_next = true;
        self.selection = None;
        self.selection_anchor = None;
        self.forward = true;
        self.go_chapter(h.spine, Target::Src(h.range.start));
        self.search_hit = Some((h.spine, h.range));
        // Out of the way of the page, unless kept open; Ctrl+F or 🔍 brings
        // it back.
        if !self.search.keep_open {
            self.search.close();
        }
    }

    /// Back to where reading was.
    fn peek_back(&mut self) {
        let Some(p) = self.peek.take() else { return };
        self.tracker.jumped();
        self.search_hit = None;
        self.close_dict_next = true;
        self.forward = false;
        self.go_chapter(p.spine, Target::Offset(p.offset));
    }

    /// Read on from the result shown: it becomes the place (a jump: no
    /// characters count for it).
    fn peek_keep(&mut self) {
        if self.peek.take().is_some() {
            // A jump: the next place seen only moves the tracker's base
            // (pages turned while the result was shown don't count).
            self.tracker.jumped();
            self.search_hit = None;
            if matches!(
                self.target,
                Some(Target::Last | Target::Anchor(_) | Target::Src(_))
            ) {
                self.position_needs_save = true;
            } else {
                self.sync_position(true);
            }
        }
    }

    /// "← Back to where you were", over the top of the pages.
    fn back_bar(&mut self, ctx: &egui::Context, area: Rect, th: &Theme) {
        let Some(p) = self.peek else { return };
        let label = self
            .chapter_names
            .get(p.spine)
            .filter(|l| !l.is_empty())
            .cloned();
        let (mut back, mut keep, mut find) = (false, false, false);
        let (pivot, at) = (
            egui::Align2::CENTER_TOP,
            pos2(area.center().x, area.top() + 8.0),
        );
        let shown = egui::Area::new(egui::Id::unique("reader-back-bar"))
            .order(egui::Order::Middle)
            .pivot(pivot)
            .fixed_pos(at)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(th.bar)
                    .stroke(egui::Stroke::new(1.0, th.muted.gamma_multiply(0.5)))
                    .corner_radius(8)
                    .inner_margin(egui::Margin::symmetric(10, 6))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let text = match &label {
                                Some(l) => format!("Back to where you were ({l})"),
                                None => "Back to where you were".to_owned(),
                            };
                            ui.visuals_mut().override_text_color = Some(th.text);
                            back = ui
                                .button(icons::text(ctx, icons::ARROW_LEFT, &text, 14.0))
                                .on_hover_text("Your reading place, time and stats didn't move (Esc)")
                                .clicked();
                            keep = ui
                                .button(RichText::new("Keep reading here").color(th.text))
                                .on_hover_text("Make this your reading place (counts as a jump: no characters)")
                                .clicked();
                            find = ui
                                .button(icons::text(ctx, icons::MAGNIFYING_GLASS, "", 14.0))
                                .on_hover_text(self.shortcuts.hint(ctx, crate::shortcuts::ReaderAction::Search, "Show search results"))
                                .clicked();
                        });
                    });
            });
        #[cfg(test)]
        {
            self.probe.back_bar = Some(shown.response.rect);
        }
        #[cfg(not(test))]
        let _ = shown;
        if back {
            self.peek_back();
        } else if keep {
            self.peek_keep();
        }
        if find {
            self.search.show();
        }
    }

    /// The app's known words (for marking words on the pages), each frame.
    pub fn set_known(&mut self, known: Option<&Arc<hanstat::anki::Knowledge>>) {
        self.words.set_known(known);
        self.popup_words.set_known(known);
    }

    /// The words in Anki alone, each frame (`None`: not used), for the marks
    /// on the pages; `pending`: the collection is still being read.
    pub fn set_anki(&mut self, anki: Option<&Arc<hanstat::anki::Knowledge>>, pending: bool) {
        self.words.set_anki(anki, pending);
        self.popup_words.set_anki(anki, pending);
    }

    /// The app hasn't given the book's word data yet
    /// ([`Self::set_word_setup`]): for the marks, and for the popup's words
    /// no dictionary has.
    pub fn wants_word_setup(&self) -> bool {
        self.words.wants_setup(self.settings.words.mode)
            || (self.popup_words_wanted && self.popup_words.needs_setup())
    }

    pub fn set_word_setup(&mut self, s: WordSetup) {
        self.popup_words.set_setup(s.clone());
        self.words.set_setup(s);
    }

    /// The app's forced words changed: the pages are cut again with them.
    pub fn set_user_words(&mut self, words: &[String]) {
        self.words.set_user_words(words);
        self.popup_words.set_user_words(words);
    }

    /// The popup is in use: its words are cut around `range` of the
    /// chapter shown (the pages, or the lines, shown).
    fn want_popup_words(&mut self, app_dict: &mut AppDict, range: std::ops::Range<u32>) {
        if !app_dict.popup_mut().is_some_and(|d| d.has_terms()) || range.is_empty() {
            return;
        }
        self.popup_words_wanted = true;
        if self.popup_words.run() {
            self.popup_words.want(self.spine, range);
        }
    }

    /// The book's word around character `src` of the chapter shown, as the
    /// popup's words cut it.
    #[cfg(test)]
    fn popup_word(&self, src: u32) -> Option<std::ops::Range<u32>> {
        self.popup_words.word_around(self.spine, src)
    }

    /// [`Reader::popup_word`], with where the words after it end (for words
    /// written apart).
    fn popup_word_here(&self, src: u32) -> Option<words::WordHere> {
        self.popup_words.word_here(self.spine, src)
    }

    /// Information needed by [`AppDict::finish_frame`] after the reader (and
    /// any app-level Settings window over it) has drawn.
    pub(crate) fn finish_dict(&self, ctx: &egui::Context, app_dict: &mut AppDict) {
        app_dict.finish_frame(
            ctx,
            Some(&self.shortcuts),
            self.allow_screen_lookup,
            self.page_layer,
            self.params.as_ref(),
        );
    }

    /// The notice's button was clicked (since last asked).
    pub fn take_notice_click(&mut self) -> bool {
        std::mem::take(&mut self.notice_clicked)
    }

    fn next(&mut self, g: &Geometry) {
        let Some(l) = self.layouts.get(&self.spine) else {
            return;
        };
        self.forward = true;
        self.turned_at = self.now;
        self.tracker.turned();
        let step = self.step(g);
        if self.page + step < l.pages.len() {
            self.page += step;
            self.offset = l.page_offset(self.page);
            self.sync_position(false);
            return;
        }
        if self.spine + 1 < self.epub.spine.len() {
            self.go_chapter(self.spine + 1, Target::Offset(0));
            if self.peek.is_none() {
                self.sync_position(true);
            }
        } else if self.peek.is_none() {
            self.stats_finish();
        }
    }

    fn prev(&mut self, g: &Geometry) {
        let Some(l) = self.layouts.get(&self.spine) else {
            return;
        };
        self.forward = false;
        self.turned_at = self.now;
        self.tracker.turned();
        let step = self.step(g);
        if self.page >= step {
            self.page -= step;
            self.offset = l.page_offset(self.page);
            self.sync_position(false);
            return;
        }
        if self.spine > 0 {
            self.go_chapter(self.spine - 1, Target::Last);
            if self.peek.is_none() {
                self.position_needs_save = true;
            }
        }
    }

    fn follow(&mut self, path: &str, fragment: Option<String>) {
        if let Some(i) = self.epub.spine.iter().position(|p| p == path) {
            self.forward = true;
            let target = fragment.map_or(Target::Offset(0), Target::Anchor);
            let is_offset = matches!(target, Target::Offset(_));
            self.go_chapter(i, target);
            if self.peek.is_none() {
                if is_offset {
                    self.sync_position(true);
                } else {
                    self.position_needs_save = true;
                }
            }
        }
    }

    /// The table of contents entry the reader is in.
    fn toc_label(&self) -> Option<&str> {
        self.toc_current().map(|i| self.toc_labels[i].as_str())
    }

    /// The index of the table of contents entry the reader is in.
    fn toc_current(&self) -> Option<usize> {
        let mut best = None;
        for (i, e) in self.epub.toc.iter().enumerate() {
            if e.spine > self.spine {
                break;
            }
            if e.spine == self.spine
                && let Some(f) = &e.fragment
            {
                if self.settings.view_mode == vn::ViewMode::VisualNovel {
                    if let Some(vn_ch) = self
                        .vn
                        .cached_chapter(self.spine, self.settings.vn.slice_opts())
                        && vn_ch.slide_of_anchor(f).is_some_and(|s| s > self.vn.slide)
                    {
                        break;
                    }
                } else if self.settings.view_mode == vn::ViewMode::Scroll {
                    if let Some(l) = self.layouts.get(&self.spine)
                        && l.flow_y_of_anchor(f)
                            .is_some_and(|y| y > self.scroll_state.y + 4.0)
                    {
                        break;
                    }
                } else if let Some(l) = self.layouts.get(&self.spine)
                    && l.page_of_anchor(f).is_some_and(|p| p > self.page)
                {
                    break;
                }
            }
            best = Some(i);
        }
        best
    }

    /// Each contents entry's length in characters (letters, digits and
    /// Chinese characters): from where it starts to where the next one does.
    /// `None` until every chapter is built.
    fn toc_lengths(&self) -> Option<Vec<usize>> {
        if self.chapters_built.load(Ordering::Acquire) < self.epub.spine.len() {
            return None;
        }
        let c = self.chapters.lock().unwrap();
        let mut before = Vec::with_capacity(c.len() + 1);
        let mut total = 0usize;
        for ch in c.iter() {
            before.push(total);
            total += ch.as_ref()?.han_len as usize;
        }
        // In Chinese characters, as the bottom bar and reading stats count.
        let at = |e: &epub::TocEntry| -> usize {
            let ch = c[e.spine].as_ref().unwrap();
            let within = e
                .fragment
                .as_ref()
                .and_then(|f| ch.anchors.iter().find(|(id, ..)| id == f))
                .map_or(0, |(_, _, n)| (*n).min(ch.han_len) as usize);
            before[e.spine] + within
        };
        let starts: Vec<usize> = self.epub.toc.iter().map(at).collect();
        Some(
            (0..starts.len())
                .map(|i| {
                    starts
                        .get(i + 1)
                        .copied()
                        .unwrap_or(total)
                        .saturating_sub(starts[i])
                })
                .collect(),
        )
    }

    /// The share of the book before the current page, once every chapter is read.
    fn progress(&self) -> Option<f32> {
        if let Some((before, lens, total)) = &self.text_totals {
            let here = lens.get(self.spine).map_or(0, |&n| self.offset.min(n));
            return (*total > 0).then(|| (before[self.spine] + here) as f32 / *total as f32);
        }
        if self.chapters_built.load(Ordering::Acquire) < self.epub.spine.len() {
            return None;
        }
        let c = self.chapters.lock().unwrap();
        let mut total = 0usize;
        let mut before = 0usize;
        for (i, ch) in c.iter().enumerate() {
            let n = ch.as_ref()?.text_len;
            total += n;
            if i < self.spine {
                before += n;
            }
        }
        let here = c[self.spine]
            .as_ref()
            .map_or(0, |ch| self.offset.min(ch.text_len));
        (total > 0).then(|| (before + here) as f32 / total as f32)
    }

    fn selected_text(&self) -> Option<String> {
        let (range, ch) = (self.selection.as_ref()?, self.chapter(self.spine)?);
        Some(
            ch.chars[range.start as usize..range.end as usize]
                .iter()
                .map(|&c| if c == '\0' { '\n' } else { c })
                .collect(),
        )
    }

    fn show_status(&mut self, ctx: &egui::Context, message: &'static str) {
        self.status_message = Some((message, self.now + 2.5));
        ctx.request_repaint();
    }

    fn copy_selection(&mut self, ctx: &egui::Context) {
        if let Some(text) = self.selected_text() {
            ctx.copy_text(text);
            self.show_status(ctx, "Selection copied");
        }
    }

    fn show_text_menu(
        &mut self,
        response: &egui::Response,
        id: egui::Id,
        change: Option<egui::SetOpenCommand>,
    ) {
        let Some(menu) = self.text_menu else { return };
        let has_selection = self.selection.is_some();
        let can_translate = hanstat::llm::supported() && (has_selection || menu.sentence.is_some());
        let translate_label = if has_selection {
            "Translate selection"
        } else {
            "Translate sentence"
        };
        let translate_disabled_tip = if !hanstat::llm::supported() {
            "Local translation is not available on this platform"
        } else {
            "Point at a sentence or select text to translate"
        };
        let (play, translate, export_quote) = egui::Popup::menu(response)
            .id(id)
            .open_memory(change)
            .at_position(menu.position)
            .show(|ui| {
                let copy = ui
                    .add_enabled(has_selection, egui::Button::new("Copy"))
                    .on_disabled_hover_text("Select some text to copy");
                let play = ui
                    .add_enabled(menu.target.is_some(), egui::Button::new("Play from here"))
                    .on_disabled_hover_text("Point at a sentence to start playback there");
                let translate = ui
                    .add_enabled(can_translate, egui::Button::new(translate_label))
                    .on_disabled_hover_text(translate_disabled_tip);
                #[cfg(test)]
                {
                    self.probe.text_menu = [Some(copy.rect), Some(play.rect)];
                }
                if copy.clicked() {
                    self.copy_selection(ui.ctx());
                    ui.close();
                }
                if play.clicked() {
                    ui.close();
                }
                if translate.clicked() {
                    ui.close();
                }
                let mut export = false;
                if has_selection {
                    ui.separator();
                    let btn =
                        ui.button(icons::text(ui.ctx(), icons::IMAGE, "Export as PNG…", 14.0));
                    if btn.clicked() {
                        export = true;
                        ui.close();
                    }
                }
                (play.clicked(), translate.clicked(), export)
            })
            .map_or((false, false, false), |menu| menu.inner);
        if play && let Some(spot) = menu.target {
            self.peek_keep();
            self.tts.play_from(spot.spine, spot.src, &self.tts_settings);
        }
        if translate {
            let range = self
                .selection
                .clone()
                .or_else(|| menu.sentence.map(|(a, b)| a..b));
            if let Some(range) = range
                && let Some(ch) = self.chapter(self.spine)
            {
                let sentences = tts::sentences_of(&ch);
                if let Some(req) =
                    translate::build_request(&ch, self.spine, range, &sentences, menu.position)
                {
                    self.close_dict_next = true;
                    self.translator.start(req, &response.ctx);
                }
            }
        }
        if export_quote && let Some(text) = self.selected_text() {
            let direction = self
                .settings
                .quote_direction
                .unwrap_or_else(|| quote::TextDirection::from_vertical(self.settings.vertical));
            self.quote_export = Some(quote::QuoteDialog::new(
                text,
                self.epub.title.clone(),
                self.epub.author.clone(),
                self.settings.quote_layout,
                direction,
                self.settings.quote_theme.clone(),
                self.settings.quote_font.clone(),
                self.settings.quote_title_font.clone(),
            ));
        }
    }

    /// Draw the reader. `false` once it is closed.
    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        app_dict: &mut AppDict,
        app_settings_open: &mut bool,
    ) -> bool {
        use std::time::{Duration, Instant};
        let frame_start = Instant::now();
        let ctx = ui.ctx().clone();
        let now = ctx.input(|i| i.time);
        self.now = now;
        let atlas_epoch = fonts::atlas_epoch_read(&ctx);
        if self
            .font_atlas_epoch
            .is_some_and(|prev| prev != atlas_epoch)
        {
            self.invalidate_layouts();
        }
        self.font_atlas_epoch = Some(atlas_epoch);
        let th = theme::get(&ctx);
        let th: &Theme = &th;
        self.sync_chapter_totals();
        self.images.next_frame();
        self.images.poll(&ctx);
        app_dict.ensure_init(&ctx);
        app_dict.set_book(&self.epub.title);
        app_dict.poll(&ctx);
        if !self.korean_default_asked {
            self.korean_default_asked = app_dict.korean_book_open();
        }
        if std::mem::take(&mut self.close_dict_next) {
            app_dict.close();
        }
        if let Some(dict) = app_dict.popup_mut() {
            for w in dict.cards.take_added() {
                self.words.add_new(&w);
                self.popup_words.add_new(&w);
            }
        }
        self.translator.poll();
        self.translator.anchor = None;
        self.tts.poll(&self.tts_settings);
        // Anki cards' audio is said by read aloud's voice (with downloaded
        // DuChinese native audio used for sentences when available): the key
        // is looked for once cards with audio are set up, and the voice handed
        // over while the popup is open (its + sends it with the note to make).
        if let Some(dict) = app_dict.popup_mut()
            && dict.cards.shown()
            && dict.cards.cfg.ready(self.epub.korean)
            && dict.cards.wants_audio(self.epub.korean)
        {
            if self.tts_settings.source == tts::Source::Azure
                && (dict.cards.wants_word_audio(self.epub.korean)
                    || !self.tts.card_du_active_at(self.spine, &self.tts_settings))
            {
                self.tts.prepare_key();
            }
            if dict.is_open() {
                dict.cards.voice = self.tts.card_voice(&self.tts_settings);
                dict.cards.du_audio = self.tts.card_du_audio(&self.tts_settings);
            }
        }
        // Dictionaries dropped on the reader are imported.
        let dropped: Vec<std::path::PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip")))
                .collect()
        });
        if !dropped.is_empty() {
            app_dict.import(&ctx, dropped);
            self.requested_preferences = Some(crate::Preferences::Dictionary);
            *app_settings_open = true;
        }
        // A click that closes a popup doesn't also turn the page.
        let child_popup = egui::Popup::is_any_open(&ctx);
        let stats_was_open = self.stats_open;
        let menus_open = child_popup
            || self.settings_open
            || self.stats_open
            || self.tts.panel_open
            || self.tts.local_window_open()
            || self.tts.design_window_open()
            || *app_settings_open
            || app_dict.cards_setup_open()
            || self.quote_export.is_some()
            || self.theme_editor.is_some()
            || self.vn.backlog_open
            || self.error.is_some();
        // A search result shown isn't reading: its time doesn't count.
        self.stats_frame(&ctx, menus_open);
        // Search shortcut (default Ctrl+F), wherever the keys are (the search box too).
        if !*app_settings_open
            && self.theme_editor.is_none()
            && self
                .shortcuts
                .consume(&ctx, crate::shortcuts::ReaderAction::Search)
        {
            self.search.show();
        }
        self.search.poll(now, &ctx);
        let dict_open = app_dict.is_open();
        let translate_open = self.translator.is_open();
        let popup_was_open = menus_open || dict_open || translate_open;
        let text_menu_id = egui::Id::unique("reader-text-menu");
        let text_menu_open = egui::Popup::is_id_open(&ctx, text_menu_id);
        let text_input_busy = text_menu_open || self.selection_anchor.is_some();
        #[cfg(test)]
        {
            self.probe.text_menu = [None; 2];
        }
        // Egui releases text focus before drawing and otherwise sends Escape
        // to each popup. Handle it once so only the front control closes.
        let esc_for_popup =
            popup_was_open && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape));
        if esc_for_popup {
            if child_popup {
                egui::Popup::close_all(&ctx);
            } else if self.text_was_focused || ctx.text_edit_focused() {
                ctx.memory_mut(|m| {
                    if let Some(id) = m.focused() {
                        m.surrender_focus(id);
                    }
                });
            } else if dict_open {
                app_dict.close_top();
            } else if self.error.is_some() {
                self.error = None;
            } else if self.tts.design_window_open() {
                self.tts.close_design_window();
            } else if self.tts.local_window_open() && !self.tts.panel_open {
                self.tts.close_local_window();
            } else if let Some(ed) = self.theme_editor.take() {
                let egui_theme = self.prev_style.as_ref().map_or(ctx.theme(), |p| p.0);
                apply_theme_by_id(&ctx, egui_theme, &ed.original_theme_id);
            } else if self.quote_export.is_some() {
                self.quote_export = None;
            } else if self.vn.backlog_open {
                self.vn.backlog_open = false;
            } else if app_dict.cards_setup_open() {
                app_dict.close_cards_setup();
            } else if *app_settings_open {
                *app_settings_open = false;
            } else if self.tts.panel_open {
                self.tts.panel_open = false;
            } else if self.stats_open {
                self.stats_open = false;
            } else if self.settings_open {
                self.settings_open = false;
            } else if translate_open {
                self.translator.close();
            }
        }
        // When a screen-lookup popup is open over a reader window/panel (e.g.
        // Search sidebar, VN backlog, Settings), handle click/scroll/keys for it.
        if app_dict
            .popup_mut()
            .is_some_and(|p| p.screen_origin().is_some())
        {
            app_dict.handle_input_outside_reader(
                &ctx,
                self.text_was_focused || ctx.text_edit_focused(),
                child_popup,
            );
        }
        if self.stats_open
            && !child_popup
            && !ctx.text_edit_focused()
            && self
                .shortcuts
                .consume(&ctx, crate::shortcuts::ReaderAction::PauseTiming)
        {
            self.stats_toggle();
        }
        if self.stats_open
            && !child_popup
            && !ctx.text_edit_focused()
            && self
                .shortcuts
                .consume(&ctx, crate::shortcuts::ReaderAction::ToggleStats)
        {
            self.stats_open = false;
        }
        if self.settings_open
            && !child_popup
            && !ctx.text_edit_focused()
            && self
                .shortcuts
                .consume(&ctx, crate::shortcuts::ReaderAction::ToggleSettings)
        {
            self.settings_open = false;
        }
        if self.vn.backlog_open
            && !child_popup
            && !ctx.text_edit_focused()
            && self
                .shortcuts
                .consume(&ctx, crate::shortcuts::ReaderAction::VnBacklog)
        {
            self.vn.backlog_open = false;
        }
        let lookup_key = app_dict.settings.lookup_key;
        let key_held = ctx.input(|i| lookup_key.held(&i.modifiers));
        let mut geom_for_keys: Option<Geometry> = self.last_geom;

        let bar_frame = egui::Frame::new().fill(th.bar).inner_margin(BAR_MARGIN);
        #[cfg(test)]
        {
            self.probe.aa = None;
            self.probe.bar = None;
            self.probe.back_bar = None;
        }
        let r = egui::Panel::top("reader-bar")
            .frame(bar_frame)
            .show(ui, |ui| {
                crate::window_frame::title_bar(ui, bar_frame.inner_margin.sum() * 0.5);
                self.bar(ui, th, app_dict, app_settings_open)
            });
        #[cfg(test)]
        {
            self.probe.bar = Some(r.response.rect);
        }
        let (mut open, play_page) = r.inner;

        self.page_layer = None;
        self.allow_screen_lookup = !text_input_busy && self.selection_anchor.is_none();
        egui::CentralPanel::no_frame().show(ui, |ui| {
            self.page_layer = Some(ui.layer_id());
            let area = ui.max_rect();
            self.page_area = Some(area);
            ui.painter().rect_filled(area, 0.0, th.desk);
            if self.settings.view_mode == vn::ViewMode::VisualNovel {
                self.show_vn(
                    ui,
                    &ctx,
                    th,
                    area,
                    now,
                    menus_open,
                    popup_was_open,
                    text_input_busy,
                    lookup_key,
                    key_held,
                    text_menu_id,
                    text_menu_open,
                    play_page,
                    app_dict,
                );
                return;
            }
            if self.settings.view_mode == vn::ViewMode::Scroll {
                self.show_scroll(
                    ui,
                    &ctx,
                    th,
                    area,
                    now,
                    menus_open,
                    popup_was_open,
                    text_input_busy,
                    lookup_key,
                    key_held,
                    text_menu_id,
                    text_menu_open,
                    play_page,
                    app_dict,
                );
                return;
            }
            let g = self.geometry(area);
            geom_for_keys = Some(g);
            // While the window is being resized, the pages laid out before stay
            // until it settles.
            if self.last_geom.is_some_and(|l| l.content != g.content) {
                self.resized_at = now;
            }
            self.last_geom = Some(g);
            let Some(fonts) = self.fonts_ready(&ctx) else {
                centered_note(ui, area, "Loading fonts…");
                return;
            };
            let atlas_epoch = fonts::atlas_epoch(&ctx);
            if self
                .font_atlas_epoch
                .is_some_and(|prev| prev != atlas_epoch)
            {
                self.invalidate_layouts();
            }
            self.font_atlas_epoch = Some(atlas_epoch);
            let params = Params {
                base: self.settings.size,
                content_w: g.content.x,
                page_h: g.content.y,
                line_spacing: self.settings.line_spacing,
                paragraph_spacing: self.settings.paragraph_spacing,
                squeeze_punct: self.settings.squeeze_punct,
                latin_gap: self.settings.latin_gap,
                fonts,
                serif_default: !self.settings.sans_default,
                text: th.ink,
                link: th.accent,
                rule: th.muted,
                page: th.page,
                dark: th.dark,
                vertical: self.settings.vertical,
                popup: None,
                ko_breaks: self.settings.ko_breaks,
                ko_indent: self.settings.ko_indent,
            };
            // Not while a slider or the window edge is being dragged (toggling
            // horizontal/vertical switches immediately).
            let mode_flipped = self
                .params
                .as_ref()
                .is_some_and(|p| p.vertical != params.vertical);
            let settled = mode_flipped
                || (now - self.resized_at > 0.15
                    && !text_input_busy
                    && !ctx.input(|i| i.pointer.any_down()))
                || self.layouts.is_empty();
            if self.params.as_ref() != Some(&params) {
                if settled {
                    self.params = Some(params);
                    self.invalidate_layouts();
                    self.drawn = Some(g);
                } else {
                    ctx.request_repaint_after(std::time::Duration::from_millis(160));
                }
            } else {
                if self.drawn.is_some_and(|d| d.spread != g.spread) && self.target.is_none() {
                    self.target = Some(self.reflow_target());
                }
                self.drawn = Some(g);
            }
            let g = self.drawn.unwrap_or(g);
            geom_for_keys = Some(g);
            let Some(l) = self.layout(&ctx, self.spine, Instant::now() + Duration::from_millis(4)) else {
                centered_note(ui, area, "Opening…");
                return;
            };
            let step = self.step(&g);
            if let Some(t) = self.target.take() {
                if l.pages.is_empty() {
                    // Nothing to show here: skip in the direction of travel.
                    let n = self.epub.spine.len();
                    if self.forward && self.spine + 1 < n {
                        self.go_chapter(self.spine + 1, Target::Offset(0));
                        if self.peek.is_none() {
                            self.position_needs_save = true;
                        }
                    } else if !self.forward && self.spine > 0 {
                        self.go_chapter(self.spine - 1, Target::Last);
                        if self.peek.is_none() {
                            self.position_needs_save = true;
                        }
                    }
                    ctx.request_repaint();
                    return;
                }
                self.page = match &t {
                    Target::Offset(o) => l.page_of_offset(*o),
                    Target::ReflowSrc { offset, src } => l
                        .page_of_src(*src)
                        .unwrap_or_else(|| l.page_of_offset(*offset)),
                    Target::Src(s) => l.page_of_src(*s).unwrap_or(l.pages.len() - 1),
                    Target::Anchor(a) => l.page_of_anchor(a).unwrap_or(0),
                    Target::Last => l.pages.len() - 1,
                };
                self.page -= self.page % step;
                self.offset = match t {
                    Target::Offset(o) | Target::ReflowSrc { offset: o, .. } => {
                        o.min(l.text_total)
                    }
                    Target::Src(_) | Target::Anchor(_) | Target::Last => l.page_offset(self.page),
                };
                if self.peek.is_none() {
                    let flush = std::mem::take(&mut self.position_needs_save);
                    self.sync_position(flush);
                }
            }
            self.page = self.page.min(l.pages.len().saturating_sub(1));
            self.page -= self.page % step;
            self.stats_place(&l, step);
            self.tts.page_src = l.page_first_src(self.page).unwrap_or(0);
            self.tts.page_end = l.page_first_src(self.page + step).unwrap_or(u32::MAX);
            if play_page {
                self.peek_keep();
                let src = l.page_first_src(self.page).unwrap_or(0);
                self.tts.play_from(self.spine, src, &self.tts_settings);
            }
            let resp = ui.interact(
                area,
                egui::Id::unique("reader-page"),
                egui::Sense::click_and_drag(),
            );
            let primary_click = resp.clicked_by(egui::PointerButton::Primary);
            let secondary_click = resp.clicked_by(egui::PointerButton::Secondary);
            let spoken_chapter = if self.peek.is_none()
                && !text_input_busy
                && !resp.is_pointer_button_down_on()
                && !primary_click
                && !secondary_click
            {
                self.follow_reading(&l, step, &ctx)
            } else {
                None
            };
            let reading = self
                .tts
                .at()
                .filter(|(sp, _)| *sp == self.spine)
                .map(|(_, r)| r);
            let label = self.toc_label().map(str::to_owned);
            // Where each page's text is drawn: (page, flow → screen offset, clip).
            let sides: Vec<(usize, Vec2, Rect)> = (0..step)
                .filter_map(|side| {
                    let idx = self.page + side;
                    if idx >= l.pages.len() {
                        return None;
                    }
                    let origin = g.pages[side].min + g.inset;
                    let mut off = origin.to_vec2();
                    if l.pages[idx].center {
                        if l.vertical {
                            off.x -= ((g.content.x - l.page_height(idx)) / 2.0).max(0.0);
                        } else {
                            off.y += ((g.content.y - l.page_height(idx)) / 2.0).max(0.0);
                        }
                    }
                    let off = off + l.page_shift(idx);
                    Some((idx, off, Rect::from_min_size(origin, g.content).expand(4.0)))
                })
                .collect();
            if self
                .selection
                .as_ref()
                .is_some_and(|range| !sides.iter().any(|(idx, _, _)| l.shows_text(*idx, range)))
            {
                self.selection = None;
            }
            let hit_text = |p: Pos2| {
                sides.iter().find_map(|&(idx, off, clip)| {
                    clip.contains(p)
                        .then(|| l.char_at(idx, p - off))
                        .flatten()
                        .map(|src| (src, idx, off))
                })
            };
            let hit_link = |p: Pos2| {
                sides.iter().find_map(|&(idx, off, _)| {
                    l.page_links(idx)
                        .find(|link| link.rect.translate(off).contains(p))
                        .map(|link| link.target)
                })
            };
            let hit_spoiler = |p: Pos2| {
                sides.iter().find_map(|&(idx, off, clip)| {
                    clip.contains(p)
                        .then(|| {
                            l.page_spoilers(idx)
                                .find(|s| s.rect.translate(off).contains(p))
                                .map(|s| s.id)
                        })
                        .flatten()
                })
            };
            let spine = self.spine;
            let primary = egui::PointerButton::Primary;
            if !popup_was_open
                && resp.is_pointer_button_down_on()
                && let Some(p) = ctx.input(|i| {
                    i.pointer
                        .button_pressed(primary)
                        .then(|| i.pointer.press_origin())
                        .flatten()
                })
                && !hit_spoiler(p).is_some_and(|id| !self.revealed_spoilers.contains(&(spine, id)))
                && let Some((_, idx, off)) = hit_text(p)
            {
                self.selection_anchor = l.caret_near(idx, p - off);
                resp.request_focus();
            }
            let dragged = resp.dragged_by(primary);
            if let Some(anchor) = self.selection_anchor
                && (dragged || resp.drag_stopped_by(primary))
                && let Some(p) = resp.interact_pointer_pos()
                && let Some((_, end)) = sides
                    .iter()
                    .filter_map(|&(idx, off, clip)| {
                        let distance = (p.x - p.x.clamp(clip.left(), clip.right())).abs();
                        l.caret_near(idx, p - off).map(|end| (distance, end))
                    })
                    .min_by(|a, b| a.0.total_cmp(&b.0))
            {
                self.selection = (anchor != end).then(|| anchor.min(end)..anchor.max(end));
            }
            if !ctx.input(|i| i.pointer.button_down(primary)) {
                self.selection_anchor = None;
            }
            let had_selection = self.selection.is_some();
            if primary_click && !popup_was_open {
                self.selection = None;
            }
            let menu_position = if secondary_click && !menus_open && !text_input_busy {
                ctx.input(|i| {
                    i.events.iter().rev().find_map(|event| match event {
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Secondary,
                            pressed: false,
                            ..
                        } => Some(*pos),
                        _ => None,
                    })
                })
                .filter(|&p| {
                    (hit_text(p).is_some()
                        && !hit_spoiler(p)
                            .is_some_and(|id| !self.revealed_spoilers.contains(&(spine, id))))
                        || (self.selection.is_some()
                            && g.pages[..sides.len()].iter().any(|page| page.contains(p)))
                })
            } else {
                None
            };
            if let Some(p) = menu_position {
                app_dict.close();
                let hit_sentence = hit_text(p).and_then(|(src, _, _)| {
                    let ch = self.chapter(self.spine)?;
                    let sentences = tts::sentences_of(&ch);
                    let sentence = sentences.get(tts::sentence_at(&sentences, src))?;
                    sentence.contains(&src).then_some(sentence.clone())
                });
                let target = hit_sentence.as_ref().map(|s| popup::Spot {
                    spine: self.spine,
                    src: s.start,
                });
                let sentence = hit_sentence.map(|s| (s.start, s.end));
                self.text_menu = Some(TextMenu {
                    position: p,
                    target,
                    sentence,
                });
            }
            if menu_position.is_some() || text_menu_open {
                let change = if menu_position.is_some() {
                    Some(egui::SetOpenCommand::Bool(true))
                } else if primary_click {
                    Some(egui::SetOpenCommand::Bool(false))
                } else {
                    None
                };
                self.show_text_menu(&resp, text_menu_id, change);
            } else if self.selection.is_some()
                && !ctx.text_edit_focused()
                && ctx.input(|i| i.events.contains(&egui::Event::Copy))
            {
                self.copy_selection(&ctx);
            }
            if self.text_menu.is_some() && !egui::Popup::is_id_open(&ctx, text_menu_id) {
                self.text_menu = None;
            }
            let mut hovered_blurred_spoiler: Option<u32> = None;
            if !popup_was_open && menu_position.is_none() {
                if dragged && self.selection_anchor.is_some() {
                    ctx.set_cursor_icon(egui::CursorIcon::Text);
                } else if let Some(p) = resp.hover_pos() {
                    if hit_link(p).is_some() {
                        ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                    } else if let Some(id) = hit_spoiler(p)
                        .filter(|&id| !self.revealed_spoilers.contains(&(spine, id)))
                    {
                        hovered_blurred_spoiler = Some(id);
                        ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                    } else if hit_text(p).is_some() {
                        ctx.set_cursor_icon(egui::CursorIcon::Text);
                    }
                }
            }
            // The word under the pointer, with the lookup key held: looked up
            // before the pages are drawn, so its highlight shows this frame.
            if key_held
                && !menus_open
                && menu_position.is_none()
                && self.selection_anchor.is_none()
                && let Some(h) = resp.hover_pos()
                && !hit_spoiler(h).is_some_and(|id| !self.revealed_spoilers.contains(&(spine, id)))
                && let Some((src, _, _)) = hit_text(h)
                && let Some(ch) = self.chapter(self.spine)
                && let Some(dict) = app_dict.popup_mut()
            {
                let spot = popup::Spot {
                    spine: self.spine,
                    src,
                };
                let word = self.popup_word_here(src);
                dict.point(spot, &ch, lookup_key, now, &ctx, word);
            }
            // Off the text with the key held: auto-hide's count (the popup
            // itself isn't under `resp`).
            if key_held
                && !menus_open
                && menu_position.is_none()
                && self.selection_anchor.is_none()
                && let Some(h) = resp.hover_pos()
                && hit_text(h).is_none()
                && let Some(dict) = app_dict.popup_mut()
                && !dict.contains(h)
            {
                dict.off_text(now, &ctx);
            }
            if hovered_blurred_spoiler.is_some() {
                resp.clone().on_hover_text_at_pointer("Click to reveal this spoiler");
            }
            #[cfg(test)]
            {
                self.probe.sides = sides.iter().map(|(i, o, _)| (*i, *o)).collect();
            }
            let highlight = app_dict
                .popup_mut()
                .map(|d| d.highlight_spans(self.spine))
                .unwrap_or_default();
            let translated = self.translator.highlight(self.spine);
            let stats_line = self.stats_line(crate::reading_stats::now());
            let marked = self
                .words
                .frame(&self.settings.words)
                .then(|| self.chapter(self.spine))
                .flatten();
            let shown_src = {
                let mut shown = sides
                    .iter()
                    .map(|s| l.page_src(s.0))
                    .filter(|r| !r.is_empty());
                shown.next().map(|first| {
                    let end = shown.next_back().map_or(first.end, |r| r.end);
                    first.start..end
                })
            };
            if let Some(r) = shown_src {
                if marked.is_some() {
                    self.words.want(self.spine, r.clone());
                }
                self.want_popup_words(app_dict, r);
            }
            for side in 0..step {
                let page_rect = g.pages[side];
                draw_page(ui, th, page_rect, side, g.spread);
                let idx = self.page + side;
                let Some(&(_, off, clip)) = sides.iter().find(|s| s.0 == idx) else {
                    continue;
                };
                let items = l.page_render_items(idx);
                let clip_pad = if l.vertical {
                    vec2(0.0, g.inset.y * 0.4)
                } else {
                    vec2(g.inset.x * 0.5, 0.0)
                };
                let painter = ui.painter_at(clip.expand2(clip_pad));
                let ppp = ctx.pixels_per_point();
                let hl_pad = if l.vertical {
                    vec2(0.0, 1.0)
                } else {
                    vec2(1.0, 0.0)
                };
                let mut marks = marked.as_ref().and_then(|ch| {
                    self.words
                        .page(th, &l, ch, spine, idx, off, ppp)
                });
                if let Some(r) = &reading {
                    for r in l.char_rects(idx, r.clone()) {
                        painter.rect_filled(
                            r.translate(off).expand2(hl_pad),
                            3.0,
                            th.reading(),
                        );
                    }
                }
                for span in &highlight {
                    for r in l.char_rects(idx, span.clone()) {
                        let r = r.translate(off);
                        painter.rect_filled(r.expand2(hl_pad), 3.0, th.highlight());
                        if let Some(dict) = app_dict.popup_mut() {
                            dict.anchor = Some(dict.anchor.map_or(r, |a| a.union(r)));
                        }
                    }
                }
                if let Some(range) = &translated {
                    for r in l.char_rects(idx, range.clone()) {
                        let r = r.translate(off);
                        painter.rect_filled(r.expand2(hl_pad), 3.0, th.highlight());
                        self.translator.anchor =
                            Some(self.translator.anchor.map_or(r, |a| a.union(r)));
                    }
                }
                for (i, spoiler) in items {
                    if spoiler.is_some_and(|id| !self.revealed_spoilers.contains(&(spine, id))) {
                        continue;
                    }
                    // The words' marks go over the book's boxes, under its text.
                    if marks.is_some()
                        && !matches!(l.items[i], Item::Fill { .. } | Item::Frame { .. })
                    {
                        painter.extend(marks.take().map(egui::Shape::Mesh));
                    }
                    paint_item(&mut self.images, th, &painter, &l.items[i], off, ppp);
                }
                for s in l.page_spoilers(idx) {
                    if !self.revealed_spoilers.contains(&(spine, s.id)) {
                        paint_spoiler_blur(
                            &painter,
                            th,
                            s,
                            off,
                            l.vertical,
                            hovered_blurred_spoiler == Some(s.id),
                        );
                    }
                }
                if let Some((sp, range)) = &self.search_hit
                    && *sp == self.spine
                {
                    for r in l.char_rects(idx, range.clone()) {
                        painter.rect_filled(r.translate(off).expand2(hl_pad), 3.0, th.search_hit());
                    }
                }
                if let Some(range) = &self.selection {
                    for r in l.char_rects(idx, range.clone()) {
                        painter.rect_filled(r.translate(off), 2.0, ui.visuals().selection.bg_fill);
                    }
                }
                let small = egui::FontId::new((self.settings.size * 0.62).max(11.0), fonts::fixed(&ctx));
                let folio = self.settings.bottom_bar.page_number.then(|| {
                    (
                        egui::Id::unique(("reader-folio", side)),
                        format!("{} / {}", idx + 1, l.pages.len()),
                        format!(
                            "Page {} of {} in this chapter (pages change with the window, page size, text size and margins)",
                            idx + 1,
                            l.pages.len()
                        ),
                    )
                });
                draw_page_header(ui, th, page_rect, g.inset, &small, label.as_deref(), folio);
            }
            // Clicking the session pauses or starts timing, or opens Stats when listening.
            if let Some(line) = &stats_line {
                let small = egui::FontId::new((self.settings.size * 0.62).max(11.0), fonts::fixed(&ctx));
                let parts = Self::draw_stats_line(
                    ui,
                    th,
                    &g,
                    step,
                    line,
                    &small,
                );
                for (i, (r, hover, click)) in parts.into_iter().enumerate() {
                    let sense = if click {
                        egui::Sense::click()
                    } else {
                        egui::Sense::hover()
                    };
                    let id = egui::Id::unique(("reader-stats-line", i));
                    let r = ui.interact(r.expand(3.0), id, sense).on_hover_text(self.stats_hint(&ctx, hover, click));
                    if click && !popup_was_open {
                        if r.hovered() {
                            ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        if r.clicked() {
                            if self.tracker.listening() {
                                self.stats_open = true;
                            } else {
                                self.stats_toggle();
                            }
                        }
                    }
                }
            }
            if primary_click && let Some(p) = resp.interact_pointer_pos() {
                if popup_was_open {
                    self.settings_open = false;
                    self.stats_open = false;
                    self.tts.panel_open = false;
                    app_dict.close();
                    self.translator.close();
                } else if let Some(t) = hit_link(p) {
                    if let Some(ch) = self.chapter(self.spine)
                        && let Some(tree::LinkTarget::Chapter { path, fragment }) =
                            ch.links.get(t as usize).cloned()
                    {
                        self.follow(&path, fragment);
                    }
                } else if let Some(id) = hit_spoiler(p) {
                    let key = (self.spine, id);
                    if !self.revealed_spoilers.contains(&key) {
                        self.revealed_spoilers.insert(key);
                    } else if !had_selection {
                        self.revealed_spoilers.remove(&key);
                    }
                } else if let Some((src, _, _)) = hit_text(p) {
                    if self.tts.active() {
                        self.peek_keep();
                        self.tts.play_from(self.spine, src, &self.tts_settings);
                    }
                } else if self.settings.click_margins {
                    // Only a click beside the pages turns them: left of them
                    // back, right of them forward. On a page, above, below or
                    // in the gutter it does nothing.
                    let left = g.pages[0].left();
                    let right = if g.spread {
                        g.pages[1].right()
                    } else {
                        g.pages[0].right()
                    };
                    if p.x < left {
                        if self.settings.vertical {
                            self.next(&g);
                        } else {
                            self.prev(&g);
                        }
                    } else if p.x > right {
                        if self.settings.vertical {
                            self.prev(&g);
                        } else {
                            self.next(&g);
                        }
                    }
                }
            }
            if let Some((spine, src)) = spoken_chapter {
                self.forward = spine > self.spine;
                self.tracker.turned();
                self.go_chapter(spine, Target::Src(src));
                if self.peek.is_none() {
                    self.position_needs_save = true;
                }
                ctx.request_repaint();
            }
        });

        // Keys and the wheel turn pages.
        // With the dictionary popup open they close it too; the wheel over
        // the popup scrolls it instead.
        let over_dict = ctx
            .pointer_hover_pos()
            .is_some_and(|p| app_dict.contains(p) || self.translator.contains(p));
        let is_vn = self.settings.view_mode == vn::ViewMode::VisualNovel;
        let is_scroll = self.settings.view_mode == vn::ViewMode::Scroll;
        if (is_vn || is_scroll || geom_for_keys.is_some())
            && !ctx.text_edit_focused()
            && !egui::Popup::is_any_open(&ctx)
            && !self.settings_open
            && !menus_open
            && !text_input_busy
            && self.selection_anchor.is_none()
            && !esc_for_popup
        {
            use crate::shortcuts::ReaderAction as RA;
            // With the popup open, scroll keys scroll it and mark-known toggles the first entry.
            if let Some(dict) = app_dict.popup_mut()
                && dict.is_open()
            {
                let down = self.shortcuts.consume(&ctx, RA::PopupScrollDown);
                let up = self.shortcuts.consume(&ctx, RA::PopupScrollUp);
                dict.scroll_lines += down as i32 - up as i32;
                if self.shortcuts.consume(&ctx, RA::MarkKnown) {
                    dict.toggle_first_known();
                }
                if self.shortcuts.consume(&ctx, RA::ForceName) {
                    dict.toggle_first_forced();
                }
            }
            if self.shortcuts.consume(&ctx, RA::PauseTiming) {
                self.stats_toggle();
            }
            if self.shortcuts.consume(&ctx, RA::ToggleSettings) {
                self.settings_open = !self.settings_open;
            }
            if self.shortcuts.consume(&ctx, RA::ToggleStats) {
                self.stats_open = !self.stats_open;
            }
            if is_vn {
                let backlog = self.shortcuts.consume(&ctx, RA::VnBacklog);
                let hide = self.shortcuts.consume(&ctx, RA::VnHideCard);
                let translate = self.shortcuts.consume(&ctx, RA::VnTranslate);
                let replay = self.shortcuts.consume(&ctx, RA::VnReplay);
                if backlog {
                    app_dict.close();
                    self.translator.close();
                    self.vn.backlog_open = true;
                    self.vn.backlog_scroll_bottom = true;
                }
                if hide {
                    self.vn.card_hidden = !self.vn.card_hidden;
                }
                if translate {
                    let anchor = self
                        .page_area
                        .map_or(ctx.content_rect().center(), |r| r.center());
                    self.vn_translate_or_spoiler(&ctx, anchor);
                }
                if replay {
                    self.vn_replay_slide();
                }
            }
            // Read aloud: prev/next sentence, restart it, pause/resume.
            if self.tts.active() {
                let back = self.shortcuts.consume(&ctx, RA::PrevSentence);
                let fwd = self.shortcuts.consume(&ctx, RA::NextSentence);
                let again = self.shortcuts.consume(&ctx, RA::RestartSentence);
                let pause = self.shortcuts.consume(&ctx, RA::ToggleTts);
                if back {
                    self.tts.step(-1);
                }
                if again {
                    self.tts.step(0);
                }
                if fwd {
                    self.tts.step(1);
                }
                if pause {
                    self.tts.toggle_pause();
                }
            }
            let (fwd, back) =
                self.shortcuts
                    .consume_page_turn(&ctx, self.settings.vertical && !is_scroll, is_vn);
            let scroll_down_arrow = is_scroll
                && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::ArrowDown));
            let scroll_up_arrow =
                is_scroll && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::ArrowUp));
            let home = self.shortcuts.consume(&ctx, RA::ChapterStart);
            let end = self.shortcuts.consume(&ctx, RA::ChapterEnd);
            let raw_wheel = if self.settings.mouse_wheel && !is_scroll {
                ctx.input(|i| {
                    i.raw
                        .events
                        .iter()
                        .map(|e| match e {
                            egui::Event::MouseWheel { unit, delta, .. } => match unit {
                                egui::MouseWheelUnit::Point => delta.y,
                                // One wheel notch is one line: one page.
                                egui::MouseWheelUnit::Line => delta.y * WHEEL_PAGE,
                                egui::MouseWheelUnit::Page => delta.y * WHEEL_PAGE * 10.0,
                            },
                            _ => 0.0,
                        })
                        .sum::<f32>()
                })
            } else {
                0.0
            };
            let over_search = ctx
                .pointer_hover_pos()
                .is_some_and(|p| self.search.rect.is_some_and(|r| r.contains(p)));
            let wheel = if over_dict
                || over_search
                || (is_vn && self.vn.wheel_consumed)
                || (is_scroll && self.scroll_state.wheel_consumed)
            {
                0.0
            } else {
                raw_wheel
            };
            if fwd || back || scroll_down_arrow || scroll_up_arrow || home || end || wheel != 0.0 {
                app_dict.close();
                self.translator.close();
            }
            if is_vn {
                if fwd {
                    self.vn_next(now);
                }
                if back {
                    self.vn_prev(now);
                }
                if home {
                    self.vn_home(now);
                }
                if end {
                    self.vn_end(now);
                }
            } else if is_scroll {
                if fwd {
                    self.scroll_page_down();
                }
                if back {
                    self.scroll_page_up();
                }
                if scroll_down_arrow {
                    self.scroll_lines(3.0);
                }
                if scroll_up_arrow {
                    self.scroll_lines(-3.0);
                }
                if home {
                    self.scroll_home();
                }
                if end {
                    self.scroll_end();
                }
            } else if let Some(g) = geom_for_keys {
                if fwd {
                    self.next(&g);
                }
                if back {
                    self.prev(&g);
                }
                if home {
                    self.turned_at = self.now;
                    self.tracker.jumped();
                    self.target = None;
                    self.page = 0;
                    self.offset = 0;
                    self.sync_position(true);
                }
                if end
                    && let Some(l) = self.layouts.get(&self.spine)
                    && !l.pages.is_empty()
                {
                    let step = self.step(&g);
                    self.turned_at = self.now;
                    self.tracker.jumped();
                    self.target = None;
                    let last = l.pages.len() - 1;
                    self.page = last - last % step;
                    self.offset = l.page_offset(self.page);
                    self.sync_position(true);
                }
            }
            // Esc always dismisses card-hide / selection / search / peek first;
            // otherwise the configured CloseReader shortcut (default Esc) closes the book.
            let esc_plain = ctx.input(|i| {
                i.events.iter().any(|e| {
                    matches!(
                        e,
                        egui::Event::Key {
                            key: Key::Escape,
                            pressed: true,
                            modifiers,
                            ..
                        } if modifiers.is_none()
                    )
                })
            });
            let handled_esc = if esc_plain {
                if is_vn && self.vn.card_hidden {
                    self.vn.card_hidden = false;
                    true
                } else if self.selection.take().is_some() {
                    self.selection_anchor = None;
                    true
                } else if self.search.open {
                    // Esc with the sidebar shown closes it, not the book.
                    self.search.close();
                    true
                } else if self.peek.is_some() {
                    // Esc on a search result: back to reading, not out of the book.
                    self.peek_back();
                    true
                } else {
                    false
                }
            } else {
                false
            };
            if handled_esc {
                ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape));
            } else if self.shortcuts.consume(&ctx, RA::CloseReader) {
                open = false;
            }
            if self.settings.mouse_wheel {
                if wheel != 0.0 {
                    // After a pause, or the other way, the count starts again.
                    if now - self.scroll_at > WHEEL_PAUSE || self.scroll * wheel < 0.0 {
                        self.scroll = 0.0;
                    }
                    self.scroll_at = now;
                    self.scroll += wheel;
                }
                if self.scroll.abs() >= WHEEL_PAGE {
                    if is_vn {
                        if self.scroll < 0.0 {
                            self.vn_next(now);
                        } else {
                            self.vn_prev(now);
                        }
                    } else if let Some(g) = geom_for_keys {
                        if self.scroll < 0.0 {
                            self.next(&g);
                        } else {
                            self.prev(&g);
                        }
                    }
                    self.scroll = 0.0;
                }
            } else {
                self.scroll = 0.0;
            }
        }
        self.search_frame(&ctx, th);
        if std::mem::take(&mut self.close_dict_next) {
            app_dict.close();
        }
        if self.translator.is_open() {
            if self.translator.highlight(self.spine).is_some() {
                let previous = self.settings.translation_popup_size;
                self.translator.ui(
                    &ctx,
                    &app_dict.settings.popup_theme,
                    self.settings.size,
                    &mut self.settings.translation_popup_size,
                    now,
                );
                self.dirty |= previous != self.settings.translation_popup_size;
            } else {
                self.translator.close();
            }
        }
        self.tts.popup(app_dict.is_open(), &self.tts_settings);
        if let Some(mut dlg) = self.quote_export.take() {
            let before_layout = dlg.card.layout;
            let before_direction = dlg.card.direction;
            let before_theme = dlg.theme_id.clone();
            let before_quote_font = dlg.quote_font.clone();
            let before_title_font = dlg.title_font.clone();
            let (mut keep_open, save) =
                dlg.ui(&ctx, th, self.fonts.as_ref(), self.settings.sans_default);
            if dlg.card.layout != before_layout {
                self.settings.quote_layout = dlg.card.layout;
                self.dirty = true;
            }
            if dlg.card.direction != before_direction {
                self.settings.quote_direction = Some(dlg.card.direction);
                self.dirty = true;
            }
            if dlg.theme_id != before_theme {
                self.settings.quote_theme = dlg.theme_id.clone();
                self.dirty = true;
            }
            if dlg.quote_font != before_quote_font {
                self.settings.quote_font = dlg.quote_font.clone();
                self.dirty = true;
            }
            if dlg.title_font != before_title_font {
                self.settings.quote_title_font = dlg.title_font.clone();
                self.dirty = true;
            }
            if save {
                dlg.error = None;
            }
            if save
                && let Some(path) = rfd::FileDialog::new()
                    .set_file_name(quote::suggested_filename(&dlg.card.title))
                    .add_filter("PNG", &["png"])
                    .save_file()
            {
                let export_th = dlg.resolved_theme(&ctx, th);
                let fams = fonts::families();
                match quote::export_png(
                    &ctx,
                    &dlg.card,
                    &export_th,
                    self.fonts.as_ref(),
                    self.settings.sans_default,
                    dlg.quote_font.as_deref(),
                    dlg.title_font.as_deref(),
                    fams.as_deref().map(Vec::as_slice),
                    &path,
                ) {
                    Ok(()) => {
                        keep_open = false;
                        self.show_status(&ctx, "Quote PNG saved");
                    }
                    Err(e) => dlg.error = Some(e),
                }
            }
            if keep_open {
                self.quote_export = Some(dlg);
            }
        }
        if let Some(mut ed) = self.theme_editor.take() {
            let (keep_open, action) = ed.ui(&ctx, self.should_persist());
            let egui_theme = self.prev_style.as_ref().map_or(ctx.theme(), |p| p.0);
            match action {
                Some(theme::EditorAction::Preview(draft)) => {
                    apply_theme(&ctx, egui_theme, draft);
                }
                Some(theme::EditorAction::Saved(saved)) => {
                    self.settings.theme = saved.id.clone().into_owned();
                    apply_theme(&ctx, egui_theme, saved);
                    self.dirty = true;
                    self.show_status(&ctx, "Custom theme saved");
                }
                Some(theme::EditorAction::Deleted { deleted_id }) => {
                    if self.settings.theme == deleted_id {
                        self.settings.theme = theme::THEMES[0].id.clone().into_owned();
                        apply_theme_by_id(&ctx, egui_theme, &self.settings.theme);
                        self.dirty = true;
                    } else {
                        apply_theme_by_id(&ctx, egui_theme, &self.settings.theme);
                    }
                    self.show_status(&ctx, "Custom theme deleted");
                }
                Some(theme::EditorAction::Cancelled) => {
                    apply_theme_by_id(&ctx, egui_theme, &ed.original_theme_id);
                }
                None => {}
            }
            if keep_open {
                self.theme_editor = Some(ed);
            }
        }
        if self.dirty && !ctx.input(|i| i.pointer.any_down()) {
            self.save();
        } else if let Some(at) = self.position_dirty_at {
            let flush_delay = if self.settings.view_mode == vn::ViewMode::Scroll {
                0.8
            } else {
                2.0
            };
            let focused = ctx.input(|i| i.focused && i.viewport().minimized != Some(true));
            let elapsed = now - at;
            if (!focused || elapsed >= flush_delay) && !ctx.input(|i| i.pointer.any_down()) {
                self.sync_position(true);
            } else {
                ctx.request_repaint_after(Duration::from_secs_f64(
                    (flush_delay - elapsed).max(0.05),
                ));
            }
        }
        if let Some(e) = &self.error {
            let mut open = true;
            let mut dismiss = false;
            crate::palette::popup_window(&ctx, "Reader")
                .collapsible(false)
                .open(&mut open)
                .show(&ctx, |ui| {
                    ui.label(e);
                    dismiss = ui.button("OK").clicked();
                });
            if !open || dismiss {
                self.error = None;
            }
        }
        if stats_was_open && !self.stats_open {
            self.flush_stats_settings(crate::reading_stats::now());
        }
        self.text_was_focused = ctx.text_edit_focused();
        self.goal_met_effects(&ctx);
        if let Some((message, until)) = self.status_message {
            if now < until {
                egui::Area::new(egui::Id::unique("reader-status"))
                    .order(egui::Order::Foreground)
                    .anchor(egui::Align2::CENTER_BOTTOM, vec2(0.0, -42.0))
                    .interactable(false)
                    .show(&ctx, |ui| {
                        egui::Frame::popup(ui.style()).show(ui, |ui| ui.label(message));
                    });
                ctx.request_repaint_after(Duration::from_secs_f64(until - now));
            } else {
                self.status_message = None;
            }
        }

        // Navigation and popups take their turn before speculative pagination.
        // If the reader moves into this chapter, layout continues from here.
        let next = self.spine + 1;
        if open
            && matches!(
                self.settings.view_mode,
                vn::ViewMode::Pages | vn::ViewMode::Scroll
            )
            && self.target.is_none()
            && next < self.epub.spine.len()
            && self.layouts.contains_key(&self.spine)
            && !self.layouts.contains_key(&next)
        {
            let wait = 0.5 - (now - self.turned_at);
            let deadline = frame_start + Duration::from_millis(6);
            if wait > 0.0 {
                ctx.request_repaint_after(Duration::from_secs_f64(wait));
            } else if menus_open || app_dict.is_open() {
                // Not now, and no frames asked for: whatever closes them
                // (a click, a key, auto-hide) draws a frame, which asks
                // again (polling here drew 20 frames a second while the
                // popup stayed open).
            } else if ctx.input(|i| !i.events.is_empty()) || Instant::now() >= deadline {
                ctx.request_repaint_after(Duration::from_millis(50));
            } else {
                let _ = self.layout(&ctx, next, deadline);
            }
        }
        self.font_atlas_epoch = Some(fonts::atlas_epoch(&ctx));
        open
    }

    /// The menu bar's contents: whether the reader stays open, and whether
    /// to read the page aloud.
    fn bar(
        &mut self,
        ui: &mut egui::Ui,
        th: &Theme,
        app_dict: &AppDict,
        app_settings_open: &mut bool,
    ) -> (bool, bool) {
        let mut open = true;
        let mut play_page = false;
        ui.horizontal(|ui| {
            if ui
                .button(icons::rich(
                    ui,
                    RichText::new(format!("{} Back", icons::CARET_LEFT)).size(15.0),
                ))
                .on_hover_text(self.shortcuts.hint(
                    ui.ctx(),
                    crate::shortcuts::ReaderAction::CloseReader,
                    "Return to the previous screen",
                ))
                .clicked()
            {
                open = false;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if crate::window_frame::custom() {
                    crate::window_frame::buttons(ui, BAR_MARGIN.sum() * 0.5);
                    ui.separator();
                }
                let mut gear_tip =
                    format!("Settings & popup dictionary\n{}", app_dict.lookup_hint());
                let n = app_dict.updates_count();
                if app_dict.working() {
                    gear_tip.push_str("\nDictionaries working…");
                } else if n > 0 {
                    gear_tip.push_str(&format!(
                        "\n{n} dictionary update{} available",
                        if n == 1 { "" } else { "s" }
                    ));
                }
                if ui
                    .selectable_label(
                        *app_settings_open,
                        icons::glyph(ui.ctx(), icons::GEAR, false).size(16.0),
                    )
                    .on_hover_text(gear_tip)
                    .clicked()
                {
                    *app_settings_open = !*app_settings_open;
                    if *app_settings_open {
                        self.requested_preferences = Some(crate::Preferences::Reader);
                    }
                }
                self.settings_menu(ui, app_settings_open);
                self.stats_menu(ui);
                let before = self.tts_settings.clone();
                let read = self.tts.bar(ui, &mut self.tts_settings, &self.shortcuts);
                match self
                    .tts
                    .panel(&read, &mut self.tts_settings, self.spine, &self.shortcuts)
                {
                    Some(tts::Action::PlayPage) => play_page = true,
                    Some(tts::Action::Preferences) => {
                        self.requested_preferences = Some(crate::Preferences::Audio);
                        *app_settings_open = true;
                    }
                    None => {}
                }
                if self.tts_settings != before {
                    self.dirty = true;
                }
                if ui
                    .button(icons::glyph(ui.ctx(), icons::MAGNIFYING_GLASS, false))
                    .on_hover_text(self.shortcuts.hint(
                        ui.ctx(),
                        crate::shortcuts::ReaderAction::Search,
                        "Search in this book",
                    ))
                    .clicked()
                {
                    self.search.show();
                }
                self.contents_menu(ui);
                ui.separator();
                if let Some(p) = self.progress() {
                    ui.label(RichText::new(crate::progress_percent(p)).color(th.muted))
                        .on_hover_text("Of the book's text, before this page");
                }
                if let Some(n) = &self.notice {
                    if let Some(b) = n.button
                        && ui
                            .button(RichText::new(b).size(14.0))
                            .on_hover_text(&n.hover)
                            .clicked()
                    {
                        self.notice_clicked = true;
                    }
                    if ui.available_width() > 160.0 {
                        ui.add(
                            egui::Label::new(RichText::new(&n.text).size(14.0).color(th.accent))
                                .truncate(),
                        )
                        .on_hover_text(&n.hover);
                    }
                }
                if ui.available_width() > 12.0 {
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.add(
                            egui::Label::new(
                                RichText::new(&self.epub.title)
                                    .size(15.0)
                                    .color(th.text)
                                    .strong(),
                            )
                            .truncate(),
                        )
                        .on_hover_text(&self.epub.title);
                    });
                }
            });
        });
        (open && !self.show_activity, play_page)
    }

    /// Turn to the sentence read aloud when it leaves the pages shown, if
    /// the one before was on them (pages turned away by hand stay), and
    /// within a sentence that goes on past them, when the voice reaches the
    /// next page's first character.
    /// If it moves to another chapter, return its target to open after painting.
    fn follow_reading(
        &mut self,
        l: &ChapterLayout,
        step: usize,
        ctx: &egui::Context,
    ) -> Option<(usize, u32)> {
        let (spine, r) = self.tts.at()?;
        let first = (spine == self.spine)
            .then(|| l.page_of_src(r.start))
            .flatten();
        let visible = first.is_some_and(|a| {
            let z = l.page_of_src(r.end.saturating_sub(1)).unwrap_or(a);
            a < self.page + step && z >= self.page
        });
        let key = (spine, r.start);
        if self.tts.last_at == Some(key) {
            self.tts.last_visible = visible;
            if visible && spine == self.spine {
                self.follow_within(l, step, &r, ctx);
            }
            return None;
        }
        self.tts.last_at = Some(key);
        if !self.tts.last_visible || visible {
            self.tts.last_visible = visible;
            return None;
        }
        // Followed: still "visible" while the turn happens.
        self.tts.last_visible = true;
        self.turned_at = self.now;
        if spine != self.spine {
            return Some((spine, r.start));
        }
        if let Some(p) = first {
            self.forward = p > self.page;
            self.tracker.turned();
            self.page = p - p % step;
            self.offset = l.page_offset(self.page);
            self.sync_position(false);
        }
        None
    }

    /// The sentence heard is on the pages shown and goes on past them: turn
    /// when the voice reaches the next page, estimated from how far into
    /// the sentence's sound it is (as many characters as seconds in).
    fn follow_within(
        &mut self,
        l: &ChapterLayout,
        step: usize,
        r: &std::ops::Range<u32>,
        ctx: &egui::Context,
    ) {
        let next = self.page + step;
        let Some(end) = l.page_first_src(next) else {
            return;
        };
        if end <= r.start || end >= r.end {
            return;
        }
        let Some(clock) = self.tts.clock() else {
            return;
        };
        let frac = (end - r.start) as f32 / (r.end - r.start) as f32;
        let when = clock.at(frac);
        let now = std::time::Instant::now();
        if now < when {
            ctx.request_repaint_after(when - now);
            return;
        }
        self.turned_at = self.now;
        self.forward = true;
        self.tracker.turned();
        self.page = next;
        self.offset = l.page_offset(self.page);
        self.sync_position(false);
    }

    fn contents_menu(&mut self, ui: &mut egui::Ui) {
        if self.epub.toc.is_empty() {
            return;
        }
        let mut go = None;
        let mut copy_toc = false;
        let scroll = !self.contents_shown;
        #[cfg(test)]
        {
            self.probe.toc_item = None;
        }
        #[cfg(test)]
        let mut toc_item = None;
        let menu = ui.menu_button(
            icons::rich(
                ui,
                RichText::new(format!("{} Contents", icons::LIST)).size(15.0),
            ),
            |ui| {
                // Each entry is one line of text: its name, then its length in a
                // column just past the longest name, so the menu is as wide as its
                // contents (a right-aligned column would stretch it across the window).
                let font = egui::FontId::proportional(15.0);
                let small = egui::FontId::proportional(13.0);
                let indent = |e: &epub::TocEntry| e.depth as f32 * 16.0;
                let current = self.toc_current();
                let need_lengths = self.toc_cache.as_ref().is_none_or(|c| !c.has_lengths);
                let lengths = if need_lengths {
                    self.toc_lengths()
                } else {
                    None
                };
                let toc = &self.epub.toc;
                let length_tip = if self.epub.korean {
                    "Its length in Hangul syllables"
                } else {
                    "Its length in Chinese characters"
                };
                let labels = &self.toc_labels;
                let cache = self.toc_cache.get_or_insert_with(|| {
                    let (name_w, ellipsis_w) = ui.fonts_mut(|f| {
                        let nw: Vec<f32> = labels
                            .iter()
                            .map(|l| {
                                f.layout_no_wrap(l.clone(), font.clone(), Color32::WHITE)
                                    .size()
                                    .x
                            })
                            .collect();
                        let ew = f
                            .layout_no_wrap("…".to_owned(), small.clone(), Color32::WHITE)
                            .size()
                            .x;
                        (nw, ew)
                    });
                    let names_col = toc
                        .iter()
                        .zip(&name_w)
                        .map(|(e, w)| indent(e) + w)
                        .fold(0.0, f32::max)
                        .min(480.0);
                    TocCache {
                        has_lengths: false,
                        name_w,
                        numbers: Vec::new(),
                        number_w: Vec::new(),
                        ellipsis_w,
                        names_col,
                        numbers_col: ellipsis_w,
                    }
                });
                if !cache.has_lengths
                    && let Some(lengths) = lengths
                {
                    let numbers: Vec<String> =
                        lengths.iter().map(|&l| crate::fmt_int(l as u64)).collect();
                    let number_w: Vec<f32> = ui.fonts_mut(|f| {
                        numbers
                            .iter()
                            .map(|n| {
                                f.layout_no_wrap(n.clone(), small.clone(), Color32::WHITE)
                                    .size()
                                    .x
                            })
                            .collect()
                    });
                    cache.numbers_col = number_w.iter().copied().fold(0.0, f32::max);
                    cache.numbers = numbers;
                    cache.number_w = number_w;
                    cache.has_lengths = true;
                }
                let text = ui.visuals().text_color();
                let muted = theme::get(ui.ctx()).muted;
                let max = crate::palette::dropdown_max_size(ui.ctx(), 72.0);
                let def_w =
                    (cache.names_col + cache.numbers_col + 56.0).clamp(200.0_f32.min(max.x), max.x);
                let def_h =
                    (ui.ctx().content_rect().height() * 0.7).clamp(120.0_f32.min(max.y), max.y);
                let min_s = vec2(200.0_f32.min(max.x), 120.0_f32.min(max.y));
                let row_h = (ui.fonts_mut(|f| f.row_height(&font))
                    + 2.0 * ui.spacing().button_padding.y)
                    .max(ui.spacing().interact_size.y);
                egui::Resize::default()
                    .id_salt("reader-contents-resize")
                    .default_size(vec2(def_w, def_h))
                    .min_size(min_s)
                    .max_size(max)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let count_label = if toc.len() == 1 {
                                "1 entry".to_owned()
                            } else {
                                format!("{} entries", crate::fmt_int(toc.len() as u64))
                            };
                            ui.label(RichText::new(count_label).size(12.0).color(muted));
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui
                                        .button(icons::text(ui.ctx(), icons::COPY, "Copy", 13.0))
                                        .on_hover_text(
                                            "Copy the table of contents to the clipboard",
                                        )
                                        .clicked()
                                    {
                                        copy_toc = true;
                                    }
                                },
                            );
                        });
                        ui.separator();
                        let visible_max_h = ui.available_height();
                        let mut scroll_area = egui::ScrollArea::both()
                            .id_salt("reader-contents-scroll")
                            .auto_shrink([false, true]);
                        if scroll && let Some(cur) = current {
                            let spacing = ui.spacing().item_spacing.y;
                            let stride = row_h + spacing;
                            let content_h = (toc.len() as f32 * stride - spacing).max(0.0);
                            let visible_h = visible_max_h.min(content_h);
                            let target_y = (cur as f32 * stride + row_h * 0.5 - visible_h * 0.5)
                                .clamp(0.0, (content_h - visible_h).max(0.0));
                            scroll_area = scroll_area.vertical_scroll_offset(target_y);
                        }
                        scroll_area.show_rows(ui, row_h, toc.len(), |ui, rows| {
                            for i in rows {
                                let e = &toc[i];
                                let ind = indent(e);
                                let (num_str, num_w) = if cache.has_lengths {
                                    (cache.numbers[i].as_str(), cache.number_w[i])
                                } else {
                                    ("…", cache.ellipsis_w)
                                };
                                let mut job = egui::text::LayoutJob::default();
                                job.append(
                                    &labels[i],
                                    ind,
                                    egui::TextFormat::simple(font.clone(), text),
                                );
                                // Gap to the numbers' column, numbers right-aligned in it.
                                let gap = (cache.names_col - ind - cache.name_w[i]).max(0.0)
                                    + 28.0
                                    + (cache.numbers_col - num_w);
                                job.append(
                                    num_str,
                                    gap,
                                    egui::TextFormat {
                                        valign: egui::Align::Center,
                                        ..egui::TextFormat::simple(small.clone(), muted)
                                    },
                                );
                                let r = ui
                                    .selectable_label(current == Some(i), job)
                                    .on_hover_text(length_tip);
                                #[cfg(test)]
                                if i == 5 {
                                    toc_item = Some(r.rect);
                                }
                                if r.clicked() {
                                    go = Some(i);
                                    ui.close();
                                }
                            }
                        });
                    });
            },
        );
        menu.response
            .clone()
            .on_hover_text("Jump to a chapter or section");
        #[cfg(test)]
        {
            self.probe.contents = Some(menu.response.rect);
            self.probe.toc_item = toc_item;
        }
        self.contents_shown = menu.inner.is_some();
        if copy_toc {
            // Lengths are counted once every chapter is laid out.
            let lengths = self.toc_lengths();
            let text = format_toc(&self.epub.toc, &self.toc_labels, lengths.as_deref());
            ui.ctx().copy_text(text);
            self.show_status(
                ui.ctx(),
                if lengths.is_some() {
                    "Table of contents copied with lengths"
                } else {
                    "Table of contents copied (lengths are still being counted)"
                },
            );
        }
        if let Some(i) = go {
            let e = self.epub.toc[i].clone();
            self.forward = true;
            let target = e.fragment.map_or(Target::Offset(0), Target::Anchor);
            let is_offset = matches!(target, Target::Offset(_));
            self.go_chapter(e.spine, target);
            if self.peek.is_none() {
                if is_offset {
                    self.sync_position(true);
                } else {
                    self.position_needs_save = true;
                }
            }
        }
    }

    fn settings_menu(&mut self, ui: &mut egui::Ui, app_settings_open: &mut bool) {
        // The panel's open state is kept here, not in egui's memory: egui
        // keeps one open popup per window, so opening a font list (a popup)
        // would close a popup panel. It ignores clicks and closes with its
        // button, Esc or a click on the page.
        let button = ui
            .selectable_label(self.settings_open, RichText::new("Aa").size(15.0).strong())
            .on_hover_text("Theme, fonts, text size, line spacing, margins and pages");
        if button.clicked() {
            self.settings_open = !self.settings_open;
        }
        #[cfg(test)]
        {
            self.probe.aa = Some(button.rect);
            self.probe.theme_box = None;
            self.probe.theme_items.clear();
            self.probe.serif_box = None;
            self.probe.serif_item = None;
            self.probe.vertical = None;
            self.probe.marks.clear();
        }
        let mut changed = false;
        let mut open = self.settings_open;
        let mut close_menu = false;
        egui::Popup::menu(&button)
            .id(egui::Id::unique("reader-settings"))
            .open_bool(&mut open)
            .close_behavior(egui::PopupCloseBehavior::IgnoreClicks)
            .show(|ui| {
            let max = crate::palette::dropdown_max_size(ui.ctx(), 72.0);
            crate::palette::resizable_scroll_popup(
                ui,
                "reader-settings-box",
                vec2(400.0, 540.0),
                vec2(260.0, 160.0),
                max,
                |ui| {
            let before = (
                self.settings.theme.clone(),
                self.settings.serif.clone(),
                self.settings.sans.clone(),
                (self.settings.kai.clone(), self.settings.squeeze_punct, self.settings.latin_gap),
                self.settings.sans_default,
                self.settings.size,
                self.settings.line_spacing,
                self.settings.margins,
                self.settings.vertical,
                self.settings.spread,
            );
            let before_page = (self.settings.page_width, self.settings.page_height);
            let before_ko = (
                self.settings.ko_serif.clone(),
                self.settings.ko_sans.clone(),
                self.settings.ko_breaks,
                self.settings.ko_indent,
            );
            let before_para = self.settings.paragraph_spacing;
            let before_words = self.settings.words.clone();
            let before_mode = self.settings.view_mode;
            let before_vn = self.settings.vn.clone();
            let before_slice_opts = self.settings.vn.slice_opts();
            let fams = fonts::families();
            egui::Grid::new("reader-settings").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
                ui.label("Theme");
                let current_th = theme::resolve(ui.ctx(), &self.settings.theme);
                let mut chosen: Option<String> = None;
                let mut open_editor: Option<bool> = None; // Some(true) = new, Some(false) = edit/customize
                #[cfg(test)]
                let mut items = Vec::new();
                let mut theme_btn_rect = None;
                ui.horizontal(|ui| {
                    let button = ui.add(
                        egui::Button::new(current_th.name.as_ref())
                            .right_text(icons::glyph(ui.ctx(), icons::CARET_DOWN, false))
                            .min_size(vec2(170.0, 0.0)),
                    );
                    theme_btn_rect = Some(button.rect);
                    egui::Popup::menu(&button)
                        .id(egui::Id::unique("reader-theme-list"))
                        .show(|ui| {
                            let max = crate::palette::dropdown_max_size(ui.ctx(), 72.0);
                            let w =
                                2.0 * theme::THEME_COLUMN + ui.spacing().item_spacing.x + 12.0;
                            crate::palette::resizable_scroll_popup(
                                ui,
                                "reader-theme-list-box",
                                vec2(w, 460.0),
                                vec2(220.0, 140.0),
                                max,
                                |ui| {
                                    #[cfg(test)]
                                    {
                                        chosen = theme::theme_columns(
                                            ui,
                                            Some(current_th.id.as_ref()),
                                            &mut items,
                                        );
                                    }
                                    #[cfg(not(test))]
                                    {
                                        chosen = theme::theme_columns(
                                            ui,
                                            Some(current_th.id.as_ref()),
                                        );
                                    }
                                    ui.add_space(6.0);
                                    ui.separator();
                                    if ui
                                        .button("+ New custom theme…")
                                        .on_hover_text(
                                            "Create and save a custom theme starting from the current one",
                                        )
                                        .clicked()
                                    {
                                        open_editor = Some(true);
                                        ui.close();
                                    }
                                },
                            );
                        });
                    if ui
                        .button(icons::text(ui.ctx(), icons::PENCIL, "Custom…", 13.0))
                        .on_hover_text("Create, edit, or delete custom themes")
                        .clicked()
                    {
                        open_editor = Some(false);
                    }
                });
                #[cfg(test)]
                {
                    self.probe.theme_box = theme_btn_rect;
                    self.probe.theme_items = items;
                }
                #[cfg(not(test))]
                let _ = theme_btn_rect;
                if let Some(id) = chosen {
                    self.settings.theme = id;
                    let egui_theme = self.prev_style.as_ref().map_or(ui.ctx().theme(), |p| p.0);
                    apply_theme_by_id(ui.ctx(), egui_theme, &self.settings.theme);
                }
                if let Some(force_new) = open_editor {
                    self.theme_editor = Some(if force_new {
                        theme::ThemeEditor::new_from_base(&current_th, self.settings.theme.clone())
                    } else {
                        theme::ThemeEditor::new(ui.ctx(), &self.settings.theme)
                    });
                    close_menu = true;
                }
                ui.end_row();
                let menu_marks = self.word_marks_menu(ui);
                #[cfg(test)]
                {
                    self.probe.marks = menu_marks;
                }
                #[cfg(not(test))]
                let _ = menu_marks;
                // A Korean book has no Kai text: Chinese italics and kai styles.
                let slots: &[FontSlot] = if self.epub.korean {
                    &[FontSlot::Serif, FontSlot::Sans]
                } else {
                    &[FontSlot::Serif, FontSlot::Sans, FontSlot::Kai]
                };
                for &slot in slots {
                    let serif = slot == FontSlot::Serif;
                    #[cfg(not(test))]
                    let _ = serif;
                    let label = ui.label(match slot {
                        FontSlot::Serif => "Serif",
                        FontSlot::Sans => "Sans-serif",
                        FontSlot::Kai => "Kai",
                    });
                    if slot == FontSlot::Kai {
                        label.on_hover_text("For Kai (楷), Fangsong (仿宋), and Chinese emphasis when the selected font lacks italics");
                    }
                    let current = self.font_setting(slot).clone();
                    let shown = fams
                        .as_ref()
                        .map(|f| self.font_choice(f, slot))
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| "App font".into());
                    let mut chosen = current.clone();
                    let mut chose_installed = false;
                    let mut download = None;
                    #[cfg(test)]
                    let mut item = None;
                    let combo = egui::ComboBox::from_id_salt(("reader-font", slot as u8))
                        .selected_text(&shown)
                        .width(220.0)
                        .height(420.0)
                        .show_ui(ui, |ui| {
                            if ui.selectable_label(current.is_none(), "Auto / Default").clicked() {
                                chosen = None;
                                chose_installed = true;
                            }
                            match &fams {
                                None => {
                                    ui.label("Looking for fonts…");
                                }
                                Some(f) => {
                                    let korean = self.epub.korean;
                                    for (i, fam) in
                                        f.iter().filter(|f| f.fits(korean)).enumerate()
                                    {
                                        let sel = shown.eq_ignore_ascii_case(&fam.name);
                                        let r = ui.selectable_label(sel, fam.label());
                                        if r.clicked() {
                                            chosen = Some(fam.name.clone());
                                            chose_installed = true;
                                        }
                                        #[cfg(test)]
                                        if i == 2 {
                                            item = Some((r.rect, fam.name.clone()));
                                        }
                                        #[cfg(not(test))]
                                        let _ = i;
                                    }
                                    if korean && std::env::var_os("HANSTAT_NO_DOWNLOADS").is_none() {
                                        for font in fonts::KOREAN_DOWNLOADS.iter().filter(|font| {
                                            font.serif == serif && !f.iter().any(|fam| fam.name.eq_ignore_ascii_case(font.family))
                                        }) {
                                            let mb = font.model.total_size() as f32 / 1_000_000.0;
                                            let label = format!("Download {} ({mb:.1} MB)", font.family);
                                            if ui.add_enabled(self.font_download.is_none(), egui::Button::selectable(false, label))
                                                .on_hover_ui(|ui| {
                                                    ui.label(font.model.title);
                                                    ui.hyperlink_to(font.model.licence, font.model.homepage);
                                                })
                                                .clicked()
                                            {
                                                download = Some(font);
                                            }
                                        }
                                    }
                                }
                            }
                        });
                    #[cfg(test)]
                    if serif {
                        self.probe.serif_box = Some(combo.response.rect);
                        self.probe.serif_item = item;
                    }
                    #[cfg(not(test))]
                    let _ = combo;
                    if chosen != current {
                        *self.font_setting_mut(slot) = chosen;
                    }
                    if chose_installed {
                        if self.font_download.as_ref().is_some_and(|d| d.slot == slot) {
                            self.font_download = None;
                        }
                        if self.font_download_error.as_ref().is_some_and(|(s, _)| *s == slot) {
                            self.font_download_error = None;
                        }
                    }
                    if let Some(font) = download {
                        self.download_font(ui.ctx(), slot, font);
                    }
                    ui.end_row();
                    if let Some(d) = self.font_download.as_ref().filter(|d| d.slot == slot) {
                        ui.label("");
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(format!("Downloading {}…", d.family));
                        });
                        ui.end_row();
                    }
                    if let Some((_, error)) = self.font_download_error.as_ref().filter(|(s, _)| *s == slot) {
                        ui.label("");
                        ui.label("Font download failed").on_hover_text(error);
                        ui.end_row();
                    }
                }
                ui.label("Body text");
                ui.horizontal(|ui| {
                    ui.radio_value(&mut self.settings.sans_default, false, "Serif");
                    ui.radio_value(&mut self.settings.sans_default, true, "Sans-serif");
                })
                .response
                .on_hover_text("For text whose book doesn't name a font");
                ui.end_row();
                changed |= self.body_weight_row(ui, fams.as_deref().map(Vec::as_slice));
                if self.epub.korean {
                    ui.label("Line breaks");
                    egui::ComboBox::from_id_salt("ko-breaks")
                        .selected_text(match self.settings.ko_breaks {
                            layout::KoBreaks::Auto => "Auto",
                            layout::KoBreaks::Syllables => "Between syllables (음절)",
                            layout::KoBreaks::Words => "At spaces (어절)",
                        })
                        .show_ui(ui, |ui| {
                            for (v, label, tip) in [
                                (layout::KoBreaks::Auto, "Auto", "As the book says; else between syllables in justified paragraphs, at spaces in others"),
                                (layout::KoBreaks::Syllables, "Between syllables (음절)", "Lines may break inside a word, as justified Korean books set them; a break at a space is preferred"),
                                (layout::KoBreaks::Words, "At spaces (어절)", "Lines break only at spaces"),
                            ] {
                                ui.selectable_value(&mut self.settings.ko_breaks, v, label)
                                    .on_hover_text(tip);
                            }
                        })
                        .response
                        .on_hover_text("Where lines of Korean text may break");
                    ui.end_row();
                    ui.label("Paragraph indent");
                    let options = [
                        (layout::KoIndent::None, "None"),
                        (layout::KoIndent::EveryParagraph, "Every paragraph"),
                        (layout::KoIndent::AfterHeading, "Except after headings"),
                    ];
                    let selected = options.iter().find(|(value, _)| *value == self.settings.ko_indent).unwrap().1;
                    egui::ComboBox::from_id_salt("ko-indent")
                        .selected_text(selected)
                        .show_ui(ui, |ui| {
                            for (value, label) in options {
                                ui.selectable_value(&mut self.settings.ko_indent, value, label);
                            }
                        })
                        .response
                        .on_hover_text("Fallback for paragraphs without an EPUB indent. Except after headings also skips the chapter's first paragraph.");
                    ui.end_row();
                }
                ui.label("Punctuation");
                if self.epub.korean {
                    ui.checkbox(&mut self.settings.squeeze_punct, "Bracket and middle-dot spacing")
                        .on_hover_text("Apply the Korean Layout Requirements for adjacent brackets and middle dots");
                } else {
                    ui.checkbox(&mut self.settings.squeeze_punct, "Squeeze marks side by side")
                        .on_hover_text("。」 and ，「 take one and a half characters' room instead of two, as most mainland and Hong Kong books set them");
                }
                ui.end_row();
                ui.label("Mixed text");
                ui.checkbox(&mut self.settings.latin_gap, "Space around Latin and digits")
                    .on_hover_text("A quarter of a character's room between Chinese and Latin letters or digits");
                ui.end_row();
                ui.label("Size");
                ui.add(egui::Slider::new(&mut self.settings.size, 12.0..=40.0).step_by(1.0).suffix(" pt"));
                ui.end_row();
                ui.label("Line spacing");
                ui.add(egui::Slider::new(&mut self.settings.line_spacing, 1.2..=2.6).step_by(0.05).fixed_decimals(2))
                    .on_hover_text("The least distance between lines, in text heights; books that ask for more get more");
                ui.end_row();
                // VN cards are a sentence or two: no paragraphs to space.
                if self.settings.view_mode != vn::ViewMode::VisualNovel {
                    paragraph_spacing_row(ui, &mut self.settings.paragraph_spacing);
                    ui.end_row();
                }
                ui.label("Margins");
                ui.add(egui::Slider::new(&mut self.settings.margins, 0.4..=2.0).step_by(0.1).fixed_decimals(1));
                ui.end_row();
                let area = self.page_area.unwrap_or_else(|| ui.ctx().content_rect());
                let bounds = page_bounds(&self.settings, area);
                let is_vn = self.settings.view_mode == vn::ViewMode::VisualNovel;
                let is_scroll = self.settings.view_mode == vn::ViewMode::Scroll;
                page_dimension_row(
                    ui,
                    if is_vn {
                        "Card width"
                    } else if is_scroll {
                        "Column width"
                    } else {
                        "Page width"
                    },
                    &mut self.settings.page_width,
                    bounds.default_w,
                    bounds.min_w,
                    bounds.max_w,
                    if is_vn {
                        "Width of the horizontal VN card in points (Auto follows the window and text size)"
                    } else if is_scroll {
                        "Width of the scrolling reading column in points (Auto follows the window and text size)"
                    } else if bounds.spread {
                        "Width of each page in points (Auto follows the window and text size)"
                    } else {
                        "Width of the page in points (Auto follows the window and text size)"
                    },
                    "Use the default width",
                );
                if !is_scroll {
                    page_dimension_row(
                        ui,
                        if is_vn { "Column height" } else { "Page height" },
                        &mut self.settings.page_height,
                        bounds.default_h,
                        bounds.min_h,
                        bounds.max_h,
                        if is_vn {
                            "Height of vertical VN columns in points (Auto follows the window and text size)"
                        } else {
                            "Height of the page in points (Auto follows the window and text size)"
                        },
                        "Use the default height",
                    );
                }
                ui.label("Reading mode");
                ui.horizontal(|ui| {
                    ui.radio_value(&mut self.settings.view_mode, vn::ViewMode::Pages, "Pages");
                    ui.radio_value(
                        &mut self.settings.view_mode,
                        vn::ViewMode::Scroll,
                        "Scroll",
                    );
                    ui.radio_value(
                        &mut self.settings.view_mode,
                        vn::ViewMode::VisualNovel,
                        "Visual novel",
                    );
                })
                .response
                .on_hover_text("Pages shows full book pages; Scroll streams chapters continuously; Visual novel shows one sentence or dialogue card at a time");
                ui.end_row();
                ui.label("Text direction");
                #[cfg(test)]
                let mut vert_rect = None;
                ui.add_enabled_ui(!is_scroll, |ui| {
                    ui.horizontal(|ui| {
                        ui.radio_value(&mut self.settings.vertical, false, "Horizontal");
                        let v = ui.radio_value(&mut self.settings.vertical, true, "Vertical");
                        #[cfg(test)]
                        {
                            vert_rect = Some(v.rect);
                        }
                        #[cfg(not(test))]
                        let _ = v;
                    })
                    .response
                    .on_hover_text("Vertical: top to bottom, right to left (works in both Pages and Visual novel mode)")
                    .on_disabled_hover_text("Continuous scroll uses horizontal text");
                });
                #[cfg(test)]
                {
                    self.probe.vertical = vert_rect;
                }
                ui.end_row();
                ui.label("Pages");
                let pages_enabled =
                    self.settings.view_mode == vn::ViewMode::Pages && !self.settings.vertical;
                let pages_disabled_tip = match self.settings.view_mode {
                    vn::ViewMode::VisualNovel => "Visual novel mode shows one card at a time",
                    vn::ViewMode::Scroll => "Continuous scroll shows one flowing column",
                    vn::ViewMode::Pages => "Vertical mode uses one landscape page",
                };
                ui.add_enabled_ui(pages_enabled, |ui| {
                    ui.horizontal(|ui| {
                        ui.radio_value(&mut self.settings.spread, false, "One");
                        ui.radio_value(&mut self.settings.spread, true, "Two side by side");
                    })
                    .response
                    .on_hover_text("Two pages when the window is wide enough")
                    .on_disabled_hover_text(pages_disabled_tip);
                });
                ui.end_row();
                if self.settings.view_mode == vn::ViewMode::VisualNovel {
                    self.vn_settings_menu(ui);
                }
                ui.label("Settings");
                ui.horizontal_wrapped(|ui| {
                    for (label, page) in [("Page turning & bottom bar…", crate::Preferences::Reader), ("Shortcuts…", crate::Preferences::Shortcuts)] {
                        if ui.button(label).clicked() {
                            self.requested_preferences = Some(page);
                            *app_settings_open = true;
                            close_menu = true;
                        }
                    }
                });
                ui.end_row();
            });
            if (
                before.0.as_str(),
                before.1.as_deref(),
                before.2.as_deref(),
                (before.3.0.as_deref(), before.3.1, before.3.2),
                before.4,
                before.5,
                before.6,
                before.7,
                before.8,
                before.9,
            ) != (
                self.settings.theme.as_str(),
                self.settings.serif.as_deref(),
                self.settings.sans.as_deref(),
                (self.settings.kai.as_deref(), self.settings.squeeze_punct, self.settings.latin_gap),
                self.settings.sans_default,
                self.settings.size,
                self.settings.line_spacing,
                self.settings.margins,
                self.settings.vertical,
                self.settings.spread,
            ) || before_page != (self.settings.page_width, self.settings.page_height)
                || before_ko
                    != (
                        self.settings.ko_serif.clone(),
                        self.settings.ko_sans.clone(),
                        self.settings.ko_breaks,
                        self.settings.ko_indent,
                    )
                || before_para != self.settings.paragraph_spacing
                || before_words != self.settings.words
                || before_mode != self.settings.view_mode
                || before_vn != self.settings.vn
            {
                changed = true;
            }
            if before_mode != self.settings.view_mode {
                self.on_view_mode_changed(before_mode);
            } else if self.settings.view_mode == vn::ViewMode::VisualNovel {
                if before_slice_opts != self.settings.vn.slice_opts() {
                    self.on_vn_slice_opts_changed(before_slice_opts);
                }
                if before_vn.voice_on_step != self.settings.vn.voice_on_step
                    || before_slice_opts != self.settings.vn.slice_opts()
                {
                    if !self.settings.vn.voice_on_step {
                        // Reading on from here: the cards follow it again.
                        self.tts.last_visible = true;
                    }
                    self.vn_fit_reading_stop(None);
                }
            }
                },
            );
        });
        self.settings_open = open && !close_menu;
        if changed {
            self.dirty = true;
        }
    }

    fn body_weight_row(
        &mut self,
        ui: &mut egui::Ui,
        families: Option<&[fonts::FamilyInfo]>,
    ) -> bool {
        ui.label("Body weight")
            .on_hover_text("Weight of normal text in the selected body font");
        let Some(families) = families else {
            ui.weak("Looking for fonts…");
            ui.end_row();
            return false;
        };
        let slot = if self.settings.sans_default {
            FontSlot::Sans
        } else {
            FontSlot::Serif
        };
        let name = self.font_choice(families, slot);
        let weights = families
            .iter()
            .find(|f| f.name.eq_ignore_ascii_case(&name))
            .map_or_else(Vec::new, fonts::FamilyInfo::weights);
        let old = self.settings.body_weights.get(&name).copied();
        let mut value = old;
        ui.horizontal(|ui| match weights.as_slice() {
            [] => {
                ui.weak("Auto")
                    .on_hover_text("Choose a body font with multiple weights to adjust it");
            }
            [weight] => {
                ui.weak(format!("{weight} (only weight)"))
                    .on_hover_text(format!("{name} has one upright weight"));
            }
            _ if weights.len() > 20 => {
                let min = weights[0];
                let max = weights[weights.len() - 1];
                let mut weight = weights
                    .iter()
                    .copied()
                    .min_by_key(|w| w.abs_diff(old.unwrap_or(400)))
                    .unwrap();
                if ui.add(egui::Slider::new(&mut weight, min..=max)).changed() {
                    value = weights.iter().copied().min_by_key(|w| w.abs_diff(weight));
                }
                if ui
                    .add_enabled(old.is_some(), egui::Button::new("Reset"))
                    .clicked()
                {
                    value = None;
                }
            }
            _ => {
                egui::ComboBox::from_id_salt(("body-weight", &name))
                    .selected_text(old.map_or_else(|| "Auto".into(), |w| w.to_string()))
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut value, None, "Auto");
                        for weight in &weights {
                            ui.selectable_value(&mut value, Some(*weight), weight.to_string());
                        }
                    });
            }
        });
        ui.end_row();
        if value == old {
            return false;
        }
        match value {
            Some(weight) => self.settings.body_weights.insert(name, weight),
            None => self.settings.body_weights.remove(&name),
        };
        true
    }
}

impl Reader {
    /// The Aa panel's rows for the words marked on the pages. Returns where
    /// its buttons and boxes are.
    fn word_marks_menu(&mut self, ui: &mut egui::Ui) -> Vec<(&'static str, Rect)> {
        use words::{MarkStyle, Mode, STATUSES};
        let th = theme::get(ui.ctx());
        let mut at = Vec::new();
        let s = &mut self.settings.words;
        let (known, anki) = (self.words.has_known(), self.words.has_anki());
        let pending = self.words.pending();
        ui.label("Highlight words");
        ui.horizontal(|ui| {
            for (mode, name, enabled, hover, why) in [
                (Mode::Off, "Off", true, "No words are highlighted", ""),
                (
                    Mode::Unknown,
                    "Unknown",
                    known || pending || s.mode == Mode::Unknown,
                    "Words you don't know yet, by Anki and the words you marked known; names are left out",
                    "Nothing is known yet: turn on Anki statistics, or mark words, levels or word lists known",
                ),
                (
                    Mode::Anki,
                    "By Anki status",
                    anki || pending || s.mode == Mode::Anki,
                    "Words by how far you have learned them in Anki",
                    "Turn on Anki statistics and choose decks and fields first",
                ),
            ] {
                let r = ui
                    .add_enabled(enabled, egui::RadioButton::new(s.mode == mode, name))
                    .on_hover_text(hover)
                    .on_disabled_hover_text(why);
                if r.clicked() {
                    s.mode = mode;
                }
                at.push((name, r.rect));
            }
        });
        ui.end_row();
        if s.mode == Mode::Off {
            return at;
        }
        ui.label("Highlight style");
        ui.horizontal(|ui| {
            for (style, name) in [
                (MarkStyle::Underline, "Underline"),
                (MarkStyle::Background, "Background"),
            ] {
                let r = ui.radio_value(&mut s.style, style, name);
                at.push((name, r.rect));
            }
        });
        ui.end_row();
        if s.mode == Mode::Anki {
            ui.label("Anki status");
            egui::Grid::new("reader-mark-statuses")
                .spacing([14.0, 4.0])
                .show(ui, |ui| {
                    for (i, st) in STATUSES.into_iter().enumerate() {
                        ui.horizontal(|ui| {
                            let r = ui.checkbox(&mut s.statuses[i], st.label());
                            at.push((st.label(), r.rect));
                            // As it looks on the page.
                            let (rect, _) =
                                ui.allocate_exact_size(vec2(34.0, 16.0), egui::Sense::hover());
                            let p = ui.painter();
                            p.rect_filled(rect, 3.0, th.page);
                            match s.style {
                                MarkStyle::Background => {
                                    p.rect_filled(rect.shrink(2.0), 3.0, th.word_fill(i));
                                }
                                MarkStyle::Underline => {
                                    let y = rect.bottom() - 4.0;
                                    p.line_segment(
                                        [pos2(rect.left() + 3.0, y), pos2(rect.right() - 3.0, y)],
                                        egui::Stroke::new(2.0, th.word_line(i)),
                                    );
                                }
                            }
                        })
                        .response
                        .on_hover_text(match st {
                            hanstat::anki::Status::NotInAnki => {
                                "Not in your Anki decks, and not marked known; names are left out"
                            }
                            hanstat::anki::Status::New => "In Anki, not studied yet",
                            hanstat::anki::Status::Learning => "Being learned or relearned in Anki",
                            hanstat::anki::Status::Young => "Reviewed in Anki, not mature yet",
                            _ => "Mature in Anki",
                        });
                        if i % 2 == 1 {
                            ui.end_row();
                        }
                    }
                });
            ui.end_row();
        }
        let note = match s.mode {
            Mode::Unknown if !known && !pending => {
                Some("Nothing is known yet: turn on Anki statistics or mark words known".to_owned())
            }
            Mode::Anki if !anki && !pending => Some("Anki statistics are off".to_owned()),
            _ if pending => Some("Reading Anki…".to_owned()),
            _ => self.words.error(),
        };
        if let Some(note) = note {
            ui.label("");
            ui.label(RichText::new(note).color(th.muted));
            ui.end_row();
        }
        at
    }
}

/// The table of contents' labels, numbered in front by position at their level when
/// the book gives several entries the same name (some JJWXC books title every
/// chapter alike: 偷偷, 偷偷, …), so they can be told apart.
/// The first table-of-contents title for each reader chapter.
fn chapter_labels(epub: &Epub, toc_labels: &[String]) -> Vec<String> {
    let mut labels = vec![String::new(); epub.spine.len()];
    for (entry, label) in epub.toc.iter().zip(toc_labels) {
        if let Some(current) = labels.get_mut(entry.spine)
            && current.is_empty()
        {
            *current = label.trim().to_owned();
        }
    }
    labels
}

fn toc_labels(toc: &[epub::TocEntry]) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    let repeats = toc.iter().any(|e| !seen.insert(e.label.as_str()));
    if !repeats {
        return toc.iter().map(|e| e.label.clone()).collect();
    }
    let mut counters: Vec<usize> = Vec::new();
    toc.iter()
        .map(|e| {
            counters.resize(e.depth + 1, 0);
            counters[e.depth] += 1;
            format!("{}. {}", counters[e.depth], e.label)
        })
        .collect()
}

/// Format the table of contents as plain text with indentation by depth.
/// The table of contents as text: one entry a line, indented two spaces a
/// level, then a tab and its length as the menu shows it (once known).
fn format_toc(toc: &[epub::TocEntry], labels: &[String], lengths: Option<&[usize]>) -> String {
    toc.iter()
        .zip(labels)
        .enumerate()
        .map(|(i, (e, label))| {
            let mut line = format!("{}{}", "  ".repeat(e.depth), label.trim());
            if let Some(n) = lengths.and_then(|l| l.get(i)) {
                line.push('\t');
                line.push_str(&crate::fmt_int(*n as u64));
            }
            line
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Paragraph spacing: the book's own until the slider is moved; Reset goes
/// back to it.
fn paragraph_spacing_row(ui: &mut egui::Ui, setting: &mut Option<f32>) {
    ui.label("Paragraph spacing");
    let is_book = setting.is_none();
    let mut val = setting.unwrap_or(0.0);
    ui.horizontal(|ui| {
        let r = ui
            .add(
                egui::Slider::new(&mut val, 0.0..=2.0)
                    .step_by(0.05)
                    .custom_formatter(move |v, _| {
                        if is_book {
                            "Book's".to_owned()
                        } else {
                            format!("{v:.2}")
                        }
                    })
                    .custom_parser(|s| s.trim().parse::<f64>().ok()),
            )
            .on_hover_text(
                "Space between paragraphs, in text heights, in place of what the book asks for",
            );
        if r.changed() {
            *setting = Some(val);
        }
        if ui
            .add_enabled(setting.is_some(), egui::Button::new("Reset"))
            .on_hover_text("Space paragraphs as the book does")
            .clicked()
        {
            *setting = None;
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn page_dimension_row(
    ui: &mut egui::Ui,
    label: &str,
    setting: &mut Option<f32>,
    default: f32,
    min: f32,
    max: f32,
    hover: &str,
    reset_hover: &str,
) {
    ui.label(label);
    let lo = min.ceil();
    let hi = max.floor().max(lo);
    let mut val = setting.unwrap_or(default).clamp(lo, hi).round();
    let is_auto = setting.is_none();
    ui.horizontal(|ui| {
        let r = ui
            .add(
                egui::Slider::new(&mut val, lo..=hi)
                    .step_by(1.0)
                    .custom_formatter(move |v, _| {
                        if is_auto {
                            "Auto".to_owned()
                        } else {
                            format!("{v:.0} pt")
                        }
                    })
                    .custom_parser(|s| {
                        s.trim()
                            .strip_suffix("pt")
                            .unwrap_or(s)
                            .trim()
                            .parse::<f64>()
                            .ok()
                    }),
            )
            .on_hover_text(hover);
        if r.changed() {
            *setting = Some(val);
        }
        if ui
            .add_enabled(setting.is_some(), egui::Button::new("Reset"))
            .on_hover_text(reset_hover)
            .clicked()
        {
            *setting = None;
        }
    });
    ui.end_row();
}

/// Default and allowable outer page dimensions in `area`.
struct PageBounds {
    default_w: f32,
    default_h: f32,
    min_w: f32,
    max_w: f32,
    min_h: f32,
    max_h: f32,
    spread: bool,
    pad_x: f32,
    pad_top: f32,
    pad_bottom: f32,
    desk: f32,
}

fn page_bounds(settings: &Settings, area: Rect) -> PageBounds {
    let base = settings.size;
    let pad_x = (base * 2.2 * settings.margins).max(12.0);
    let pad_top = (base * 2.4 * settings.margins).max(24.0);
    let pad_bottom = (base * 2.4 * settings.margins).max(28.0);
    let desk = 18.0;
    if settings.vertical {
        let avail_w = (area.width() - 2.0 * desk).max(200.0);
        let avail_h = (area.height() - 2.0 * desk).max(200.0);
        let max_col_text = base * 32.0;
        let pad_v = pad_top.max(pad_bottom);
        let min_h = (base * 6.0 + 2.0 * pad_v).min(avail_h);
        // Single landscape page: comfortable column height, wider than tall
        // even in narrow or square windows.
        let default_h = avail_h
            .min(max_col_text + 2.0 * pad_v)
            .min((avail_w / 1.3).max(min_h))
            .max(min_h);
        let default_w = avail_w
            .min(default_h * 1.6)
            .max(default_h.min(avail_w))
            .max(160.0);
        let min_w = (base * 4.0 + 2.0 * pad_x).max(160.0).min(avail_w);
        return PageBounds {
            default_w,
            default_h,
            min_w,
            max_w: avail_w.max(min_w),
            min_h,
            max_h: avail_h.max(min_h),
            spread: false,
            pad_x,
            pad_top,
            pad_bottom,
            desk,
        };
    }
    let max_text = base * 34.0;
    let min_spread_text = base * 20.0;
    let avail_h = (area.height() - 2.0 * desk).max(200.0);
    let spread = settings.spread
        && area.width() - 3.0 * desk >= 2.0 * (min_spread_text + 2.0 * pad_x)
        && area.width() > area.height() * 1.15;
    let avail_page_w = if spread {
        (area.width() - 3.0 * desk) / 2.0
    } else {
        area.width() - 2.0 * desk
    }
    .max(160.0);
    let default_w = avail_page_w.min(max_text + 2.0 * pad_x).max(160.0);
    let min_w = (base * 4.0 + 2.0 * pad_x).max(160.0).min(avail_page_w);
    let min_h = (base * 4.0 + pad_top + pad_bottom).max(200.0).min(avail_h);
    PageBounds {
        default_w,
        default_h: avail_h,
        min_w,
        max_w: avail_page_w.max(min_w),
        min_h,
        max_h: avail_h.max(min_h),
        spread,
        pad_x,
        pad_top,
        pad_bottom,
        desk,
    }
}

/// Where the pages go in `area`.
fn geometry(settings: &Settings, area: Rect) -> Geometry {
    let base = settings.size;
    let b = page_bounds(settings, area);
    let page_w = settings
        .page_width
        .map_or(b.default_w, |w| w.clamp(b.min_w, b.max_w));
    let page_h = settings
        .page_height
        .map_or(b.default_h, |h| h.clamp(b.min_h, b.max_h));
    if settings.vertical {
        let pad_v = b.pad_top.max(b.pad_bottom);
        // Column height a whole number of characters: CJK columns then fill
        // it without stretching, and rows of characters line up.
        let text_h = ((page_h - 2.0 * pad_v) / base).floor().max(4.0) * base;
        let inset_y = (page_h - text_h) / 2.0;
        let content_w = (page_w - 2.0 * b.pad_x).max(base * 3.0);
        let x0 = area.center().x - page_w / 2.0;
        let y0 = area.center().y - page_h / 2.0;
        let p0 = Rect::from_min_size(pos2(x0, y0), vec2(page_w, page_h));
        return Geometry {
            pages: [p0, p0],
            spread: false,
            inset: vec2(b.pad_x, inset_y),
            content: vec2(content_w, text_h),
        };
    }
    // Text width a whole number of characters: CJK lines then fill it
    // without stretching, and columns of characters line up.
    let text_w = ((page_w - 2.0 * b.pad_x) / base).floor().max(4.0) * base;
    let inset_x = (page_w - text_w) / 2.0;
    let content = vec2(text_w, (page_h - b.pad_top - b.pad_bottom).max(base * 3.0));
    let total_w = if b.spread { 2.0 * page_w } else { page_w };
    let x0 = area.center().x - total_w / 2.0;
    let y0 = (area.center().y - page_h / 2.0).max(area.top() + b.desk);
    let p0 = Rect::from_min_size(pos2(x0, y0), vec2(page_w, page_h));
    let p1 = p0.translate(vec2(page_w, 0.0));
    Geometry {
        pages: [p0, p1],
        spread: b.spread,
        inset: vec2(inset_x, b.pad_top),
        content,
    }
}

/// Abramowitz & Stegun 7.1.26 approximation of `erf(x)` (max error 1.5e-7).
fn erf_approx(x: f32) -> f32 {
    let sign = x.signum();
    let x = x.abs();
    let t = 1.0 / (1.0 + 0.327_591_1 * x);
    let y = 1.0
        - (((((1.061_405_4 * t - 1.453_152) * t) + 1.421_413_7) * t - 0.284_496_74) * t
            + 0.254_829_6)
            * t
            * (-x * x).exp();
    sign * y
}

/// 1D box `[a, 1 - a]` convolved with a Gaussian of std `sigma`, smoothly
/// tapered to zero at `0` and `1` so texture edges never show a seam.
fn gaussian_box(t: f32, a: f32, sigma: f32) -> f32 {
    let s = sigma * std::f32::consts::SQRT_2;
    let raw = 0.5 * (erf_approx((t - a) / s) - erf_approx((t - (1.0 - a)) / s));
    let edge = (t.min(1.0 - t) / 0.08).clamp(0.0, 1.0);
    let smooth_edge = edge * edge * (3.0 - 2.0 * edge);
    (raw * smooth_edge).max(0.0)
}

/// Shared 64×32 white Gaussian-feathered cloud texture, uploaded once per
/// egui context and tinted at draw time for any theme.
fn spoiler_blur_texture(ctx: &egui::Context) -> egui::TextureId {
    let key = egui::Id::unique("reader-spoiler-blur-tex");
    if let Some(h) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(key)) {
        return h.id();
    }
    const W: usize = 64;
    const H: usize = 32;
    let mut vals = vec![0.0f32; W * H];
    let mut peak = 0.0f32;
    for y in 0..H {
        let v = (y as f32 + 0.5) / H as f32;
        let gy = gaussian_box(v, 0.30, 0.145);
        for x in 0..W {
            let u = (x as f32 + 0.5) / W as f32;
            let gx = gaussian_box(u, 0.24, 0.11);
            let val = gx * gy;
            vals[y * W + x] = val;
            peak = peak.max(val);
        }
    }
    let scale = if peak > 0.0 { 1.0 / peak } else { 1.0 };
    let pixels: Vec<Color32> = vals
        .into_iter()
        .map(|val| {
            let a = (val * scale * 255.0).round().clamp(0.0, 255.0) as u8;
            Color32::from_rgba_unmultiplied(255, 255, 255, a)
        })
        .collect();
    let img = egui::ColorImage {
        size: [W, H],
        source_size: vec2(W as f32, H as f32),
        pixels,
    };
    let handle = ctx.load_texture("reader:spoiler-blur", img, egui::TextureOptions::LINEAR);
    let id = handle.id();
    ctx.data_mut(|d| d.insert_temp(key, handle));
    id
}

fn paint_spoiler_blur(
    painter: &egui::Painter,
    th: &Theme,
    spoiler: &layout::Spoiler,
    off: Vec2,
    vertical: bool,
    hovered: bool,
) {
    let tex = spoiler_blur_texture(painter.ctx());
    let uv = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
    let fp = spoiler.font_px;
    let pad = if vertical {
        vec2(fp * 0.42, fp * 0.42)
    } else {
        vec2(fp * 0.45, fp * 0.42)
    };
    let base_alpha = if th.dark { 0.42 } else { 0.38 };
    let boost = if hovered { 1.28 } else { 1.0 };
    for blob in &spoiler.blobs {
        let alpha = (base_alpha * blob.weight * boost).clamp(0.12, 0.72);
        let color = th.muted.gamma_multiply(alpha);
        painter.image(tex, blob.rect.translate(off).expand2(pad), uv, color);
    }
}

fn paint_item(
    images: &mut images::Images,
    th: &Theme,
    painter: &egui::Painter,
    item: &Item,
    off: Vec2,
    ppp: f32,
) {
    match item {
        Item::Text {
            pos,
            galley,
            angle,
            faux,
        } => {
            if *angle == 0.0 {
                painter.galley(*pos + off, galley.clone(), th.ink);
                if let Some((g, delta)) = faux {
                    painter.galley(*pos + off + *delta, g.clone(), th.ink);
                }
            } else {
                painter.add(
                    egui::epaint::TextShape::new(*pos + off, galley.clone(), th.ink)
                        .with_angle(*angle),
                );
                if let Some((g, delta)) = faux {
                    painter.add(
                        egui::epaint::TextShape::new(*pos + off + *delta, g.clone(), th.ink)
                            .with_angle(*angle),
                    );
                }
            }
        }
        Item::Image { rect, path } => {
            let r = rect.translate(off);
            let px = [
                (r.width() * ppp).ceil() as u32,
                (r.height() * ppp).ceil() as u32,
            ];
            match images.texture(painter.ctx(), path, px) {
                images::TexState::Ready(id) => {
                    painter.image(
                        id,
                        r,
                        Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)),
                        Color32::WHITE,
                    );
                }
                images::TexState::Pending | images::TexState::Failed => {
                    painter.rect_filled(r, 2.0, th.bar);
                }
            }
        }
        Item::Fill {
            rect,
            color,
            radius,
        } => {
            if rect.is_positive() {
                painter.rect_filled(rect.translate(off), *radius, *color);
            }
        }
        Item::Frame {
            rect,
            radius,
            width,
            color,
        } => {
            painter.rect_stroke(
                rect.translate(off),
                *radius,
                egui::Stroke::new(*width, *color),
                egui::StrokeKind::Middle,
            );
        }
        Item::Line {
            a,
            b,
            width,
            color,
            style,
        } => {
            let (a, b) = (*a + off, *b + off);
            let stroke = egui::Stroke::new(*width, *color);
            match style {
                LineStyle::Dashed => {
                    painter.extend(egui::Shape::dashed_line(
                        &[a, b],
                        stroke,
                        width * 4.0,
                        width * 3.0,
                    ));
                }
                LineStyle::Dotted => {
                    painter.extend(egui::Shape::dotted_line(
                        &[a, b],
                        *color,
                        width * 2.5,
                        width / 2.0,
                    ));
                }
                LineStyle::Double => {
                    let thin = egui::Stroke::new((width / 3.0).max(0.6), *color);
                    let n = (b - a).normalized().rot90() * (width / 3.0);
                    painter.line_segment([a - n, b - n], thin);
                    painter.line_segment([a + n, b + n], thin);
                }
                _ => {
                    painter.line_segment([a, b], stroke);
                }
            }
        }
    }
}

fn painter_free(ui: &egui::Ui) -> egui::Painter {
    ui.painter().clone()
}

fn draw_page_header(
    ui: &egui::Ui,
    th: &Theme,
    page: Rect,
    inset: Vec2,
    font: &egui::FontId,
    label: Option<&str>,
    folio: Option<(egui::Id, String, String)>,
) {
    let head = ui.painter();
    let y = page.top() + inset.y * 0.45;
    let mut title_width = page.width() - 2.0 * inset.x;
    if let Some((id, text, hover)) = folio {
        let rect = head.text(
            pos2(page.right() - inset.x, y),
            egui::Align2::RIGHT_CENTER,
            text,
            font.clone(),
            th.muted,
        );
        ui.interact(rect.expand(3.0), id, egui::Sense::hover())
            .on_hover_text(hover);
        // Reserve the same space on both sides to keep the title centered.
        title_width -= 2.0 * (rect.width() + 8.0);
    }
    if let Some(title) = label
        && title_width > 1.0
    {
        let mut job =
            egui::text::LayoutJob::simple_singleline(title.to_owned(), font.clone(), th.muted);
        job.wrap.max_width = title_width;
        job.wrap.max_rows = 1;
        job.wrap.break_anywhere = true;
        let galley = ui.fonts_mut(|f| f.layout_job(job));
        let rect = egui::Align2::CENTER_CENTER.anchor_size(pos2(page.center().x, y), galley.size());
        head.galley(rect.min, galley, th.muted);
    }
}

fn centered_note(ui: &egui::Ui, area: Rect, text: &str) {
    ui.painter().text(
        area.center(),
        egui::Align2::CENTER_CENTER,
        text,
        egui::FontId::proportional(18.0),
        theme::get(ui.ctx()).subtle,
    );
}

/// A sheet of paper on the desk; in a spread, a soft fold at the spine.
fn draw_page(ui: &egui::Ui, th: &Theme, r: Rect, side: usize, spread: bool) {
    let p = ui.painter();
    let shadow = egui::epaint::Shadow {
        offset: [0, 2],
        blur: 14,
        spread: 0,
        color: Color32::from_black_alpha(if th.dark { 90 } else { 34 }),
    };
    p.add(shadow.as_shape(r, 3));
    p.rect_filled(r, 3.0, th.page);
    let (fold, strength) = th.fold();
    let [fr, fg, fb, _] = fold.to_array();
    if spread {
        // Shade toward the fold.
        let fold_w = 26.0;
        let (x_fold, dir) = if side == 0 {
            (r.right(), -1.0)
        } else {
            (r.left(), 1.0)
        };
        let steps = 10;
        for k in 0..steps {
            let t0 = k as f32 / steps as f32;
            let a = ((1.0 - t0) * (1.0 - t0) * strength) as u8;
            let x0 = x_fold + dir * fold_w * t0;
            let x1 = x_fold + dir * fold_w * (t0 + 1.0 / steps as f32);
            let rr = Rect::from_x_y_ranges(x0.min(x1)..=x0.max(x1), r.y_range());
            p.rect_filled(rr, 0.0, Color32::from_rgba_unmultiplied(fr, fg, fb, a));
        }
    }
}

/// Use `t` in `ctx`: its colours for the reader's bar, menus and
/// popups (in egui's `theme` style, the one in use).
fn apply_theme(ctx: &egui::Context, egui_theme: egui::Theme, t: Theme) {
    let visuals = t.visuals();
    theme::set_theme(ctx, t);
    let mut style = (*ctx.style_of(egui_theme)).clone();
    style.visuals = visuals;
    ctx.set_style_of(egui_theme, style);
}

/// Resolve theme `id` (built-in or custom) and apply it in `ctx`.
fn apply_theme_by_id(ctx: &egui::Context, egui_theme: egui::Theme, id: &str) {
    let t = theme::resolve(ctx, id);
    apply_theme(ctx, egui_theme, t);
}

#[cfg(test)]
mod geometry_tests {
    use super::*;

    #[test]
    fn vertical_geometry_uses_single_landscape_page() {
        let mut s = Settings::default();
        let wide = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0));
        let horiz = geometry(&s, wide);
        assert!(horiz.spread, "horizontal uses spread on wide window");

        s.vertical = true;
        for (w, h) in [(1280.0, 800.0), (1920.0, 1080.0), (800.0, 800.0)] {
            let area = Rect::from_min_size(Pos2::ZERO, vec2(w, h));
            let g = geometry(&s, area);
            assert!(!g.spread, "vertical uses one page at {w}x{h}");
            let page = g.pages[0];
            assert!(
                page.width() > page.height(),
                "landscape at {w}x{h}: {page:?}"
            );
            assert!(
                (g.content.y % s.size).abs() < 1e-3,
                "column height snaps to whole chars: {} vs {}",
                g.content.y,
                s.size
            );
            assert!(
                area.contains_rect(page),
                "page fits inside area at {w}x{h}: {page:?}"
            );
        }
    }

    #[test]
    fn custom_page_width_and_height_horizontal() {
        let area = Rect::from_min_size(Pos2::ZERO, vec2(1920.0, 1080.0));

        // Single page: default matches the original formula (max_text + 2*pad_x, full height).
        let mut s = Settings {
            spread: false,
            ..Settings::default()
        };
        assert_eq!(s.page_width, None);
        assert_eq!(s.page_height, None);
        let def = geometry(&s, area);
        assert!(!def.spread);
        let expected_w = s.size * 34.0 + 2.0 * (s.size * 2.2 * s.margins);
        let expected_h = area.height() - 36.0;
        assert!((def.pages[0].width() - expected_w).abs() < 1e-3);
        assert!((def.pages[0].height() - expected_h).abs() < 1e-3);
        assert!((def.pages[0].top() - 18.0).abs() < 1e-3);

        // Wider and shorter than default, centered vertically and horizontally.
        s.page_width = Some(1200.0);
        s.page_height = Some(640.0);
        let custom = geometry(&s, area);
        assert!((custom.pages[0].width() - 1200.0).abs() < 1e-3);
        assert!((custom.pages[0].height() - 640.0).abs() < 1e-3);
        assert!((custom.pages[0].center().x - area.center().x).abs() < 1e-3);
        assert!((custom.pages[0].center().y - area.center().y).abs() < 1e-3);
        assert!((custom.content.x % s.size).abs() < 1e-3);
        assert!(area.contains_rect(custom.pages[0]));

        // Oversized values clamp to the window's available space.
        s.page_width = Some(5000.0);
        s.page_height = Some(5000.0);
        let clamped_hi = geometry(&s, area);
        assert!((clamped_hi.pages[0].width() - (area.width() - 36.0)).abs() < 1e-3);
        assert!((clamped_hi.pages[0].height() - expected_h).abs() < 1e-3);
        assert!(area.contains_rect(clamped_hi.pages[0]));

        // Tiny values clamp to a readable minimum.
        s.page_width = Some(10.0);
        s.page_height = Some(10.0);
        let clamped_lo = geometry(&s, area);
        let b = page_bounds(&s, area);
        assert!((clamped_lo.pages[0].width() - b.min_w).abs() < 1e-3);
        assert!((clamped_lo.pages[0].height() - b.min_h).abs() < 1e-3);
        assert!(clamped_lo.content.x >= s.size * 4.0);
        assert!(clamped_lo.content.y >= s.size * 3.0);

        // Spread mode: custom width applies to each page, clamped to half the window.
        let mut spread_s = Settings {
            spread: true,
            page_width: Some(500.0),
            page_height: Some(700.0),
            ..Settings::default()
        };
        let sp = geometry(&spread_s, area);
        assert!(sp.spread);
        assert!((sp.pages[0].width() - 500.0).abs() < 1e-3);
        assert!((sp.pages[1].width() - 500.0).abs() < 1e-3);
        assert!((sp.pages[0].height() - 700.0).abs() < 1e-3);
        assert!((sp.pages[0].right() - sp.pages[1].left()).abs() < 1e-3);
        assert!(((sp.pages[0].left() + sp.pages[1].right()) / 2.0 - area.center().x).abs() < 1e-3);

        spread_s.page_width = Some(5000.0);
        let sp_max = geometry(&spread_s, area);
        assert!((sp_max.pages[0].width() - (area.width() - 54.0) / 2.0).abs() < 1e-3);
        assert!(area.contains_rect(sp_max.pages[0]));
        assert!(area.contains_rect(sp_max.pages[1]));
    }

    #[test]
    fn custom_page_width_and_height_vertical() {
        let area = Rect::from_min_size(Pos2::ZERO, vec2(1920.0, 1080.0));
        let mut s = Settings {
            vertical: true,
            ..Settings::default()
        };
        let def = geometry(&s, area);

        // Increasing height does not unexpectedly change width.
        s.page_height = Some(920.0);
        let taller = geometry(&s, area);
        assert!((taller.pages[0].height() - 920.0).abs() < 1e-3);
        assert!((taller.pages[0].width() - def.pages[0].width()).abs() < 1e-3);
        assert!((taller.content.y % s.size).abs() < 1e-3);

        // Increasing width does not change height.
        s.page_width = Some(1600.0);
        let wider = geometry(&s, area);
        assert!((wider.pages[0].width() - 1600.0).abs() < 1e-3);
        assert!((wider.pages[0].height() - 920.0).abs() < 1e-3);
        assert!(area.contains_rect(wider.pages[0]));
    }

    #[test]
    fn page_size_settings_serde_defaults_to_none() {
        let legacy: Settings = serde_json::from_str("{}").unwrap();
        assert_eq!(legacy.page_width, None);
        assert_eq!(legacy.page_height, None);

        let custom = Settings {
            page_width: Some(820.0),
            page_height: Some(640.0),
            ..Settings::default()
        };
        let json = serde_json::to_string(&custom).unwrap();
        let roundtrip: Settings = serde_json::from_str(&json).unwrap();
        assert_eq!(roundtrip.page_width, Some(820.0));
        assert_eq!(roundtrip.page_height, Some(640.0));
    }

    #[test]
    fn page_dimension_row_keeps_none_until_changed() {
        let ctx = egui::Context::default();
        let mut width = None;
        let mut height = Some(1500.0);
        let mut out = ctx.run_ui(Default::default(), |ui| {
            egui::Grid::new("test-page-dims")
                .num_columns(2)
                .show(ui, |ui| {
                    page_dimension_row(ui, "Page width", &mut width, 768.0, 168.0, 1200.0, "", "");
                    // Saved value wider than current window stays untouched if user doesn't drag it.
                    page_dimension_row(ui, "Page height", &mut height, 764.0, 200.0, 764.0, "", "");
                });
        });
        out.textures_delta.clear();
        assert_eq!(width, None);
        assert_eq!(height, Some(1500.0));
    }
}

#[cfg(test)]
mod position_tests {
    use super::*;

    fn write_test_epub(path: &Path) {
        use std::io::Write;
        let mut zip = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
        let ch_body = |tag: &str| {
            let mut body = String::from(r#"<html><meta charset="utf-8"><body>"#);
            for i in 0..40 {
                body.push_str(&format!(
                    r#"<p id="p{i}">{tag}第{i}段：{}</p>"#,
                    "春江潮水连海平海上明月共潮生滟滟随波千万里何处春江无月明。".repeat(3)
                ));
            }
            body.push_str("</body></html>");
            body
        };
        let ch0 = ch_body("甲");
        let ch1 = ch_body("乙");
        let ch2 = ch_body("丙");
        let files: &[(&str, &str)] = &[
            (
                "META-INF/container.xml",
                r#"<container><rootfiles><rootfile full-path="book.opf"/></rootfiles></container>"#,
            ),
            (
                "book.opf",
                r#"<package><metadata><title>Position robustness</title></metadata>
                   <manifest>
                     <item id="c0" href="c0.xhtml" media-type="application/xhtml+xml"/>
                     <item id="c1" href="c1.xhtml" media-type="application/xhtml+xml"/>
                     <item id="c2" href="c2.xhtml" media-type="application/xhtml+xml"/>
                   </manifest>
                   <spine>
                     <itemref idref="c0"/>
                     <itemref idref="c1"/>
                     <itemref idref="c2"/>
                   </spine></package>"#,
            ),
            ("c0.xhtml", &ch0),
            ("c1.xhtml", &ch1),
            ("c2.xhtml", &ch2),
        ];
        for &(name, body) in files {
            zip.start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(body.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
    }

    fn run_frames(ctx: &egui::Context, r: &mut Reader, size: Vec2, time: &mut f64, n: usize) {
        let mut dict = AppDict::new();
        dict.persist = false;
        let mut settings_open = false;
        for _ in 0..n {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                time: Some(*time),
                predicted_dt: 1.0 / 60.0,
                ..Default::default()
            };
            *time += 1.0 / 60.0;
            let mut out = ctx.run_ui(raw, |ui| {
                let _ = r.ui(ui, &mut dict, &mut settings_open);
                r.finish_dict(ui.ctx(), &mut dict);
            });
            out.textures_delta.clear();
        }
    }

    fn wait_ready(ctx: &egui::Context, r: &mut Reader, size: Vec2, time: &mut f64) {
        let start = std::time::Instant::now();
        while fonts::families().is_none()
            || !r.layouts.contains_key(&r.spine)
            || r.target.is_some()
            || r.progress().is_none()
        {
            run_frames(ctx, r, size, time, 1);
            assert!(start.elapsed().as_secs() < 30, "reader never became ready");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        run_frames(ctx, r, size, time, 2);
    }

    fn open_test_reader(ctx: &egui::Context, path: &Path, book_id: &str) -> Reader {
        let mut r = Reader::open(path, Some(book_id), false, ctx).unwrap();
        r.persist = false;
        r.settings = Settings {
            spread: false,
            size: 20.0,
            ..Settings::default()
        };
        r
    }

    #[test]
    fn escape_closes_one_reader_control_at_a_time() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.epub");
        write_test_epub(&path);
        let ctx = egui::Context::default();
        crate::install_fonts(&ctx);
        let mut reader = open_test_reader(&ctx, &path, "escape-test");
        let size = vec2(1200.0, 800.0);
        let mut time = 1.0;
        wait_ready(&ctx, &mut reader, size, &mut time);
        let mut dict = AppDict::new();
        dict.persist = false;
        let mut app_settings_open = false;

        let mut escape = |reader: &mut Reader| {
            time += 1.0 / 60.0;
            let mut open = false;
            let mut frame = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                    time: Some(time),
                    events: vec![egui::Event::Key {
                        key: Key::Escape,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    }],
                    ..Default::default()
                },
                |ui| {
                    open = reader.ui(ui, &mut dict, &mut app_settings_open);
                    reader.finish_dict(ui.ctx(), &mut dict);
                },
            );
            frame.textures_delta.clear();
            open
        };

        reader.search.open = true;
        reader.settings_open = true;
        let dropdown = egui::Id::unique("escape-test-dropdown");
        egui::Popup::open_id(&ctx, dropdown);
        assert!(escape(&mut reader));
        assert!(!egui::Popup::is_id_open(&ctx, dropdown));
        assert!(reader.settings_open && reader.search.open);

        assert!(escape(&mut reader));
        assert!(!reader.settings_open && reader.search.open);

        reader.selection = Some(0..2);
        assert!(escape(&mut reader));
        assert!(reader.selection.is_none() && reader.search.open);

        assert!(escape(&mut reader));
        assert!(!reader.search.open);
        assert!(!escape(&mut reader));
    }

    #[test]
    fn chapter_transition_and_font_change_never_jump_or_lose_position() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.epub");
        write_test_epub(&path);

        let ctx = egui::Context::default();
        crate::install_fonts(&ctx);
        let size = vec2(1200.0, 800.0);
        let mut time = 1.0;

        let mut r = open_test_reader(&ctx, &path, "pos-test-1");
        r.go_chapter(0, Target::Offset(0));
        wait_ready(&ctx, &mut r, size, &mut time);
        let g = r.drawn.unwrap();

        // Walk to the last page of chapter 0 so `r.offset` is large.
        let ch0_pages = r.layouts[&0].pages.len();
        assert!(
            ch0_pages >= 4,
            "chapter 0 should span multiple pages: {ch0_pages}"
        );
        for _ in 0..ch0_pages - 1 {
            r.next(&g);
        }
        assert_eq!(r.spine, 0);
        assert_eq!(r.page, ch0_pages - 1);
        let ch0_end_offset = r.offset;
        assert!(
            ch0_end_offset > 500,
            "expected large end offset, got {ch0_end_offset}"
        );

        // Turn into chapter 1: offset and persistent_position must immediately become (1, 0).
        r.next(&g);
        assert_eq!(r.spine, 1);
        assert_eq!(r.offset, 0);
        assert_eq!(
            r.persistent_position(),
            Position {
                spine: 1,
                offset: 0
            }
        );
        wait_ready(&ctx, &mut r, size, &mut time);
        assert_eq!((r.spine, r.page, r.offset), (1, 0, 0));

        // Change sans-serif font (and body text to sans): must stay at page 0, offset 0!
        let fams = fonts::families().unwrap();
        let alt_font = fams
            .iter()
            .find(|f| {
                !f.name
                    .eq_ignore_ascii_case(r.settings.sans.as_deref().unwrap_or(""))
            })
            .map(|f| f.name.clone())
            .unwrap_or_else(|| fonts::BUNDLED.to_owned());
        r.settings.sans = Some(alt_font);
        r.settings.sans_default = true;
        time += 0.5;
        run_frames(&ctx, &mut r, size, &mut time, 4);
        wait_ready(&ctx, &mut r, size, &mut time);
        assert_eq!(
            (r.spine, r.page, r.offset),
            (1, 0, 0),
            "changing sans-serif font on page 0 of a new chapter must not jump forward"
        );
        assert_eq!(
            r.persistent_position(),
            Position {
                spine: 1,
                offset: 0
            }
        );

        // Advance deep into chapter 1, then jump back to chapter 1 start via Target::Offset(0)
        // (same path as Contents menu): offset and persistent_position must immediately reset to 0.
        let g = r.drawn.unwrap();
        for _ in 0..3 {
            r.next(&g);
        }
        assert!(r.page >= 3 && r.offset > 500);

        // A WebView UTF-16 position can return to this passage after desktop reflow.
        let chapter = r.chapter(1).unwrap();
        let offsets = hanstat_reading_core::position::ChapterOffsets::new(&chapter.chars);
        let source = r.layouts[&1].page_first_src(r.page).unwrap();
        let phone_offset = offsets.to_utf16(source).unwrap();
        let returned_source = offsets.to_source(phone_offset).unwrap();
        r.settings.sans_default = false;
        r.go_chapter(1, Target::Src(returned_source));
        time += 0.5;
        run_frames(&ctx, &mut r, size, &mut time, 4);
        wait_ready(&ctx, &mut r, size, &mut time);
        assert!(r.layouts[&1].page_src(r.page).contains(&source));

        r.go_chapter(1, Target::Offset(0));
        assert_eq!(r.offset, 0);
        assert_eq!(
            r.persistent_position(),
            Position {
                spine: 1,
                offset: 0
            }
        );
        wait_ready(&ctx, &mut r, size, &mut time);
        assert_eq!((r.spine, r.page, r.offset), (1, 0, 0));
        assert_eq!(
            r.persistent_position(),
            Position {
                spine: 1,
                offset: 0
            }
        );
    }

    #[test]
    fn prev_across_chapters_spread_toggle_and_reflows_stay_consistent() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.epub");
        write_test_epub(&path);

        let ctx = egui::Context::default();
        crate::install_fonts(&ctx);
        let size = vec2(1920.0, 1080.0);
        let mut time = 1.0;

        let mut r = open_test_reader(&ctx, &path, "pos-test-2");
        r.go_chapter(1, Target::Offset(0));
        wait_ready(&ctx, &mut r, size, &mut time);

        // Prev from chapter 1 page 0 -> chapter 0 Target::Last.
        // Even before layout finishes, persistent_position must not report (0, 0).
        let g = r.drawn.unwrap();
        r.prev(&g);
        assert_eq!(r.spine, 0);
        let pending_pos = r.persistent_position();
        assert_eq!(pending_pos.spine, 0);
        assert!(
            pending_pos.offset > 500,
            "prev to previous chapter must not report offset 0 before layout: {pending_pos:?}"
        );
        wait_ready(&ctx, &mut r, size, &mut time);
        let last_page = r.layouts[&0].pages.len() - 1;
        assert_eq!(r.page, last_page);
        assert_eq!(r.offset, r.layouts[&0].page_offset(last_page));

        // Move to an odd page (page 3) in one-page mode on a wide window where
        // content width is identical in 1-page and 2-page spread modes.
        r.go_chapter(1, Target::Offset(0));
        wait_ready(&ctx, &mut r, size, &mut time);
        let g = r.drawn.unwrap();
        for _ in 0..3 {
            r.next(&g);
        }
        assert_eq!(r.page, 3);
        let anchor_offset = r.offset;
        assert!(anchor_offset > 0);

        // Toggle Two pages -> spread 2..3, anchor offset preserved.
        r.settings.spread = true;
        run_frames(&ctx, &mut r, size, &mut time, 3);
        wait_ready(&ctx, &mut r, size, &mut time);
        assert_eq!(r.page, 2);
        assert_eq!(r.offset, anchor_offset);

        // Toggle back to One page -> returns to exact page 3 (not stuck on page 2!).
        r.settings.spread = false;
        run_frames(&ctx, &mut r, size, &mut time, 3);
        wait_ready(&ctx, &mut r, size, &mut time);
        assert_eq!(r.page, 3);
        assert_eq!(r.offset, anchor_offset);

        // Repeated font size & vertical/horizontal reflows must not drift `r.offset`.
        for (sz, vert) in [(26.0, false), (16.0, false), (20.0, true), (20.0, false)] {
            r.settings.size = sz;
            r.settings.vertical = vert;
            time += 0.5;
            run_frames(&ctx, &mut r, size, &mut time, 4);
            wait_ready(&ctx, &mut r, size, &mut time);
            assert_eq!(
                r.offset, anchor_offset,
                "reflow (size={sz}, vertical={vert}) must not drift offset"
            );
        }
        assert_eq!(r.page, 3);

        // Peek via search after advancing, and verify persistent_position keeps the pre-peek place.
        let pre_peek = Position {
            spine: r.spine,
            offset: r.offset,
        };
        r.search_go(search::Hit {
            spine: 2,
            range: 0..4,
            before: String::new(),
            text: String::new(),
            after: String::new(),
        });
        assert_eq!(r.persistent_position(), pre_peek);
        wait_ready(&ctx, &mut r, size, &mut time);
        assert_eq!(r.spine, 2);
        assert_eq!(r.persistent_position(), pre_peek);
        r.peek_back();
        wait_ready(&ctx, &mut r, size, &mut time);
        assert_eq!((r.spine, r.page, r.offset), (1, 3, anchor_offset));

        // The search sidebar closes on going to a result, unless kept open
        // (which is saved).
        let hit = search::Hit {
            spine: 2,
            range: 0..4,
            before: String::new(),
            text: String::new(),
            after: String::new(),
        };
        r.search.show();
        r.search_go(hit.clone());
        assert!(!r.search.open);
        r.peek_back();
        wait_ready(&ctx, &mut r, size, &mut time);
        r.search.keep_open = true;
        r.search.show();
        r.search_go(hit);
        assert!(r.search.open);
        run_frames(&ctx, &mut r, size, &mut time, 1);
        assert!(r.settings.search_keep_open && r.search.open);
        r.peek_back();
        wait_ready(&ctx, &mut r, size, &mut time);
        assert_eq!((r.spine, r.page, r.offset), (1, 3, anchor_offset));
    }

    #[test]
    fn settings_serde_backwards_compatible_without_vn_fields() {
        let s: Settings = serde_json::from_str(r#"{"size": 22.0, "vertical": true}"#).unwrap();
        assert_eq!(s.size, 22.0);
        assert!(s.vertical);
        assert_eq!(s.paragraph_spacing, None);
        assert!(!s.search_keep_open);
        assert_eq!(s.view_mode, vn::ViewMode::Pages);
        assert_eq!(s.vn, vn::VnSettings::default());
        assert!(s.vn.typewriter);
        assert_eq!(s.vn.reveal_cps, 50.0);
        assert_eq!(s.vn.placement, vn::VnPlacement::Center);
        assert_eq!(s.vn.context_lines, 1);
        assert!(!s.vn.voice_on_step);
    }

    #[test]
    fn vn_mode_round_trip_horizontal_vertical_and_reveal() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.epub");
        write_test_epub(&path);

        let ctx = egui::Context::default();
        crate::install_fonts(&ctx);
        let size = vec2(1200.0, 800.0);
        let mut time = 1.0;

        let mut r = open_test_reader(&ctx, &path, "vn-test-1");
        r.go_chapter(0, Target::Offset(0));
        wait_ready(&ctx, &mut r, size, &mut time);
        let g = r.drawn.unwrap();
        r.next(&g);
        let saved_offset = r.offset;
        assert!(saved_offset > 0);

        // Switch Pages -> Visual Novel: preserves reading place and draws VN card.
        r.settings.view_mode = vn::ViewMode::VisualNovel;
        r.on_view_mode_changed(vn::ViewMode::Pages);
        run_frames(&ctx, &mut r, size, &mut time, 4);
        assert!(r.probe.vn_card.is_some(), "VN card should render");
        assert!(
            r.vn.slide > 0,
            "VN should land past slide 0 for non-zero offset"
        );
        let start_slide = r.vn.slide;

        // Typewriter reveal (default 50 ch/s): stepping forward starts an unfinished
        // reveal; first vn_next finishes it without skipping, second advances!
        assert!(
            r.vn.reveal.finished,
            "mode-switch landing should be instant"
        );
        r.vn_next(time);
        assert_eq!(r.vn.slide, start_slide + 1);
        assert!(
            !r.vn.reveal.finished,
            "forward step starts typewriter reveal"
        );
        r.vn_next(time + 0.02);
        assert_eq!(
            r.vn.slide,
            start_slide + 1,
            "first advance while revealing completes current slide"
        );
        assert!(r.vn.reveal.finished);
        r.vn_next(time + 0.05);
        assert_eq!(r.vn.slide, start_slide + 2);

        // Stepping back is always instant.
        r.vn_prev(time + 0.1);
        assert_eq!(r.vn.slide, start_slide + 1);
        assert!(r.vn.reveal.finished);

        // Vertical VN + Centered & Bottom placement + 2 ghost context lines all render cleanly.
        let before_vert_offset = r.offset;
        for (vert, placement, ctx_lines) in [
            (true, vn::VnPlacement::Center, 1),
            (true, vn::VnPlacement::Bottom, 2),
            (false, vn::VnPlacement::Bottom, 2),
            (false, vn::VnPlacement::Center, 1),
        ] {
            r.settings.vertical = vert;
            r.settings.vn.placement = placement;
            r.settings.vn.context_lines = ctx_lines;
            run_frames(&ctx, &mut r, size, &mut time, 3);
            assert!(
                r.probe.vn_card.is_some(),
                "VN card should render for vert={vert}, placement={placement:?}"
            );
            assert_eq!(r.offset, before_vert_offset);
        }

        // Hide card (H) & restore via vn_next without skipping slide.
        let slide_before_hide = r.vn.slide;
        r.vn.card_hidden = true;
        run_frames(&ctx, &mut r, size, &mut time, 2);
        assert!(r.probe.vn_card.is_none());
        r.vn_next(time);
        assert!(!r.vn.card_hidden);
        assert_eq!(r.vn.slide, slide_before_hide);

        // Backlog drawer open & close via Esc.
        r.vn.backlog_open = true;
        r.vn.backlog_scroll_bottom = true;
        run_frames(&ctx, &mut r, size, &mut time, 2);
        let mut raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
            time: Some(time),
            ..Default::default()
        };
        raw.events.push(egui::Event::Key {
            key: Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        });
        time += 0.05;
        let mut dict = AppDict::new();
        dict.persist = false;
        let mut settings_open = false;
        let _ = ctx.run_ui(raw, |ui| {
            assert!(
                r.ui(ui, &mut dict, &mut settings_open),
                "Esc closes Backlog, not the reader"
            );
            r.finish_dict(ui.ctx(), &mut dict);
        });
        assert!(!r.vn.backlog_open);

        // Search peek & Back in VN mode preserves pre-peek place.
        let pre_peek = r.persistent_position();
        r.search_go(search::Hit {
            spine: 2,
            range: 0..4,
            before: String::new(),
            text: String::new(),
            after: String::new(),
        });
        run_frames(&ctx, &mut r, size, &mut time, 4);
        assert_eq!(r.spine, 2);
        assert_eq!(r.persistent_position(), pre_peek);
        r.peek_back();
        run_frames(&ctx, &mut r, size, &mut time, 4);
        assert_eq!(r.spine, pre_peek.spine);
        assert_eq!(r.offset, pre_peek.offset);

        // Switch Visual Novel -> Pages: lands on matching offset.
        let vn_offset = r.offset;
        r.settings.view_mode = vn::ViewMode::Pages;
        r.on_view_mode_changed(vn::ViewMode::VisualNovel);
        wait_ready(&ctx, &mut r, size, &mut time);
        assert_eq!(r.offset, vn_offset);
    }

    #[test]
    fn vn_mode_chapter_crossing_and_tracker_han_accuracy() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.epub");
        write_test_epub(&path);

        let ctx = egui::Context::default();
        crate::install_fonts(&ctx);
        let size = vec2(1200.0, 800.0);
        let mut time = 1.0;

        let mut r = open_test_reader(&ctx, &path, "vn-stats-test");
        r.settings.view_mode = vn::ViewMode::VisualNovel;
        r.settings.vn.typewriter = false; // instant for crisp single-step counting
        r.go_chapter(0, Target::Offset(0));
        let wait_vn = |r: &mut Reader, time: &mut f64| {
            let start = std::time::Instant::now();
            while fonts::families().is_none()
                || r.vn_chapter(r.spine).is_none()
                || r.target.is_some()
                || r.probe.vn_card.is_none()
            {
                run_frames(&ctx, r, size, time, 1);
                assert!(
                    start.elapsed().as_secs() < 30,
                    "VN reader never became ready"
                );
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        };
        wait_vn(&mut r, &mut time);
        let (_, vn0) = r.vn_chapter(0).unwrap();
        assert!(vn0.slides.len() >= 4);
        assert_eq!(r.vn.slide, 0);

        // Ensure tracker is running with a clean session baseline.
        r.tracker.restart(crate::reading_stats::now());
        if !r.tracker.running() {
            r.stats_toggle();
        }
        run_frames(&ctx, &mut r, size, &mut time, 1);
        assert!(
            r.tracker.running(),
            "tracker state: {:?}",
            r.tracker.state()
        );

        // Step forward 3 slides -> tracker credits exact Han count of slides 0..3.
        for _ in 0..3 {
            r.vn_next(time);
            run_frames(&ctx, &mut r, size, &mut time, 1);
        }
        assert_eq!(r.vn.slide, 3);
        let expected_han = vn0.slide_han(3) as u64;
        assert_eq!(r.tracker.totals.read_chars, expected_han);

        // Step back 1 slide then forward 1 slide -> zero double-counting!
        r.vn_prev(time);
        run_frames(&ctx, &mut r, size, &mut time, 1);
        r.vn_next(time);
        run_frames(&ctx, &mut r, size, &mut time, 1);
        assert_eq!(r.tracker.totals.read_chars, expected_han);

        // Jump to last slide of chapter 0, then step into chapter 1.
        r.vn_end(time);
        run_frames(&ctx, &mut r, size, &mut time, 1);
        assert_eq!(r.vn.slide, vn0.slides.len() - 1);
        r.vn_next(time);
        assert_eq!(r.spine, 1);
        wait_vn(&mut r, &mut time);
        assert_eq!((r.spine, r.vn.slide, r.offset), (1, 0, 0));
    }

    #[test]
    fn vn_mode_theme_roundtrip_keeps_glyph_uvs_valid() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.epub");
        write_test_epub(&path);

        let ctx = egui::Context::default();
        crate::install_fonts(&ctx);
        let size = vec2(1200.0, 800.0);
        let mut time = 1.0;

        let mut r = open_test_reader(&ctx, &path, "vn-theme-uv-test");
        r.settings.view_mode = vn::ViewMode::VisualNovel;
        r.settings.vn.typewriter = false;
        r.go_chapter(0, Target::Offset(0));

        let wait_vn = |r: &mut Reader, time: &mut f64| {
            let start = std::time::Instant::now();
            while fonts::families().is_none()
                || r.vn_chapter(r.spine).is_none()
                || r.target.is_some()
                || r.probe.vn_card.is_none()
            {
                run_frames(&ctx, r, size, time, 1);
                assert!(
                    start.elapsed().as_secs() < 30,
                    "VN reader never became ready"
                );
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        };

        // Start on a light theme (Ecru) so slide 0's galleys are cached in the light atlas.
        let egui_theme = r.prev_style.as_ref().map_or(ctx.theme(), |p| p.0);
        r.settings.theme = "ecru".to_owned();
        apply_theme_by_id(&ctx, egui_theme, "ecru");
        wait_vn(&mut r, &mut time);
        run_frames(&ctx, &mut r, size, &mut time, 2);

        // Switch light -> dark (wipes font atlas), then back dark -> light (wipes again).
        r.settings.theme = "catppuccin-mocha".to_owned();
        apply_theme_by_id(&ctx, egui_theme, "catppuccin-mocha");
        run_frames(&ctx, &mut r, size, &mut time, 3);

        r.settings.theme = "ecru".to_owned();
        apply_theme_by_id(&ctx, egui_theme, "ecru");

        // Paint extra UI text right before the reader on the first light frame so any
        // stale UVs from the first Ecru atlas cannot accidentally line up with the new one.
        let mut painted_card_galleys: Vec<Arc<egui::Galley>> = Vec::new();
        let mut dict = AppDict::new();
        dict.persist = false;
        let mut settings_open = false;
        for pass in 0..3 {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                time: Some(time),
                predicted_dt: 1.0 / 60.0,
                ..Default::default()
            };
            time += 1.0 / 60.0;
            let mut out = ctx.run_ui(raw, |ui| {
                let _ = ui.painter().layout_no_wrap(
                    "ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789abcdefghijklmnopqrstuvwxyz".to_owned(),
                    egui::FontId::proportional(15.0),
                    Color32::BLACK,
                );
                let _ = r.ui(ui, &mut dict, &mut settings_open);
                r.finish_dict(ui.ctx(), &mut dict);
            });
            out.textures_delta.clear();
            if pass == 2 {
                let card = r.probe.vn_card.expect("VN card must be rendered");
                fn collect(
                    shapes: &[egui::epaint::ClippedShape],
                    card: Rect,
                    out: &mut Vec<Arc<egui::Galley>>,
                ) {
                    for cs in shapes {
                        match &cs.shape {
                            egui::Shape::Text(t) if card.contains(t.pos) => {
                                out.push(t.galley.clone());
                            }
                            egui::Shape::Vec(v) => {
                                for s in v {
                                    if let egui::Shape::Text(t) = s
                                        && card.contains(t.pos)
                                    {
                                        out.push(t.galley.clone());
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                }
                collect(&out.shapes, card, &mut painted_card_galleys);
            }
        }
        assert!(
            !painted_card_galleys.is_empty(),
            "expected text galleys painted inside the VN card"
        );

        // Every glyph's uv_rect in the painted VN card galleys must match a fresh layout
        // in the current font atlas (no stale UVs from before the theme-switch atlas reset).
        let uvs = |g: &egui::Galley| {
            g.rows
                .iter()
                .flat_map(|row| row.glyphs.iter().map(|gl| gl.uv_rect))
                .collect::<Vec<_>>()
        };
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
            time: Some(time),
            predicted_dt: 1.0 / 60.0,
            ..Default::default()
        };
        let _ = ctx.run_ui(raw, |ui| {
            for g in &painted_card_galleys {
                let fresh = ui.fonts_mut(|f| f.layout_job((*g.job).clone()));
                assert_eq!(
                    uvs(g),
                    uvs(&fresh),
                    "VN card galley {:?} has stale atlas UVs after light -> dark -> light theme switch",
                    g.text()
                );
            }
        });
    }

    #[test]
    fn mouse_wheel_margin_click_custom_shortcuts_bottom_bar_and_toc_format() {
        // 1. Settings backwards compatibility & BottomBarSettings defaults.
        let legacy: Settings = serde_json::from_str("{}").unwrap();
        assert!(legacy.mouse_wheel);
        assert!(legacy.click_margins);
        assert_eq!(legacy.bottom_bar, BottomBarSettings::default());
        assert!(legacy.bottom_bar.page_number);
        assert!(legacy.bottom_bar.book_time_left);
        assert!(!legacy.bottom_bar.chapter_percent);
        assert!(!legacy.bottom_bar.book_percent);

        // 2. TOC plain-text formatting respects indentation depth.
        let toc = vec![
            epub::TocEntry {
                label: "第一卷".into(),
                spine: 0,
                fragment: None,
                depth: 0,
            },
            epub::TocEntry {
                label: "第一章 启程".into(),
                spine: 0,
                fragment: None,
                depth: 1,
            },
            epub::TocEntry {
                label: "第一节".into(),
                spine: 1,
                fragment: None,
                depth: 2,
            },
        ];
        let labels = toc_labels(&toc);
        assert_eq!(
            format_toc(&toc, &labels, None),
            "第一卷\n  第一章 启程\n    第一节"
        );
        assert_eq!(
            format_toc(&toc, &labels, Some(&[0, 12345, 800])),
            "第一卷\t0\n  第一章 启程\t12,345\n    第一节\t800"
        );

        // 3. Mouse wheel, margin clicks, custom reader shortcuts, and bottom bar toggles.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.epub");
        write_test_epub(&path);
        let ctx = egui::Context::default();
        crate::install_fonts(&ctx);
        let size = vec2(1200.0, 800.0);
        let mut time = 1.0;
        let mut r = open_test_reader(&ctx, &path, "improvements-test");
        wait_ready(&ctx, &mut r, size, &mut time);
        assert_eq!(r.page, 0);

        let mut dict = AppDict::new();
        dict.persist = false;
        let mut app_settings_open = false;

        let mut send = |r: &mut Reader, events: Vec<egui::Event>| -> bool {
            time += 1.0 / 60.0;
            let mut open = true;
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                    time: Some(time),
                    predicted_dt: 1.0 / 60.0,
                    events,
                    ..Default::default()
                },
                |ui| {
                    open = r.ui(ui, &mut dict, &mut app_settings_open);
                    r.finish_dict(ui.ctx(), &mut dict);
                },
            );
            out.textures_delta.clear();
            open
        };

        // One notch of a mouse wheel, as winit reports it on Windows.
        let notch = |y: f32| egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Line,
            delta: vec2(0.0, y),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers: egui::Modifiers::NONE,
        };

        // Mouse wheel disabled: wheel does NOT turn page.
        r.settings.mouse_wheel = false;
        send(&mut r, vec![notch(-1.0)]);
        assert_eq!(r.page, 0, "wheel disabled must not turn page");

        // Mouse wheel enabled: each single notch turns a page.
        r.settings.mouse_wheel = true;
        send(&mut r, vec![notch(-1.0)]);
        assert_eq!(r.page, 1, "one notch down turns page forward");
        for _ in 0..10 {
            send(&mut r, vec![]);
        }
        send(&mut r, vec![notch(1.0)]);
        assert_eq!(r.page, 0, "one notch up turns page back");
        // A precise wheel's half notches add up to a page.
        send(&mut r, vec![notch(-0.5)]);
        assert_eq!(r.page, 0, "half a notch doesn't turn yet");
        send(&mut r, vec![notch(-0.5)]);
        assert_eq!(r.page, 1, "two half notches turn a page");

        // Margin clicks disabled: clicking right margin does NOT turn page.
        let g = r.drawn.unwrap();
        let right_margin = pos2(g.pages[0].right() + 20.0, g.pages[0].center().y);
        let click_at = |p: Pos2| {
            vec![
                egui::Event::PointerMoved(p),
                egui::Event::PointerButton {
                    pos: p,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerButton {
                    pos: p,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ]
        };
        r.settings.click_margins = false;
        send(&mut r, click_at(right_margin));
        assert_eq!(r.page, 1, "margin click disabled must not turn page");

        // Margin clicks enabled: clicking right margin turns page forward.
        r.settings.click_margins = true;
        send(&mut r, click_at(right_margin));
        assert_eq!(r.page, 2, "margin click enabled turns page forward");

        // Custom keyboard shortcut: bind J to NextPage, Q to CloseReader.
        r.shortcuts.clear(crate::shortcuts::ReaderAction::NextPage);
        r.shortcuts.add(
            crate::shortcuts::ReaderAction::NextPage,
            egui::KeyboardShortcut::new(egui::Modifiers::NONE, Key::J),
        );
        r.shortcuts.replace(
            crate::shortcuts::ReaderAction::CloseReader,
            0,
            egui::KeyboardShortcut::new(egui::Modifiers::NONE, Key::Q),
        );
        let press = |k: Key| {
            vec![egui::Event::Key {
                key: k,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }]
        };
        // Unbound ArrowRight no longer turns page.
        assert!(send(&mut r, press(Key::ArrowRight)));
        assert_eq!(r.page, 2);
        // Custom J turns page forward.
        assert!(send(&mut r, press(Key::J)));
        assert_eq!(r.page, 3);
        // Esc no longer closes reader since CloseReader is Q.
        assert!(send(&mut r, press(Key::Escape)));

        // Bottom bar customization: hiding book_time_left hides "Book ...", keeping "Chapter ...".
        let now_ts = crate::reading_stats::now();
        r.settings.bottom_bar = BottomBarSettings::default();
        let full_line = r.stats_line(now_ts).expect("stats line shown by default");
        assert!(!full_line.left.is_empty());
        let right_full = full_line.right.as_ref().expect("time left shown");
        assert!(right_full.0[0].contains("Chapter"));
        assert!(!right_full.0[0].contains(" / "), "chars off by default");

        r.settings.bottom_bar.book_time_left = false;
        let no_book = r.stats_line(now_ts).unwrap();
        let right_ch = no_book.right.as_ref().unwrap();
        assert!(right_ch.0[0].contains("Chapter"));
        assert!(!right_ch.0[0].contains("Book"));

        r.settings.bottom_bar.chapter_time_left = false;
        let no_time_left = r.stats_line(now_ts).unwrap();
        assert!(no_time_left.right.is_none());

        // Chapter characters alone: "Chapter <through> / <total>", nothing else.
        r.settings.bottom_bar.chapter_chars = true;
        let ch_chars = r.stats_line(now_ts).unwrap();
        let (texts, hover) = ch_chars.right.as_ref().expect("chapter chars shown");
        assert!(
            texts[0].starts_with("Chapter ")
                && texts[0].contains(" / ")
                && !texts[0].contains("min"),
            "{texts:?}"
        );
        assert!(hover.contains("out of the chapter total"), "{hover}");
        r.settings.bottom_bar.chapter_chars = false;

        // Chapter and book percentages through this page.
        r.settings.bottom_bar.chapter_percent = true;
        r.settings.bottom_bar.book_percent = true;
        let percentages = r.stats_line(now_ts).unwrap();
        let (texts, hover) = percentages.right.as_ref().expect("percentages shown");
        assert!(
            texts[0].starts_with("Chapter ")
                && texts[0].contains("% · Book ")
                && texts[0].ends_with('%'),
            "{texts:?}"
        );
        assert!(
            hover.contains("as a percentage of the chapter and the book"),
            "{hover}"
        );
        r.settings.bottom_bar.chapter_percent = false;
        r.settings.bottom_bar.book_percent = false;

        r.settings.bottom_bar.session_time = false;
        r.settings.bottom_bar.session_chars = false;
        r.settings.bottom_bar.session_speed = false;
        r.settings.bottom_bar.goal_bar = false;
        assert!(r.stats_line(now_ts).is_none());

        // Custom CloseReader (Q) closes reader.
        assert!(!send(&mut r, press(Key::Q)));
    }

    #[test]
    fn continuous_scroll_progress_reflow_and_anti_double_count_stats() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.epub");
        write_test_epub(&path);
        let ctx = egui::Context::default();
        crate::install_fonts(&ctx);
        let mut r = open_test_reader(&ctx, &path, "continuous-scroll-test");
        r.settings.view_mode = vn::ViewMode::Scroll;
        let size = vec2(1200.0, 800.0);
        let mut time = 1.0;
        wait_ready(&ctx, &mut r, size, &mut time);
        assert!(r.scroll_state.max_y > 200.0, "chapter must be scrollable");
        assert_eq!(r.scroll_state.y, 0.0);
        assert_eq!(r.offset, 0);

        // Smooth reading scroll forward credits characters once.
        assert!(r.scroll_by(320.0, true));
        run_frames(&ctx, &mut r, size, &mut time, 2);
        let offset_after_1 = r.offset;
        let chars_after_1 = r.tracker.totals.read_chars;
        assert!(offset_after_1 > 0, "offset must advance on scroll");
        assert!(chars_after_1 > 0, "reading scroll must credit chars");
        assert_eq!(
            r.persistent_position(),
            Position {
                spine: 0,
                offset: offset_after_1
            }
        );

        // Scrolling back up and down over the exact same lines must NEVER double-count.
        assert!(r.scroll_by(-320.0, true));
        run_frames(&ctx, &mut r, size, &mut time, 2);
        assert_eq!(r.tracker.totals.read_chars, 0);
        assert!(r.scroll_by(320.0, true));
        run_frames(&ctx, &mut r, size, &mut time, 2);
        assert_eq!(
            r.tracker.totals.read_chars, chars_after_1,
            "re-scrolling back and forth must not double-count characters"
        );

        // Scrollbar / Home / End jumps must NEVER falsely award unread characters.
        r.scroll_end();
        run_frames(&ctx, &mut r, size, &mut time, 2);
        assert_eq!(
            r.tracker.totals.read_chars, chars_after_1,
            "End jump must not inflate read_chars"
        );
        let end_offset = r.offset;
        assert!(end_offset > offset_after_1);

        // Stepping to next chapter from the bottom credits the remaining final viewport.
        let ch0_han = r.layouts[&0].han_total as u64;
        let base_han_before_next = r.tracker.base().unwrap().han as u64;
        let expected_remaining = ch0_han.saturating_sub(base_han_before_next);
        r.scroll_next_chapter();
        wait_ready(&ctx, &mut r, size, &mut time);
        assert_eq!(r.spine, 1);
        assert_eq!(r.scroll_state.y, 0.0);
        assert_eq!(
            r.tracker.totals.read_chars,
            chars_after_1 + expected_remaining,
            "advancing from chapter bottom must credit the final visible screen"
        );

        // Scroll into chapter 1, then resize + change font size + round-trip through Pages mode.
        assert!(r.scroll_by(420.0, true));
        run_frames(&ctx, &mut r, size, &mut time, 2);
        let anchor_offset = r.offset;
        assert!(anchor_offset > 100);

        r.settings.size = 28.0;
        let narrow = vec2(740.0, 620.0);
        time += 0.3;
        wait_ready(&ctx, &mut r, narrow, &mut time);
        assert!(
            r.offset.abs_diff(anchor_offset) <= 40,
            "font/window reflow must keep anchor line: got {} vs {}",
            r.offset,
            anchor_offset
        );

        // Round-trip Scroll -> Pages -> Scroll keeps the same passage.
        r.settings.view_mode = vn::ViewMode::Pages;
        r.on_view_mode_changed(vn::ViewMode::Scroll);
        wait_ready(&ctx, &mut r, narrow, &mut time);
        assert!(r.offset.abs_diff(anchor_offset) <= 40);

        r.settings.view_mode = vn::ViewMode::Scroll;
        r.on_view_mode_changed(vn::ViewMode::Pages);
        wait_ready(&ctx, &mut r, narrow, &mut time);
        assert!(r.offset.abs_diff(anchor_offset) <= 40);
    }
}

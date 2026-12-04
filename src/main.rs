#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use crate::icons::{
    ARROW_CLOCKWISE, ARROW_COUNTER_CLOCKWISE, ARROW_U_UP_LEFT, BOOK_BOOKMARK, BOOK_OPEN, BOOKS,
    CARET_DOWN, CARET_UP, CHECK, DOWNLOAD, EXPORT, FLOPPY_DISK, FOLDER_OPEN, GEAR, HOURGLASS,
    HOUSE, INFO, LIGHTBULB, LIST_CHECKS, MAGNIFYING_GLASS, MOON, PAUSE_CIRCLE, SUN, WARNING, X,
};
use eframe::egui::{self, Color32, RichText};
use egui_extras::{Column, TableBuilder};
use hanstat::analyze::{self, Prepared, Report};
use hanstat::anki::{self, BookCoverage, ByStatus, Difficulty, Status};
use hanstat::books;
use hanstat::cache::Cache;
use hanstat::discover::{self, Candidate};
use hanstat::extract::{Book, EncodingChoice, InputOptions, LanguageChoice, SectionKind};
use hanstat::history::{self, History};
use hanstat::known;
use hanstat::plan;
use hanstat::profile::{self, Profile};
use hanstat::script::Variant;
use hanstat::search;
use hanstat::segment::SegmenterKind;
use hanstat::settings::{self, Settings};
use hanstat::style;
use hanstat::update::{self, Release};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Arc, Mutex};

mod book_series;
mod book_transfer;
mod chapter_lengths;
mod charts;
mod duchinese;
mod duru;
mod home;
mod icons;
mod library_books;
mod library_columns;
mod library_reading;
mod library_stats;
mod mascot;
mod navigation;
mod palette;
mod png_report;
mod popup_info;
mod portal;
mod raster;
mod read_books;
mod read_words;
mod reader;
mod reading_stats;
mod secret;
mod shortcuts;
mod slow_chinese;
mod startup;
mod style_scale;
mod whats_new;
mod window_frame;

use library_columns::HistCol;
use library_stats::StatsState;
use shortcuts::{Action, ReaderAction, ReaderShortcuts, Shortcuts};
use style_scale::StyleScale;

fn main() -> std::process::ExitCode {
    // hanstat [file...] [--tab overview|characters|words|sections|notes|library|path|stats]
    // Several files are analysed one after another and the last is shown.
    let mut paths = Vec::new();
    let mut tab = None;
    // --tab library / path / stats: start in the Library view, on its books, the reading
    // path or its statistics
    // (`history`, its name before, still works).
    let mut history_tab = None;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        if a == "--tab" {
            tab = Some(match args.next().as_deref() {
                Some("characters") => Tab::Characters,
                Some("words") => Tab::Words,
                Some("sections") => Tab::Sections,
                Some("notes") => Tab::Notes,
                Some("reading") => Tab::ReadWords,
                Some("suggestions") => Tab::Suggestions,
                Some("library" | "history") => {
                    history_tab = Some(HistTab::Books);
                    Tab::Overview
                }
                Some("path") => {
                    history_tab = Some(HistTab::Path);
                    Tab::Overview
                }
                Some("stats") => {
                    history_tab = Some(HistTab::Stats);
                    Tab::Overview
                }
                _ => Tab::Overview,
            });
        } else {
            paths.push(PathBuf::from(a));
        }
    }
    // A restart may name a Library copy deleted since: nothing to open.
    let app_dir = hanstat::models::app_dir();
    startup::install_panic_hook(&app_dir);
    paths.retain(|p| !books::is_gone_in(&app_dir, p));
    // What UiState keeps between runs, the window's size and maximised state
    // among it (its place is not kept: it opens centred; see
    // `App::place_window`). Read before the window exists, so it is created at
    // that size straight away, maximised while still hidden: opening at
    // 1180x800 and resizing once shown is a visible flash.
    let window_file = app_dir.join("window.ron");
    let saved_window = window_frame::saved_window(&window_file);
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png"))
        .expect("bundled icon is a valid PNG");
    // History, profiles and known words are written in the background.
    hanstat::saver::defer();
    // The Settings window's vsync choice; a change applies after a restart.
    let vsync = Settings::load().vsync;
    let outcome = startup::run_with_fallback(vsync, |attempt, prior_failures, started| {
        let mut paths = paths.clone();
        let fallback_name = attempt.fallback_name.map(str::to_owned);
        let attempt_vsync = attempt.vsync;
        let pace_frames = attempt.paces_frames();
        let prior = prior_failures.to_vec();
        let options = eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default()
                .with_title("夜读")
                .with_inner_size(
                    saved_window
                        .and_then(|saved| saved.size)
                        .unwrap_or([1180.0, 800.0]),
                )
                // egui-winit maximises a hidden window under a DWM cloak, so
                // the first frame is already full size.
                .with_maximized(saved_window.is_some_and(|saved| saved.maximized))
                .with_min_inner_size([760.0, 520.0])
                .with_drag_and_drop(true)
                // On Windows the toolbar is the title bar (`window_frame`).
                .with_decorations(!window_frame::custom())
                // The Wayland app_id (ignored elsewhere), matching the Flatpak's
                // .desktop file so the desktop shows its name and icon.
                .with_app_id("io.github.caocaochan.hanstat")
                // Same image as the exe's icon resource (build.rs, assets/icon.ico).
                .with_icon(icon.clone()),
            // The default attempt waits for vsync unless turned off in Settings
            // (off: smoother window dragging in Windows' modal WM_MOVE loop, but
            // uncapped redraws can make a GPU whine); fallback attempts switch
            // backends, relax device limits, and fall back to software rendering.
            wgpu_options: attempt.to_wgpu_configuration(),
            // Centred on the primary monitor at the saved size, otherwise at
            // 1180x800 and sized on the first frame (`place_window`).
            centered: true,
            persist_window: false,
            persistence_path: Some(window_file.clone()),
            ..Default::default()
        };
        eframe::run_native(
            "hanstat",
            options,
            Box::new(move |cc| {
                startup::mark_app_started(&started);
                install_fonts(&cc.egui_ctx);
                let saved: Option<UiState> = cc.storage.and_then(|s| eframe::get_value(s, UI_KEY));
                let mut app = App {
                    frame_pacer: startup::FramePacer::new(pace_frames),
                    ..Default::default()
                };
                if let Some(rs) = &cc.wgpu_render_state {
                    app.graphics = startup::GraphicsInfo::from_adapter_info(
                        &rs.adapter.get_info(),
                        fallback_name,
                        prior,
                        attempt_vsync,
                    );
                }
                cc.egui_ctx.set_theme(theme_preference(app.settings.theme));
                if app.settings.text_scale() != 1.0 {
                    reader::fonts::set_text_scale(&cc.egui_ctx, app.settings.text_scale());
                }
                let ui = saved.unwrap_or_default();
                app.window_size = ui.window_size.map(egui::Vec2::from);
                app.window_maximized = ui.window_maximized;
                app.tab = tab.unwrap_or(ui.tab);
                app.default_segmenter = SegmenterKind::ALL
                    .into_iter()
                    .find(|s| s.label() == ui.default_segmenter)
                    .unwrap_or_default();
                app.segmenter = app.default_segmenter;
                app.history_tab = ui.history_tab;
                app.history_sort = ui.history_sort;
                if ui.library_hide_read && app.columns.cols.filter(HistCol::Read).is_none() {
                    app.columns.cols.set_filter(
                        HistCol::Read,
                        library_columns::Filter {
                            values: false,
                            ..Default::default()
                        },
                    );
                    app.columns.save();
                }
                app.char_sort = ui.char_sort;
                app.word_sort = ui.word_sort;
                app.section_sort = ui.section_sort;
                app.suggest_sort = ui.suggest_sort;
                app.shortcuts = Shortcuts::from_saved(&app.settings.shortcuts);
                app.reader_shortcuts = ReaderShortcuts::from_saved(&app.settings.reader_shortcuts);
                app.models = fetch_models(&cc.egui_ctx);
                app.updater.start(&cc.egui_ctx);
                app.whats_new_at_start();
                app.anki_init(&cc.egui_ctx);
                (app.history, app.history_error) = History::load();
                app.move_books(&cc.egui_ctx);
                (app.plan.settings, app.plan.error) = plan::Settings::load();
                if let Some(t) = history_tab {
                    app.show_history = true;
                    app.history_tab = t;
                }
                app.home = paths.is_empty();
                match paths.len() {
                    0 => {}
                    // As before: a history view asked for stays up.
                    1 if history_tab.is_some() => {
                        app.start(paths.pop().unwrap(), cc.egui_ctx.clone())
                    }
                    _ => app.open_files(paths, &cc.egui_ctx),
                }
                Ok(Box::new(app))
            }),
        )
    });
    hanstat::saver::flush();
    match &outcome {
        startup::RunOutcome::Ok => std::process::ExitCode::SUCCESS,
        startup::RunOutcome::StartupError { .. } => {
            startup::report_fatal(&outcome);
            std::process::ExitCode::FAILURE
        }
        startup::RunOutcome::Panic { .. } => {
            startup::report_fatal(&outcome);
            std::process::ExitCode::from(101)
        }
    }
}

/// [`settings::Theme`] for egui, which sets the title bar's colours too.
fn theme_preference(theme: settings::Theme) -> egui::ThemePreference {
    match theme {
        settings::Theme::System => egui::ThemePreference::System,
        settings::Theme::Light => egui::ThemePreference::Light,
        settings::Theme::Dark => egui::ThemePreference::Dark,
    }
}

/// Inter 4.1 (SIL OFL 1.1; its licence is beside it): Latin text on macOS
/// and Linux, which have no Segoe UI, in place of egui's Ubuntu Light, with
/// its semibold for headings and figures. TrueType outlines, which egui
/// draws correctly (not Apple's CFF ones; see `system_fonts`).
#[cfg(not(windows))]
static INTER: &[u8] = include_bytes!("../assets/fonts/Inter-Regular.ttf");
#[cfg(not(windows))]
static INTER_SEMIBOLD: &[u8] = include_bytes!("../assets/fonts/Inter-SemiBold.ttf");

/// Memory-mapped read-only font file so startup does not copy ~80 MB of
/// system fonts into heap RAM.
struct MmapFont(memmap2::Mmap);

impl AsRef<[u8]> for MmapFont {
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}

/// True if an SFNT / TTC font blob contains bitmap tables that egui would draw
/// white (`EBDT`, `CBDT`, `bdat`), meaning we need a mutable copy for
/// `hide_bitmap_tables`.
fn has_bitmap_tables(bytes: &[u8]) -> bool {
    let check_face = |off: usize| -> bool {
        if off + 12 > bytes.len() {
            return false;
        }
        let n = u16::from_be_bytes([bytes[off + 4], bytes[off + 5]]) as usize;
        for i in 0..n {
            let t = off + 12 + i * 16;
            if t + 4 > bytes.len() {
                break;
            }
            if matches!(&bytes[t..t + 4], b"EBDT" | b"CBDT" | b"bdat") {
                return true;
            }
        }
        false
    };
    if bytes.starts_with(b"ttcf") && bytes.len() >= 12 {
        let count = u32::from_be_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]) as usize;
        for i in 0..count {
            let p = 12 + i * 4;
            if p + 4 > bytes.len() {
                break;
            }
            let off =
                u32::from_be_bytes([bytes[p], bytes[p + 1], bytes[p + 2], bytes[p + 3]]) as usize;
            if check_face(off) {
                return true;
            }
        }
        false
    } else {
        check_face(0)
    }
}

fn load_system_font(path: &Path) -> Option<egui::epaint::text::Blob> {
    let file = std::fs::File::open(path).ok()?;
    // SAFETY: system font files are immutable OS assets; if a bitmap table
    // needs patching we copy into an owned Vec before mutating.
    let map = unsafe { memmap2::Mmap::map(&file) }.ok()?;
    if has_bitmap_tables(&map) {
        let mut bytes = map.to_vec();
        reader::fonts::hide_bitmap_tables(&mut bytes);
        Some(Arc::new(bytes) as egui::epaint::text::Blob)
    } else {
        Some(Arc::new(MmapFont(map)) as egui::epaint::text::Blob)
    }
}

/// egui ships no CJK glyphs; use the system's fonts as fallbacks, in order.
/// Characters none of them has still go to eframe's system font provider.
fn install_fonts(ctx: &egui::Context) {
    let (dir, candidates) = system_fonts();
    let mut fonts = egui::FontDefinitions::default();
    // Several faces can come from one `.ttc`: map each file once.
    let mut files: HashMap<&str, Option<egui::epaint::text::Blob>> = HashMap::new();
    for &(name, file, index) in candidates {
        let blob = files
            .entry(file)
            .or_insert_with(|| load_system_font(&dir.join(file)));
        if let Some(blob) = blob {
            let data = egui::FontData::from_blob(blob.clone(), index);
            fonts.font_data.insert(name.to_owned(), Arc::new(data));
            for fam in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
                fonts.families.entry(fam).or_default().push(name.to_owned());
            }
        }
    }
    let proportional = fonts
        .families
        .get(&egui::FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    // The semibold family (headings, figures): the faces below, then the
    // regular ones for whatever they lack.
    let mut bold = Vec::new();
    // Windows: Segoe UI for Latin, ahead of egui's Ubuntu, as Windows itself
    // pairs it with YaHei; their semibold and bold faces for the bold family.
    #[cfg(windows)]
    for (name, file, index, regular) in [
        ("segoe-ui", "segoeui.ttf", 0, true),
        ("segoe-ui-semibold", "seguisb.ttf", 0, false),
        ("yahei-bold", "msyhbd.ttc", 0, false),
    ] {
        let Some(blob) = load_system_font(&dir.join(file)) else {
            continue;
        };
        fonts.font_data.insert(
            name.to_owned(),
            Arc::new(egui::FontData::from_blob(blob, index)),
        );
        if regular {
            fonts
                .families
                .entry(egui::FontFamily::Proportional)
                .or_default()
                .insert(0, name.to_owned());
        } else {
            bold.push(name.to_owned());
        }
    }
    // macOS and Linux: the bundled Inter for Latin, likewise.
    #[cfg(not(windows))]
    for (name, bytes, regular) in [
        ("inter", INTER, true),
        ("inter-semibold", INTER_SEMIBOLD, false),
    ] {
        fonts.font_data.insert(
            name.to_owned(),
            Arc::new(egui::FontData::from_static(bytes)),
        );
        if regular {
            fonts
                .families
                .entry(egui::FontFamily::Proportional)
                .or_default()
                .insert(0, name.to_owned());
        } else {
            bold.push(name.to_owned());
        }
    }
    bold.extend(proportional);
    fonts
        .families
        .insert(egui::FontFamily::Name(palette::BOLD.into()), bold);
    icons::install(&mut fonts);
    reader::fonts::set_base(fonts.clone());
    ctx.set_fonts(fonts);
    palette::install(ctx);
}

/// A fallback font: its name for egui, its file in the font folder, and the
/// face to use in a `.ttc` collection.
type SystemFont = (&'static str, &'static str, u32);

/// Windows: the font folder and its CJK fonts.
#[cfg(windows)]
fn system_fonts() -> (PathBuf, &'static [SystemFont]) {
    let dir = std::env::var_os("WINDIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
        .join("Fonts");
    let candidates = &[
        ("yahei", "msyh.ttc", 0),             // Microsoft YaHei: BMP CJK
        ("jhenghei", "msjh.ttc", 0),          // JhengHei: extra Traditional coverage
        ("simsun-extb", "simsunb.ttf", 0),    // SimSun-ExtB: Ext B (SIP)
        ("simsun-extg", "SimsunExtG.ttf", 0), // Ext G
        ("segoe-symbol", "seguisym.ttf", 0),
        ("malgun", "malgun.ttf", 0), // Hangul
    ];
    (dir, candidates)
}

/// macOS: fonts that ship with the system (from linlin56's PR #1). Only
/// TrueType-outline fonts: egui draws the CFF-outline ones (Hiragino,
/// PingFang, Apple SD Gothic Neo) with strokes missing (了 as 亅, 我 as 找),
/// and the newest PingFang's `hvgl` outlines not at all. None covers all of
/// Ext B as SimSun-ExtB does; Heiti has about 6,300 of its characters.
#[cfg(target_os = "macos")]
fn system_fonts() -> (PathBuf, &'static [SystemFont]) {
    let candidates = &[
        ("heiti-sc", "STHeiti Light.ttc", 1), // Heiti SC: BMP CJK, kana, Ext B
        // The collection's other face (Heiti TC): extra Traditional coverage,
        // as JhengHei on Windows. Characters it lacks too go to eframe's
        // system font provider, which may pick a CFF font.
        ("heiti-tc", "STHeiti Light.ttc", 0),
        ("apple-gothic", "Supplemental/AppleGothic.ttf", 0), // Hangul
        ("apple-symbols", "Apple Symbols.ttf", 0),
    ];
    (PathBuf::from("/System/Library/Fonts"), candidates)
}

/// Linux: no CJK font comes with every distribution, so the Flatpak brings
/// its own, in `share/hanstat/fonts` beside the exe's `bin` folder
/// (`HANSTAT_FONT_DIR` overrides it). Noto Sans CJK SC has the BMP's CJK
/// (Traditional too, in the Simplified forms, as YaHei on Windows), kana and
/// Hangul; its CFF outlines draw correctly, unlike Apple's. Plangothic P1 has
/// Ext B–F and P2 Ext G–H, as SimSun-ExtB and -ExtG on Windows. Without them
/// (a build run from Cargo), CJK goes to eframe's system font provider.
#[cfg(not(any(windows, target_os = "macos")))]
fn system_fonts() -> (PathBuf, &'static [SystemFont]) {
    let dir = std::env::var_os("HANSTAT_FONT_DIR")
        .map(PathBuf::from)
        .or_else(|| {
            let exe = std::env::current_exe().ok()?;
            Some(exe.parent()?.parent()?.join("share/hanstat/fonts"))
        })
        .unwrap_or_default();
    let candidates = &[
        ("noto-sans-cjk-sc", "NotoSansCJKsc-Regular.otf", 0),
        ("plangothic-p1", "PlangothicP1-Regular.ttf", 0), // Ext B–F
        ("plangothic-p2", "PlangothicP2-Regular.ttf", 0), // Ext G–H
    ];
    (dir, candidates)
}

/// Whether files dropped on the window reach hanstat: not under Wayland on
/// Linux, where winit 0.30 has no file drag-and-drop (X11 has). winit picks
/// Wayland whenever one of these variables is set.
fn drop_works() -> bool {
    cfg!(any(windows, target_os = "macos"))
        || (std::env::var_os("WAYLAND_DISPLAY").is_none()
            && std::env::var_os("WAYLAND_SOCKET").is_none())
}

#[derive(PartialEq, Eq, Clone, Copy, Default, serde::Serialize, serde::Deserialize)]
enum Tab {
    #[default]
    Overview,
    Characters,
    Words,
    Sections,
    Suggestions,
    Notes,
    ReadWords,
}

impl Tab {
    /// The `--tab` value that reopens this tab.
    fn arg(self) -> &'static str {
        match self {
            Tab::Overview => "overview",
            Tab::Characters => "characters",
            Tab::Words => "words",
            Tab::Sections => "sections",
            Tab::Suggestions => "suggestions",
            Tab::Notes => "notes",
            Tab::ReadWords => "reading",
        }
    }
}

struct Loaded {
    book: Arc<Book>,
    input: InputOptions,
    prep: Arc<Prepared>,
    included: Vec<bool>,
    built: BuiltReport,
    /// SHA-256 of the file, which identifies the book in the history.
    file_id: Option<String>,
    /// The book's copy in the Library's folder, used from now on; the file
    /// opened if it could not be copied.
    path: PathBuf,
    /// Why it could not be copied.
    copy_error: Option<String>,
    /// Existing Library book ids to replace once this book is recorded.
    replace: Vec<String>,
}

struct BuiltReport {
    report: Report,
    char_cum: Vec<f64>,
    word_cum: Vec<f64>,
}

impl BuiltReport {
    fn new(book: &Book, prep: &Prepared, included: &[bool], fold: bool) -> Self {
        let report = analyze::build_report(book, prep, included, fold);
        let char_cum = cumulative(report.char_freq.iter().map(|x| x.1), report.han_total);
        let word_cum = cumulative(report.word_freq.iter().map(|x| x.1), report.words_total);
        Self {
            report,
            char_cum,
            word_cum,
        }
    }
}

struct ProfileJob {
    cancel: Arc<AtomicBool>,
    changed: Arc<AtomicBool>,
    rx: Receiver<Result<(), String>>,
}

/// Library books added before it kept copies of its books, being copied
/// into its folder ([`App::move_books`]): each id with its copy.
struct BookMoves {
    rx: Receiver<Result<(String, PathBuf), String>>,
    done: Arc<AtomicUsize>,
    total: usize,
    failed: Vec<String>,
}

enum JobMsg {
    Done(Result<Loaded, String>),
}

/// Background download of every model missing from the cache folder, started
/// at launch so a segmenter is ready the moment it's needed.
#[derive(Default)]
struct ModelFetch {
    done: AtomicUsize,
    total: AtomicUsize,
    current: Mutex<&'static str>,
    errors: Mutex<Vec<String>>,
    finished: std::sync::atomic::AtomicBool,
}

/// Download missing models (LTP first: it is the default and the smallest),
/// then load every model into memory. `None` if nothing needs downloading.
fn fetch_models(ctx: &egui::Context) -> Option<Arc<ModelFetch>> {
    use hanstat::models::{CKIP, LTP};
    let missing: Vec<&'static hanstat::models::Model> = [&LTP, &CKIP]
        .into_iter()
        .filter(|m| !m.is_cached())
        .collect();
    let state = Arc::new(ModelFetch::default());
    state.total.store(
        missing.iter().map(|m| m.total_size() as usize).sum(),
        Ordering::Relaxed,
    );
    let (s, ctx) = (state.clone(), ctx.clone());
    std::thread::spawn(move || {
        let mut base = 0usize;
        for m in &missing {
            *s.current.lock().unwrap() = m.title;
            let c = ctx.clone();
            let res = m.ensure(&|d, _| {
                s.done.store(base + d as usize, Ordering::Relaxed);
                c.request_repaint_after(std::time::Duration::from_millis(100));
            });
            if let Err(e) = res {
                s.errors.lock().unwrap().push(e);
            }
            base += m.total_size() as usize;
        }
        s.finished.store(true, Ordering::Relaxed);
        ctx.request_repaint();
        // Load into memory so the first analysis doesn't wait for it.
        if LTP.is_cached() {
            let _ = hanstat::segment::ltp_model();
        }
        if CKIP.is_cached() {
            let _ = hanstat::segment::ckip_model();
        }
    });
    (state.total.load(Ordering::Relaxed) != 0).then_some(state)
}

#[derive(Clone, Default)]
enum UpdatePhase {
    #[default]
    Idle,
    Checking,
    UpToDate,
    /// Found by a manual check with automatic updates off.
    Available(Release),
    Downloading {
        tag: String,
        done: u64,
        total: u64,
    },
    /// On disk; the running copy is still the old version until a restart.
    Installed(Release),
    Failed(String),
}

/// Self-update from GitHub releases: checked at startup and, unless turned
/// off, installed in the background; the new version runs after a restart.
struct Updater {
    settings: update::Settings,
    /// Set for dev builds, `HANSTAT_NO_UPDATE`, or an unlocatable exe.
    disabled: Option<String>,
    phase: Arc<Mutex<UpdatePhase>>,
}

impl Default for Updater {
    fn default() -> Self {
        Self {
            settings: update::Settings::load(),
            disabled: update::disabled_reason(),
            phase: Arc::default(),
        }
    }
}

impl Updater {
    fn phase(&self) -> UpdatePhase {
        self.phase.lock().unwrap().clone()
    }

    fn busy(&self) -> bool {
        matches!(
            self.phase(),
            UpdatePhase::Checking | UpdatePhase::Downloading { .. }
        )
    }

    /// At launch: delete what the previous update left, then check.
    fn start(&self, ctx: &egui::Context) {
        if self.disabled.is_some() {
            return;
        }
        std::thread::spawn(update::clean_up_here);
        if self.settings.auto_update {
            self.check(ctx, true);
        }
    }

    /// Look for a newer release; with `install`, download and install it too.
    fn check(&self, ctx: &egui::Context, install: bool) {
        if self.disabled.is_some() || self.busy() {
            return;
        }
        *self.phase.lock().unwrap() = UpdatePhase::Checking;
        let (phase, ctx) = (self.phase.clone(), ctx.clone());
        std::thread::spawn(move || {
            let next = match update::check() {
                Ok(None) => UpdatePhase::UpToDate,
                Ok(Some(rel)) if install => return Self::install_now(&phase, &ctx, rel),
                Ok(Some(rel)) => UpdatePhase::Available(rel),
                Err(e) => UpdatePhase::Failed(format!("Checking for updates failed: {e}")),
            };
            *phase.lock().unwrap() = next;
            ctx.request_repaint();
        });
    }

    fn install(&self, ctx: &egui::Context, rel: Release) {
        if self.disabled.is_some() || self.busy() {
            return;
        }
        let (phase, ctx) = (self.phase.clone(), ctx.clone());
        std::thread::spawn(move || Self::install_now(&phase, &ctx, rel));
    }

    fn install_now(phase: &Mutex<UpdatePhase>, ctx: &egui::Context, rel: Release) {
        let set = |p: UpdatePhase| {
            *phase.lock().unwrap() = p;
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        };
        set(UpdatePhase::Downloading {
            tag: rel.tag.clone(),
            done: 0,
            total: rel.size,
        });
        let result = update::download(&rel, &|done, total| {
            set(UpdatePhase::Downloading {
                tag: rel.tag.clone(),
                done,
                total,
            })
        })
        .and_then(|zip| update::install_here(&zip));
        set(match result {
            Ok(()) => UpdatePhase::Installed(rel),
            Err(e) => UpdatePhase::Failed(format!("Updating to {} failed: {e}", rel.tag)),
        });
        ctx.request_repaint();
    }
}

/// Release notes for a tooltip, cut short if long.
fn notes_preview(rel: &Release) -> String {
    let mut s: String = rel.notes.chars().take(1500).collect();
    if s.len() < rel.notes.len() {
        s.push_str("\n…");
    }
    s
}

struct Job {
    rx: Receiver<JobMsg>,
    done: Arc<AtomicUsize>,
    total: Arc<AtomicUsize>,
    stage: Arc<Mutex<String>>,
    /// Set when another analysis replaces this one: it stops soon after.
    cancel: Arc<AtomicBool>,
}

/// Async, LRU-bounded book cover thumbnail cache so scrolling never decodes
/// images synchronously on the UI thread and VRAM stays bounded.
pub(crate) struct CoverStore {
    map: HashMap<String, (u64, Option<egui::TextureHandle>)>,
    pending: HashSet<String>,
    tx: std::sync::mpsc::Sender<(String, Option<egui::ColorImage>)>,
    rx: std::sync::mpsc::Receiver<(String, Option<egui::ColorImage>)>,
    tick: u64,
}

impl Default for CoverStore {
    fn default() -> Self {
        let (tx, rx) = channel();
        Self {
            map: HashMap::new(),
            pending: HashSet::new(),
            tx,
            rx,
            tick: 0,
        }
    }
}

impl CoverStore {
    const MAX: usize = 400;

    pub(crate) fn poll(&mut self, ctx: &egui::Context) {
        while let Ok((id, img)) = self.rx.try_recv() {
            self.pending.remove(&id);
            self.tick += 1;
            let tex = img.map(|pixels| {
                ctx.load_texture(format!("cover {id}"), pixels, egui::TextureOptions::LINEAR)
            });
            self.map.insert(id, (self.tick, tex));
        }
        if self.map.len() > Self::MAX {
            let mut order: Vec<(u64, String)> =
                self.map.iter().map(|(k, (t, _))| (*t, k.clone())).collect();
            order.sort_unstable();
            let drop_n = self.map.len().saturating_sub(Self::MAX - 40);
            for (_, k) in order.into_iter().take(drop_n) {
                self.map.remove(&k);
            }
        }
    }

    pub(crate) fn get_or_request(
        &mut self,
        ctx: &egui::Context,
        id: &str,
        path: PathBuf,
    ) -> Option<&egui::TextureHandle> {
        if self.map.contains_key(id) {
            self.tick += 1;
            let entry = self.map.get_mut(id).unwrap();
            entry.0 = self.tick;
            return entry.1.as_ref();
        }
        if self.pending.insert(id.to_owned()) {
            let id_owned = id.to_owned();
            let tx = self.tx.clone();
            let ctx = ctx.clone();
            rayon::spawn(move || {
                let img = image::open(&path).ok().map(|i| {
                    let img = i.into_rgba8();
                    let size = [img.width() as usize, img.height() as usize];
                    egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw())
                });
                let _ = tx.send((id_owned, img));
                ctx.request_repaint();
            });
        }
        None
    }

    pub(crate) fn get(&self, id: &str) -> Option<&egui::TextureHandle> {
        self.map.get(id).and_then(|(_, t)| t.as_ref())
    }

    pub(crate) fn remove(&mut self, id: &str) {
        self.map.remove(id);
        self.pending.remove(id);
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ShortcutTarget {
    App(Action),
    /// `(action, Some(idx))` replaces binding `idx`; `(action, None)` adds a new binding.
    Reader(ReaderAction, Option<usize>),
}

use navigation::{Preferences, Statistics, Vocabulary};

struct App {
    path: Option<PathBuf>,
    /// The segmenter choice.
    segmenter: SegmenterKind,
    book_input: InputOptions,
    /// Forced words, saved in `dictionary.txt`
    /// (see [`hanstat::user_dict_path`]).
    user_words: Vec<String>,
    /// The same, for the popup's name buttons (made again when they change).
    forced_set: Arc<HashSet<String>>,
    /// The "Force a word" text box, the Forced words window, and a load/save error.
    force_input: String,
    vocabulary: Vocabulary,
    preferences: Preferences,
    statistics: Statistics,
    default_segmenter: SegmenterKind,
    reader_preferences: Option<reader::Preferences>,
    package_dialog: bool,
    dict_error: Option<String>,

    book: Option<Arc<Book>>,
    prep: Option<Arc<Prepared>>,
    included: Vec<bool>,
    report: Option<Report>,
    char_cum: Vec<f64>,
    word_cum: Vec<f64>,

    job: Option<Job>,
    report_job: Option<(Receiver<BuiltReport>, egui::Context)>,
    report_revision: u64,
    /// Errors shown above the content until dismissed, each under a key
    /// saying where it came from, so a new error replaces only its own kind.
    errors: Vec<(&'static str, String)>,
    tab: Tab,
    char_filter: String,
    word_filter: String,
    suggest_filter: String,
    /// The Names table shows its statistics columns (Dependency, Boundary freedom).
    suggest_details: bool,
    /// The word selected in the Words tab (its key), moved with the arrow keys.
    word_sel: Option<String>,
    /// Its row in the filtered list, to select the row now there if it drops
    /// out of the list after A (the "Unknown" filter).
    word_sel_pos: usize,
    word_sel_refill: bool,
    /// The open book's reading speed, where it was changed from the default
    /// in the Settings window (`Settings::cpm` and so on) to try another; reset when
    /// another book is opened. Characters per minute.
    cpm: Option<f32>,
    /// `settings` changed by a drag still in progress: saved when it ends.
    settings_unsaved: bool,
    style_weight_draft: Option<f32>,
    /// The UI font size being set in Settings, applied once the slider is released.
    ui_text_draft: Option<f32>,
    toast: Option<(String, f64)>,
    mascot: mascot::Mascot,
    /// The mascot's custom lines and their window.
    mascot_lines: reader::MascotLines,
    /// An image export being drawn: its message when done.
    image_job: Option<Receiver<String>>,

    suggestions: Option<Vec<Candidate>>,
    suggest_rx: Option<Receiver<Vec<Candidate>>>,
    /// Word discovery waits for this time (egui seconds), so that ticking
    /// section after section starts it once; and the running one's stop flag.
    discover_due: Option<std::time::Instant>,
    discover_cancel: Option<Arc<AtomicBool>>,
    selected: HashSet<String>,

    anki: AnkiState,
    anki_filter: AnkiFilter,
    known: KnownState,
    /// Startup download of missing models.
    models: Option<Arc<ModelFetch>>,
    updater: Updater,
    /// Saved analysis results; `None` when turned off (`HANSTAT_NO_CACHE`).
    cache: Option<Cache>,

    /// Books analysed before (history.json).
    history: History,
    history_error: Option<String>,
    /// Books being copied into the Library's folder.
    moves: Option<BookMoves>,
    /// The History view replaces the book's tabs.
    show_history: bool,
    /// Home ([`home`]) is shown in place of the open book's tabs (the
    /// Library still goes over it). Home is also shown with no book open.
    home: bool,
    home_view: home::HomeView,
    history_sort: (HistCol, bool),
    /// The Library's search box (Books and Reading path; [`search`]).
    library_filter: String,
    /// SHA-256 of the open book's file, and of the book `report` was built
    /// from (they differ between a new book arriving and its report).
    book_id: Option<String>,
    report_id: Option<String>,
    /// Cover thumbnails by book id, loaded asynchronously when first shown.
    covers: CoverStore,
    /// The next recording is a fresh analysis: save it even if nothing changed.
    history_touch: bool,
    /// The History view shows the books, the reading path or the library's statistics.
    history_tab: HistTab,
    plan: PlanState,
    stats: StatsState,
    /// The report revision and names last submitted for its word data.
    profile_requested: Option<(u64, HashSet<String>)>,
    /// A replacement inherits any writes already made by a job for its book.
    profile_jobs: HashMap<String, ProfileJob>,
    profile_writes: Arc<Mutex<()>>,
    /// Bumped whenever a profile is written or removed: the reading path reloads.
    profiles_version: u64,
    /// The popup header's word counts, and the Looked up page.
    popup_info: popup_info::PopupInfo,
    batch: Option<Batch>,
    /// The Settings window's settings.
    settings: Settings,
    /// Writing-style ratings ([`style`]).
    style: StyleState,
    /// Keeping the Library's rows up to date in the background.
    auto: AutoRefresh,
    /// The Mark read window, while open.
    read_dialog: Option<read_books::ReadDialog>,
    /// Search and exclusions in Vocabulary → Words learned from reading.
    read_words: read_words::State,
    /// The words the books read teach together.
    across: read_books::Across,
    /// Library Stats › Reading.
    reading_view: library_reading::ReadingView,
    /// The Library's Books columns, filters and the user's own columns.
    columns: library_books::ColumnsState,
    /// Which Library files and word data exist, checked in the background.
    exists: Exists,
    /// Books just removed from the Library, while they can be put back.
    removed: Option<Removed>,
    /// The Settings window (⚙ in the status bar).
    settings_window: bool,
    /// Graphics backend, adapter and driver chosen at startup (shown in Settings).
    graphics: startup::GraphicsInfo,
    /// Software refresh-rate pacer when using non-blocking `Mailbox` vsync on Windows.
    frame_pacer: startup::FramePacer,
    /// The "Reset all reading stats" confirmation is open.
    reset_stats: bool,
    /// Files being checked for Library title matches, or waiting for the user
    /// to decide whether to replace matching books.
    pending_open: Option<PendingOpen>,
    /// Files being opened, sorted on a thread into Korean books (added to
    /// the Library at once, not analysed) and the rest.
    /// Sort column and direction (descending) of the Characters, Words,
    /// Sections and Suggested words tables.
    char_sort: (CharCol, bool),
    word_sort: (WordCol, bool),
    section_sort: (SectionCol, bool),
    suggest_sort: (SuggestCol, bool),
    /// The rows of the Characters and Words tables (filtered and sorted) and what they were made from.
    char_rows: Option<(RowsKey<CharCol>, Arc<Vec<usize>>)>,
    word_rows: Option<(RowsKey<WordCol>, bool, Arc<Vec<usize>>)>,
    /// Bumped whenever the report or its known-word statuses change.
    report_gen: u64,
    /// The window's inner size once resized by hand, kept between runs;
    /// `None`: three quarters of the screen.
    window_size: Option<egui::Vec2>,
    /// Maximised when last closed (kept between runs).
    window_maximized: bool,
    /// Sized and centred at startup.
    window_placed: bool,
    /// Until then, size changes are the startup sizing landing, not the user.
    window_settle_until: f64,
    /// The window's inner size last frame, to notice a resize by hand.
    last_inner: Option<egui::Vec2>,
    /// [`App::lang_inputs`], with a quick hash of what they were made from
    /// and the known words they were made with.
    inputs_memo: [Option<InputsMemo>; 2],
    /// Keyboard shortcuts ([`shortcuts`]), from `settings.shortcuts`.
    shortcuts: Shortcuts,
    /// Reader keyboard shortcuts, from `settings.reader_shortcuts`.
    reader_shortcuts: ReaderShortcuts,
    /// The action whose new keys are being chosen in the Settings window,
    /// and what came of the last choice (keys refused, or taken from another action).
    shortcut_capture: Option<ShortcutTarget>,
    shortcut_note: Option<String>,
    /// Focus the filter (or the Library's search) when it is next drawn.
    focus_filter: bool,
    /// A text box had the keyboard last frame: Esc, which egui has already
    /// taken it from by now, left the box and closes nothing.
    typing_before: bool,
    /// The floating windows open, in the order they were opened.
    window_stack: Vec<Win>,
    /// The release notes since the version used last, on the first start
    /// of a newer one ([`whats_new`]).
    whats_new: Option<whats_new::WhatsNew>,
    /// The book open in the reader, which then fills the window.
    reader: Option<reader::Reader>,
    app_dict: reader::AppDict,
    audiobook: Option<reader::Audiobook>,
    transfer: book_transfer::Transfer,
    /// DuChinese stories: the window, imports and their updates.
    du: duchinese::DuState,
    duru: duru::State,
    slow_chinese: slow_chinese::State,
}

/// The floating windows, which the Close-window shortcut closes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Win {
    Known,
    Package,
    Settings,
    Read,
    WhatsNew,
    DuChinese,
    DuSignIn,
    Replace,
    ResetStats,
    Columns,
    RemoveReadingStats,
}

impl Win {
    const ALL: [Win; 11] = [
        Win::Package,
        Win::Known,
        Win::Settings,
        Win::Read,
        Win::WhatsNew,
        Win::DuChinese,
        Win::DuSignIn,
        Win::Replace,
        Win::ResetStats,
        Win::Columns,
        Win::RemoveReadingStats,
    ];

    /// Its layer: the id given to its `egui::Window`.
    fn layer(self) -> egui::LayerId {
        let id = egui::Id::unique(match self {
            Win::Package => "package-dialog",
            Win::Known => "known-window",
            Win::Settings => "settings-window",
            Win::Read => "read_dialog",
            Win::WhatsNew => whats_new::WINDOW_ID,
            Win::DuChinese => "duchinese-window",
            Win::DuSignIn => "duchinese-sign-in",
            Win::Replace => "replace-book-dialog",
            Win::ResetStats => "reset-reading-stats",
            Win::Columns => "library-columns",
            Win::RemoveReadingStats => "remove-reading-stats",
        });
        egui::LayerId::new(egui::Order::Middle, id)
    }
}
/// The book's tabs, in order.
const TABS: [(Tab, &str); 5] = [
    (Tab::Overview, "Overview"),
    (Tab::Words, "Words"),
    (Tab::Characters, "Characters"),
    (Tab::Sections, "Sections"),
    (Tab::Suggestions, "Name suggestions"),
];

impl Tab {
    fn parent(self) -> Self {
        match self {
            Self::ReadWords => Self::Words,
            Self::Notes => Self::Overview,
            tab => tab,
        }
    }

    /// The shortcut that shows it.
    fn action(self) -> Action {
        match self {
            Tab::Overview => Action::Overview,
            Tab::Characters => Action::Characters,
            Tab::Words => Action::Words,
            Tab::Sections => Action::Sections,
            Tab::Suggestions => Action::Suggestions,
            Tab::Notes => Action::Notes,
            Tab::ReadWords => Action::ReadWords,
        }
    }
}

/// What a Library row in a language is computed from besides its book, its
/// sections and its segmenter ([`App::lang_inputs`]), as two digests:
/// `analysis` changes the counts (the build, the user dictionary, the word
/// lists given to a Chinese segmenter, character folding); `coverage` changes
/// only what is known of them (the build's coverage code, the known words,
/// the hapax setting). A row whose analysis digest is current is updated
/// from its saved word data alone.
#[derive(Clone, PartialEq, Debug)]
struct Inputs {
    analysis: String,
    coverage: String,
}

struct InputsMemo {
    quick: u64,
    knowledge: Option<Arc<anki::Knowledge>>,
    inputs: Inputs,
}

impl Inputs {
    /// As kept in a Library entry.
    fn joined(&self) -> String {
        format!("{}/{}", self.analysis, self.coverage)
    }

    /// The analysis part of an entry's inputs (`None` for one kept before
    /// they were split).
    fn analysis_of(entry: &str) -> Option<&str> {
        entry.split_once('/').map(|(a, _)| a)
    }
}

/// A row of Settings' reading speeds: `language`'s speed, measured in
/// the reader unless set by hand (the value set by hand also stands in
/// until one is measured), and a note on where it comes from. `unit`:
/// "chars"; `letters`: what is counted. True when changed.
fn speed_row(
    ui: &mut egui::Ui,
    language: &str,
    unit: &str,
    letters: &str,
    cpm: &mut f32,
    cpm_by_hand: &mut bool,
    measured: Option<f64>,
) -> bool {
    let mut changed = false;
    let suffix = format!(" {unit}/min");
    ui.label(language);
    ui.horizontal(|ui| {
        if *cpm_by_hand || measured.is_none() {
            changed |= ui
                .add(
                    egui::DragValue::new(cpm)
                        .range(1.0..=2000.0)
                        .speed(5.0)
                        .suffix(&suffix),
                )
                .on_hover_text(format!("{letters} per minute"))
                .changed();
        } else {
            let mut v = measured.unwrap_or_default().round() as f32;
            ui.add_enabled(false, egui::DragValue::new(&mut v).suffix(&suffix))
                .on_disabled_hover_text(format!(
                    "Measured in the reader: {} read ÷ minutes read over the last 30 days",
                    letters.to_lowercase()
                ));
        }
        changed |= ui
            .checkbox(cpm_by_hand, "Use manual reading speed")
            .on_hover_text(match measured {
                Some(v) => format!(
                    "Use a speed set here instead of the {v:.0} {unit}/min measured in the reader"
                ),
                None => "Use the speed set here even once your speed is measured in the reader"
                    .to_owned(),
            })
            .changed();
    });
    ui.end_row();
    ui.label("");
    let note = match (*cpm_by_hand, measured) {
        (false, Some(_)) => "Measured in the reader over the last 30 days".to_owned(),
        (false, None) => format!(
            "Until you've read {language} for 10 minutes in the reader; then measured there"
        ),
        (true, Some(v)) => format!("Set by hand (measured: {v:.0} {unit}/min)"),
        (true, None) => "Set by hand".to_owned(),
    };
    ui.label(RichText::new(note).weak().small());
    ui.end_row();
    changed
}

/// The book the toolbar's 📕 Reader opens ([`App::last_read`]).
#[derive(Clone)]
struct LastRead {
    id: String,
    path: PathBuf,
    title: String,
    traditional: bool,
}

/// One undo for a Library removal, keeping each book and its original place.
struct Removed {
    entries: Vec<(usize, history::Entry)>,
    until: f64,
}

/// How long a removed book can be put back (seconds).
const UNDO_SECS: f64 = 10.0;

/// Columns of the Characters table that sort.
#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
enum CharCol {
    Rank,
    Char,
    Count,
    Percent,
    Cumulative,
    Status,
    CodePoint,
}

/// Columns of the Words table that sort.
#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
enum WordCol {
    Rank,
    Word,
    Count,
    Percent,
    Cumulative,
    Status,
    Length,
}

/// Columns of the Sections table that sort.
#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
enum SectionCol {
    Included,
    Index,
    Label,
    Kind,
    Chars,
    UniqueChars,
    NewChars,
    Words,
    UniqueWords,
    NewWords,
}

/// Columns of the Suggested words table that sort.
#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
enum SuggestCol {
    Selected,
    Word,
    Status,
    Occurrences,
    Wrong,
    Dependency,
    BoundaryFreedom,
    Note,
}

/// A table header: its title, the column it sorts by with whether that
/// starts largest first (`None`: it doesn't sort), and its hover text.
type SortHead<'a, C> = (&'a str, Option<(C, bool)>, &'a str);

/// What the rows of the Characters or Words table were made from.
#[derive(Clone, PartialEq)]
struct RowsKey<C> {
    generation: u64,
    filter: String,
    known: AnkiFilter,
    sort: (C, bool),
}

/// What is kept between runs (besides the window, which eframe keeps).
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct UiState {
    tab: Tab,
    default_segmenter: String,
    history_tab: HistTab,
    history_sort: (HistCol, bool),
    /// Read only, from builds before the Library's filters: becomes the
    /// ✔ Read column's "not read" filter.
    #[serde(skip_serializing)]
    library_hide_read: bool,
    char_sort: (CharCol, bool),
    word_sort: (WordCol, bool),
    section_sort: (SectionCol, bool),
    suggest_sort: (SuggestCol, bool),
    /// See [`App::window_size`].
    window_size: Option<[f32; 2]>,
    window_maximized: bool,
}

impl Default for UiState {
    fn default() -> Self {
        UiState {
            tab: Tab::Overview,
            default_segmenter: String::new(),
            history_tab: HistTab::Books,
            history_sort: (HistCol::Analysed, true),
            library_hide_read: false,
            char_sort: (CharCol::Rank, false),
            word_sort: (WordCol::Rank, false),
            section_sort: (SectionCol::Index, false),
            suggest_sort: (SuggestCol::Note, false),
            window_size: None,
            window_maximized: false,
        }
    }
}

/// eframe's key for [`UiState`].
const UI_KEY: &str = "hanstat-ui";

/// Whether the Library's book files and word data exist, as last checked.
/// Checking takes a moment per file, longer on a sleeping drive or a network
/// share, so it is done in the background every few seconds instead of
/// while drawing.
#[derive(Default)]
struct Exists {
    known: Arc<Mutex<HashMap<PathBuf, bool>>>,
    busy: Arc<AtomicBool>,
    next: f64,
}

/// Seconds between checks of [`Exists`].
const EXISTS_EVERY: f64 = 15.0;

impl Exists {
    /// As last checked; a file not checked yet counts as there.
    fn get(&self, p: &Path) -> bool {
        self.known.lock().unwrap().get(p).copied().unwrap_or(true)
    }

    /// What was just written or deleted.
    fn set(&self, p: PathBuf, there: bool) {
        self.known.lock().unwrap().insert(p, there);
    }

    /// Check `paths` again in the background, at most every few seconds while focused.
    fn refresh(&mut self, paths: impl FnOnce() -> Vec<PathBuf>, now: f64, ctx: &egui::Context) {
        if !ctx.input(|i| i.focused) && self.next > 0.0 {
            return;
        }
        if now < self.next || self.busy.swap(true, Ordering::Relaxed) {
            return;
        }
        self.next = now + EXISTS_EVERY;
        let paths = paths();
        let (known, busy, c) = (self.known.clone(), self.busy.clone(), ctx.clone());
        std::thread::spawn(move || {
            let found: Vec<(PathBuf, bool)> = paths
                .into_iter()
                .map(|p| {
                    let there = p.is_file();
                    (p, there)
                })
                .collect();
            let changed = {
                let mut k = known.lock().unwrap();
                let mut changed = false;
                for (p, t) in found {
                    changed |= k.insert(p, t) != Some(t);
                }
                changed
            };
            busy.store(false, Ordering::Relaxed);
            if changed {
                c.request_repaint();
            }
        });
        if ctx.input(|i| i.focused) {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(EXISTS_EVERY));
        }
    }
}

/// Library rows are analysed again in the background when what they were
/// computed from changes ([`App::auto_refresh`]).
#[derive(Default)]
struct AutoRefresh {
    /// Next time to look (seconds of `egui` time).
    next_scan: f64,
    /// The inputs ([`App::lang_inputs`]) as last seen, and when they last changed.
    seen: Option<[Inputs; 2]>,
    changed_at: f64,
    /// Stopped by the user with these inputs: not started again until they change.
    paused: Option<[Inputs; 2]>,
    /// Books that could not be analysed (or are missing), by path, with the
    /// inputs tried: not tried again until those change.
    failed: HashMap<PathBuf, Inputs>,
    /// Digests of the known words, by the `Arc` they were computed for.
    knowledge: Vec<(Arc<anki::Knowledge>, String)>,
}

/// Quiet time after the last change before the background update starts,
/// so a burst of changes (marking word after word known) costs one run.
const AUTO_REFRESH_DELAY: f64 = 5.0;

#[derive(Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
enum HistTab {
    #[default]
    Books,
    Path,
    Stats,
}

/// The reading path ([`plan`]) of the History's books.
#[derive(Default)]
struct PlanState {
    settings: plan::Settings,
    settings_dragged: bool,
    error: Option<String>,
    /// History ids of the books with a profile, and what they were listed for.
    have: Option<((bool, u64, usize), Vec<String>)>,
    /// History ids of the books with a profile but no word positions beside
    /// it, and what they were listed for.
    no_positions: Option<((bool, u64, usize), HashSet<String>)>,
    /// History ids of the DuChinese imports kept off the path, and what they
    /// were listed for (records, profiles, History length, the setting).
    du_out: Option<(DuOutKey, HashSet<String>)>,
    /// The library last built, what from, and the files read for it.
    lib: Option<PlanLib>,
    /// What `result`, or the running job, was computed from.
    inputs: Option<PlanInputs>,
    result: Option<PlanDone>,
    job: Option<PlanJob>,
    /// When the last plan was started (`egui` time).
    started: f64,
}

/// What [`PlanState::du_out`] was listed for: the DuChinese records'
/// generation, `profiles_version`, the History's length and the setting.
type DuOutKey = (u64, u64, usize, plan::DuChineseOut);

/// A plan being made in the background.
struct PlanJob {
    rx: Receiver<PlanDone>,
    cancel: Arc<AtomicBool>,
    /// Its thread: the next plan waits for it, so only one runs at a time.
    thread: std::thread::JoinHandle<()>,
}

/// While books are being analysed, each one finished changes the word data:
/// the reading path is planned again at most this often (seconds), and not
/// while a plan is still running, instead of after every book.
const REPLAN_SECS: f64 = 10.0;

/// A file as read: when it was last changed and its length (`None`: missing).
type Stamp = Option<(std::time::SystemTime, u64)>;

fn stamp(path: &Path) -> Stamp {
    let m = std::fs::metadata(path).ok()?;
    Some((m.modified().ok()?, m.len()))
}

/// The library of `books` (History id, title) for `key`, with where their
/// words occur when that was saved with them. A book whose files are as
/// `old` read them is taken from it; the others are read. `None` if
/// cancelled.
fn plan_library(
    key: &LibKey,
    books: Vec<(String, String)>,
    history_path: &Path,
    old: Option<PlanLib>,
    cancel: &AtomicBool,
) -> Option<PlanLib> {
    let old = old.filter(|o| {
        o.key.korean == key.korean && o.key.fold == key.fold && o.key.skip_hapax == key.skip_hapax
    });
    let index: HashMap<&str, usize> = old.as_ref().map_or_else(HashMap::new, |o| {
        o.lib
            .books
            .iter()
            .enumerate()
            .map(|(i, b)| (b.id.as_str(), i))
            .collect()
    });
    let mut files: HashMap<String, (Stamp, Stamp)> = HashMap::new();
    let mut src: Vec<(String, plan::Source)> = Vec::new();
    for (id, title) in books {
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        let p_path = profile::path_in(history_path, &id);
        let pos_path = profile::positions_path_in(history_path, &id);
        // Before reading: a file changed meanwhile is read again next time.
        let seen = (stamp(&p_path), stamp(&pos_path));
        let pending = hanstat::saver::is_pending(&p_path) || hanstat::saver::is_pending(&pos_path);
        let kept = old.as_ref().filter(|_| !pending).and_then(|o| {
            let &i = index.get(id.as_str())?;
            (o.files.get(&id) == Some(&seen)).then_some(i)
        });
        let s = match kept {
            Some(i) => plan::Source::Kept(i),
            None => {
                let Some(p) = Profile::load(&p_path) else {
                    continue;
                };
                let pos = profile::Positions::load(&pos_path, p.digest(), p.words.len());
                plan::Source::Read(p, pos)
            }
        };
        files.insert(id, seen);
        src.push((title, s));
    }
    if cancel.load(Ordering::Relaxed) {
        return None;
    }
    // Every book kept, in the same order: the same library.
    if let Some(o) = &old
        && src.len() == o.lib.books.len()
        && src.iter().enumerate().all(|(i, (t, s))| {
            matches!(s, plan::Source::Kept(k) if *k == i) && *t == o.lib.books[i].title
        })
    {
        return Some(PlanLib {
            key: key.clone(),
            lib: o.lib.clone(),
            files: Arc::new(files),
        });
    }
    let lib = plan::Library::rebuild(key.fold, key.skip_hapax, src, old.as_ref().map(|o| &*o.lib));
    Some(PlanLib {
        key: key.clone(),
        lib: Arc::new(lib),
        files: Arc::new(files),
    })
}

/// The reading path's library, with the profile and word-positions files
/// each book was read from (by History id): a book whose files are as they
/// were is taken from it when the library is built again.
#[derive(Clone)]
struct PlanLib {
    key: LibKey,
    lib: Arc<plan::Library>,
    files: Arc<HashMap<String, (Stamp, Stamp)>>,
}

/// Writing-style ratings: those made, and the rater while the setting is on.
#[derive(Default)]
struct StyleState {
    store: style::Store,
    rater: Option<style::Rater>,
    /// Books queued this session (rated, skipped or waiting): each is asked once.
    asked: HashSet<(String, bool)>,
    /// Why a book was not rated, by History id.
    skipped: HashMap<String, String>,
    /// Bumped when a rating arrives.
    version: u64,
    error: Option<String>,
    /// Cached `StyleScale` for `(version, history_len)` so Overview, Library,
    /// and Reading Path don't rebuild & sort scores every frame.
    scale_cache: std::cell::RefCell<Option<(u64, usize, StyleScale)>>,
}

impl StyleState {
    fn load() -> Self {
        let (store, error) = style::Store::load();
        StyleState {
            store,
            error,
            ..Default::default()
        }
    }

    /// Stop rating (the server too) and forget what was asked this session.
    fn stop(&mut self) {
        self.rater = None;
        self.asked.clear();
        self.skipped.clear();
    }
}

#[derive(Clone, PartialEq)]
struct LibKey {
    korean: bool,
    fold: bool,
    /// [`Settings::skip_hapax`].
    skip_hapax: bool,
    ids: Vec<String>,
    version: u64,
}

#[derive(Clone, PartialEq)]
struct PlanInputs {
    lib: LibKey,
    /// The known words (`Arc` address; 0: none).
    knowledge: usize,
    params: plan::Params,
    /// The books on the path, by History id.
    books: Vec<String>,
    manual: Option<Vec<String>>,
    /// Target offsets from writing style, by History id (none: 0).
    offsets: Vec<(String, f64)>,
    /// Learning while reading, the books the reader has a place in.
    reading: Vec<PlanPlace>,
    /// Learning while reading, the word counts of the books read
    /// ([`read_books::Across::counts`], by `Arc` address; 0: none).
    read_counts: usize,
    /// The series the books name in their metadata, by History id
    /// ([`book_series`]).
    series: Vec<(String, hanstat::series::Meta)>,
}

#[derive(Clone, PartialEq)]
struct PlanPlace {
    id: String,
    path: PathBuf,
    plain_text: bool,
    at: reading_stats::LeftAt,
}

impl PlanPlace {
    fn running_word(&self, book: &plan::LibBook) -> Option<u64> {
        if !self.plain_text && book.has_positions() {
            let epub = reader::epub::Epub::open_for_id(&self.path, Some(&self.id)).ok()?;
            let href = epub.spine.get(self.at.spine as usize)?;
            let len = reader::chapter_text_len(&epub, href).max(1);
            return book.running_word_at(href, self.at.offset as f64 / len as f64);
        }
        // TXT profiles have no hrefs, and one TXT section can span several
        // reader chapters. Approximate from the reader's whole-book position.
        let lengths = chapter_lengths::get(&self.id).or_else(|| {
            let book = reader::epub::Epub::open_for_id(&self.path, Some(&self.id)).ok()?;
            Some(chapter_lengths::of_open(&self.id, &book))
        })?;
        Some(book.running_word_at_progress(chapter_lengths::through(&lengths, self.at)))
    }
}

impl PlanInputs {
    /// The same but for which books have word data, and that data: what
    /// changes with each book a batch finishes.
    fn same_but_word_data(&self, o: &PlanInputs) -> bool {
        let PlanInputs {
            lib,
            knowledge,
            params,
            books: _,
            manual,
            offsets,
            reading,
            read_counts,
            series,
        } = self;
        (lib.korean, lib.fold, lib.skip_hapax) == (o.lib.korean, o.lib.fold, o.lib.skip_hapax)
            && *knowledge == o.knowledge
            && *params == o.params
            && *manual == o.manual
            && *offsets == o.offsets
            && *reading == o.reading
            && *read_counts == o.read_counts
            && *series == o.series
    }
}

struct PlanDone {
    key: LibKey,
    lib: Arc<plan::Library>,
    /// What [`PlanLib::files`] says.
    files: Arc<HashMap<String, (Stamp, Stamp)>>,
    path: plan::Path,
    /// Reading the book with the most words known first, then the next.
    naive: plan::Path,
    /// With an order set by hand: the planner's own.
    optimised: Option<plan::Path>,
    known_words: usize,
    path_words: usize,
    secs: f64,
}

/// Books analysed one after another in the background, each recorded in the
/// History: several opened at once, books with no word data yet, or the
/// Library's books again.
struct Batch {
    mode: BatchMode,
    /// The inputs ([`App::lang_inputs`]) the books are analysed with.
    inputs: Option<[Inputs; 2]>,
    rx: Receiver<BatchMsg>,
    done: Arc<AtomicUsize>,
    /// Including `then_open`.
    total: usize,
    current: Arc<Mutex<String>>,
    cancel: Arc<AtomicBool>,
    failed: Vec<String>,
    /// Opened (analysed and shown) once the others are done, unless stopped.
    then_open: Option<OpenFile>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum BatchMode {
    /// Files opened together: added to the Library as new.
    Open,
    /// Library books, asked for: their rows are replaced where they are.
    Refresh,
    /// Library books whose inputs changed ([`App::auto_refresh`]): the same,
    /// and given way to anything else.
    Auto,
}

/// One book for a batch: its label, file, Chinese segmenter, and the sections
/// to include (`None`: the book's defaults).
struct BatchItem {
    label: String,
    path: PathBuf,
    kind: SegmenterKind,
    sections: Option<Vec<bool>>,
    /// A Library row of which only the known words changed: updated from its
    /// saved word data ([`coverage_only`]), or analysed again if that can't be.
    refresh: Option<Box<history::Entry>>,
    /// Existing Library book ids to replace once this book is recorded.
    replace: Vec<String>,
}

enum BatchMsg {
    /// With whether its word data changed, and any Library book ids to replace.
    Book(Box<history::Entry>, bool, Vec<String>),
    /// Label, file, error.
    Failed(String, PathBuf, String),
    /// A book analysed but not copied into the Library's folder: why.
    CopyFailed(String),
    Finished,
}

/// A book already in the Library whose title matches a file being opened.
#[derive(Clone, Debug, PartialEq, Eq)]
struct ExistingBook {
    id: String,
    title: String,
    korean: bool,
    format: String,
    han_total: u64,
    analysed: u64,
    file_name: String,
}

/// A file being opened whose title matches one or more books already in the
/// Library (different file contents).
#[derive(Clone, Debug, PartialEq, Eq)]
struct TitleConflict {
    path: PathBuf,
    title: String,
    existing: Vec<ExistingBook>,
}

/// One file ready to be opened/analysed, optionally replacing Library book(s).
#[derive(Clone, Debug, PartialEq, Eq)]
struct OpenFile {
    path: PathBuf,
    replace: Vec<String>,
}

/// Result of inspecting one file before opening.
#[derive(Clone, Debug, PartialEq, Eq)]
enum CheckedFile {
    Ready(PathBuf),
    Conflict(TitleConflict),
}

enum QueuedFile {
    Ready(OpenFile),
    Conflict(TitleConflict),
}

#[derive(Clone, Copy)]
enum ReplaceChoice {
    Replace,
    KeepBoth,
    Skip,
}

/// Files being checked for Library title matches, or waiting for the user's
/// replace/keep/skip decision in the dialog.
struct PendingOpen {
    /// Background thread inspecting titles (and SHA-256 on title hits).
    checking: Option<Receiver<Vec<CheckedFile>>>,
    /// Items in the order they were opened/dropped; `None` entries were skipped.
    items: Vec<Option<QueuedFile>>,
    /// Index in `items` of the conflict currently shown in the dialog.
    current: Option<usize>,
    /// Total number of conflicts in this open operation.
    total_conflicts: usize,
    /// Number of conflicts already decided.
    decided_conflicts: usize,
    /// Checkbox: apply the chosen action to every remaining conflict.
    apply_all: bool,
}

impl PendingOpen {
    fn checking(rx: Receiver<Vec<CheckedFile>>) -> Self {
        Self {
            checking: Some(rx),
            items: Vec::new(),
            current: None,
            total_conflicts: 0,
            decided_conflicts: 0,
            apply_all: false,
        }
    }

    fn from_checked(checked: Vec<CheckedFile>) -> Self {
        let mut items = Vec::with_capacity(checked.len());
        let mut total_conflicts = 0;
        let mut current = None;
        for c in checked {
            match c {
                CheckedFile::Ready(path) => items.push(Some(QueuedFile::Ready(OpenFile {
                    path,
                    replace: Vec::new(),
                }))),
                CheckedFile::Conflict(conflict) => {
                    if current.is_none() {
                        current = Some(items.len());
                    }
                    total_conflicts += 1;
                    items.push(Some(QueuedFile::Conflict(conflict)));
                }
            }
        }
        Self {
            checking: None,
            items,
            current,
            total_conflicts,
            decided_conflicts: 0,
            apply_all: false,
        }
    }

    fn apply_choice(&mut self, choice: ReplaceChoice) -> Option<Vec<OpenFile>> {
        let idx = self.current?;
        let apply_all = self.apply_all;
        let resolve = |slot: &mut Option<QueuedFile>| {
            let Some(QueuedFile::Conflict(c)) = slot.take() else {
                return false;
            };
            *slot = match choice {
                ReplaceChoice::Replace => Some(QueuedFile::Ready(OpenFile {
                    path: c.path,
                    replace: c.existing.into_iter().map(|e| e.id).collect(),
                })),
                ReplaceChoice::KeepBoth => Some(QueuedFile::Ready(OpenFile {
                    path: c.path,
                    replace: Vec::new(),
                })),
                ReplaceChoice::Skip => None,
            };
            true
        };
        if resolve(&mut self.items[idx]) {
            self.decided_conflicts += 1;
        }
        if apply_all {
            for slot in &mut self.items[idx + 1..] {
                if matches!(slot, Some(QueuedFile::Conflict(_))) && resolve(slot) {
                    self.decided_conflicts += 1;
                }
            }
        }
        self.current = self.items[idx + 1..]
            .iter()
            .position(|slot| matches!(slot, Some(QueuedFile::Conflict(_))))
            .map(|off| idx + 1 + off);
        if self.current.is_some() {
            return None;
        }
        Some(
            self.items
                .drain(..)
                .filter_map(|slot| match slot {
                    Some(QueuedFile::Ready(f)) => Some(f),
                    _ => None,
                })
                .collect(),
        )
    }
}

/// What a click in the reading path asks for.
enum PlanAction {
    Open(PathBuf),
    Move(usize, isize),
    LeaveOut(String),
    Include(String),
    MarkRead(String),
    SaveList(usize),
    Optimise,
    Backfill,
}

fn plan_left_out(ui: &mut egui::Ui, books: &[(String, String)], action: &mut Option<PlanAction>) {
    if books.is_empty() {
        return;
    }
    ui.separator();
    ui.collapsing(
        format!("Excluded books ({})", fmt_int(books.len() as u64)),
        |ui| {
            egui::ScrollArea::horizontal()
                .id_salt("plan-left-out")
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        for (id, title) in books {
                            if ui
                                .small_button(icons::rich(ui, format!("{ARROW_U_UP_LEFT} {title}")))
                                .on_hover_text("Put it back on the path")
                                .clicked()
                            {
                                *action = Some(PlanAction::Include(id.clone()));
                            }
                        }
                    });
                });
        },
    );
}

enum AnkiMsg {
    Opened(Result<anki::Collection, String>),
    Built {
        chinese: Box<Result<anki::Knowledge, String>>,
        korean: Option<Box<Result<anki::Knowledge, String>>>,
    },
}

#[derive(Default)]
struct AnkiState {
    settings: anki::Settings,
    profiles: Vec<anki::Profile>,
    col: Option<Arc<Mutex<anki::Collection>>>,
    info: Option<Arc<anki::CollectionInfo>>,
    knowledge: Option<Arc<anki::Knowledge>>,
    korean: Option<Arc<anki::Knowledge>>,
    /// One background job at a time (open or classify).
    rx: Option<Receiver<AnkiMsg>>,
    busy: &'static str,
    /// The selection changed while a job was running: classify again afterwards.
    dirty: bool,
    error: Option<String>,
    show_unused_types: bool,
    /// Segmentation used for the current (or running) classification.
    built_with: Option<anki::SegConfig>,
}

/// Vocabulary levels and word lists marked known (saved in known.json, known-ko.json, known-ja.json).
#[derive(Default)]
struct KnownState {
    breakdown: Option<navigation::Breakdown>,
    settings: known::Settings,
    error: Option<String>,
    window: bool,
    /// Anki (if on) plus these lists: what the book is compared with.
    merged: Option<Arc<anki::Knowledge>>,
    korean_merged: Option<Arc<anki::Knowledge>>,
    korean_import: Option<Receiver<Vec<Result<known::WordList, String>>>>,
    /// What `merged` was made from, so it is made again only when that
    /// changes: everything keyed by it (the Library's rows, the reading path,
    /// the statistics) is then left alone.
    merged_from: Option<MergedFrom>,
    /// `settings.marked` as a set, for the reader's popup (made again when
    /// `merged` is).
    marked_set: Arc<HashSet<String>>,
    korean_marked: Arc<HashSet<String>>,
    korean_names: Arc<HashSet<String>>,
}

/// What [`KnownState::merged`] is made from (see [`read_books::merged_knowledge`]).
#[derive(Clone)]
struct MergedFrom {
    /// The Anki classification in use (none while Anki is off).
    anki: Option<Arc<anki::Knowledge>>,
    korean_anki: Option<Arc<anki::Knowledge>>,
    match_across_scripts: bool,
    known: known::Settings,
}

impl PartialEq for MergedFrom {
    fn eq(&self, o: &Self) -> bool {
        let same_anki = match (&self.anki, &o.anki) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        same_anki
            && self.korean_anki.as_ref().map(Arc::as_ptr) == o.korean_anki.as_ref().map(Arc::as_ptr)
            && self.match_across_scripts == o.match_across_scripts
            && self.known == o.known
    }
}

/// Word discovery waits this long after the report last changed.
const DISCOVER_DELAY: std::time::Duration = std::time::Duration::from_millis(300);

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
enum AnkiFilter {
    #[default]
    All,
    NotKnown,
    Known,
    Is(Status),
}

impl AnkiFilter {
    const OPTIONS: [AnkiFilter; 9] = [
        AnkiFilter::All,
        AnkiFilter::NotKnown,
        AnkiFilter::Known,
        AnkiFilter::Is(Status::Mature),
        AnkiFilter::Is(Status::Young),
        AnkiFilter::Is(Status::Listed),
        AnkiFilter::Is(Status::Learning),
        AnkiFilter::Is(Status::New),
        AnkiFilter::Is(Status::NotInAnki),
    ];
    fn label(self) -> &'static str {
        match self {
            AnkiFilter::All => "All",
            AnkiFilter::NotKnown => "Unknown",
            AnkiFilter::Known => "Known",
            AnkiFilter::Is(s) => s.label(),
        }
    }
    fn matches(self, s: Status) -> bool {
        match self {
            AnkiFilter::All => true,
            AnkiFilter::NotKnown => !s.is_known(),
            AnkiFilter::Known => s.is_known(),
            AnkiFilter::Is(x) => s == x,
        }
    }
}

/// Text and colour of a book's script, as the Library's Language column
/// and the image exports show it.
fn script_badge(variant: Option<Variant>) -> (&'static str, Color32) {
    match variant {
        Some(Variant::Simplified) => (
            "简体中文",
            palette::pick(palette::MOCHA.red, palette::ink::RED),
        ),
        Some(Variant::Traditional) => (
            "繁體中文",
            palette::pick(palette::MOCHA.peach, palette::ink::PEACH),
        ),
        Some(Variant::Mixed) => (
            "简繁混合",
            palette::pick(palette::MOCHA.maroon, palette::ink::MAROON),
        ),
        _ => (
            "中文",
            palette::pick(palette::MOCHA.flamingo, palette::ink::FLAMINGO),
        ),
    }
}

fn status_colour(s: Status) -> Color32 {
    use palette::{MOCHA as M, ink};
    match s {
        Status::Mature => palette::pick(M.green, ink::GREEN),
        Status::Young => palette::pick(M.teal, ink::TEAL),
        Status::Listed => palette::pick(M.lavender, ink::LAVENDER),
        Status::Learning => palette::pick(M.yellow, ink::YELLOW),
        Status::New => palette::pick(M.blue, ink::BLUE),
        Status::NotInAnki => palette::weak(),
    }
}

fn status_text(s: Status, anki_on: bool) -> RichText {
    let t = RichText::new(if !anki_on && s == Status::NotInAnki {
        "Unknown"
    } else {
        s.label()
    });
    if s == Status::NotInAnki {
        t.weak()
    } else {
        t.color(status_colour(s))
    }
}

impl Default for App {
    fn default() -> Self {
        Self {
            path: None,
            segmenter: SegmenterKind::Auto,
            book_input: InputOptions::default(),
            user_words: Vec::new(),
            forced_set: Arc::default(),
            force_input: String::new(),
            vocabulary: Vocabulary::default(),
            preferences: Preferences::default(),
            statistics: Statistics::default(),
            default_segmenter: SegmenterKind::Auto,
            reader_preferences: None,
            package_dialog: false,
            dict_error: None,
            book: None,
            prep: None,
            included: Vec::new(),
            report: None,
            char_cum: Vec::new(),
            word_cum: Vec::new(),
            job: None,
            report_job: None,
            report_revision: 0,
            errors: Vec::new(),
            tab: Tab::Overview,
            char_filter: String::new(),
            word_filter: String::new(),
            suggest_filter: String::new(),
            suggest_details: false,
            word_sel: None,
            word_sel_pos: 0,
            word_sel_refill: false,
            cpm: None,
            settings_unsaved: false,
            style_weight_draft: None,
            ui_text_draft: None,
            toast: None,
            mascot: {
                let mut m = mascot::Mascot::default();
                m.set_custom(reader::load_mascot_lines());
                m
            },
            mascot_lines: reader::MascotLines::new(reader::load_mascot_lines()),
            image_job: None,
            suggestions: None,
            suggest_rx: None,
            discover_due: None,
            discover_cancel: None,
            selected: HashSet::new(),
            anki: AnkiState::default(),
            anki_filter: AnkiFilter::All,
            known: KnownState::default(),
            models: None,
            updater: Updater::default(),
            cache: Cache::open(),
            history: History::default(),
            history_error: None,
            moves: None,
            show_history: false,
            home: true,
            home_view: Default::default(),
            history_sort: (HistCol::Analysed, true),
            library_filter: String::new(),
            book_id: None,
            report_id: None,
            history_touch: false,
            covers: CoverStore::default(),
            history_tab: HistTab::Books,
            plan: PlanState::default(),
            stats: StatsState::load(),
            profile_requested: None,
            profile_jobs: HashMap::new(),
            profile_writes: Default::default(),
            profiles_version: 0,
            popup_info: popup_info::PopupInfo::default(),
            batch: None,
            settings: Settings::load(),
            style: StyleState::load(),
            auto: AutoRefresh::default(),
            read_dialog: None,
            read_words: Default::default(),
            across: Default::default(),
            reading_view: Default::default(),
            columns: library_books::ColumnsState::default(),
            exists: Exists::default(),
            removed: None,
            settings_window: false,
            graphics: startup::GraphicsInfo::default(),
            frame_pacer: startup::FramePacer::default(),
            reset_stats: false,
            pending_open: None,
            char_sort: (CharCol::Rank, false),
            word_sort: (WordCol::Rank, false),
            section_sort: (SectionCol::Index, false),
            suggest_sort: (SuggestCol::Note, false),
            char_rows: None,
            word_rows: None,
            report_gen: 0,
            window_size: None,
            window_maximized: false,
            window_placed: false,
            window_settle_until: 0.0,
            last_inner: None,
            inputs_memo: Default::default(),
            shortcuts: Shortcuts::default(),
            reader_shortcuts: ReaderShortcuts::default(),
            shortcut_capture: None,
            shortcut_note: None,
            focus_filter: false,
            typing_before: false,
            window_stack: Vec::new(),
            whats_new: None,
            reader: None,
            app_dict: reader::AppDict::new(),
            audiobook: None,
            transfer: Default::default(),
            du: duchinese::DuState::default(),
            duru: duru::State::default(),
            slow_chinese: slow_chinese::State::default(),
        }
    }
}

fn cumulative(counts: impl Iterator<Item = u32>, total: u64) -> Vec<f64> {
    let mut acc = 0u64;
    counts
        .map(|n| {
            acc += n as u64;
            acc as f64 * 100.0 / total.max(1) as f64
        })
        .collect()
}

impl App {
    fn start(&mut self, path: PathBuf, ctx: egui::Context) {
        self.start_replacing(path, Vec::new(), ctx);
    }

    fn start_replacing(&mut self, path: PathBuf, replace: Vec<String>, ctx: egui::Context) {
        // An analysis still running (another book, or other options) stops.
        if let Some(j) = self.job.take() {
            j.cancel.store(true, Ordering::Relaxed);
        }
        // Reuse extraction only for a rerun with the same path and encoding.
        let cached = self
            .book
            .clone()
            .filter(|_| self.path.as_deref() == Some(path.as_path()));
        let current_sections = cached.as_ref().map(|_| self.included.clone());
        self.path = Some(path.clone());
        self.clear_error("open");
        let (tx, rx) = channel();
        let done = Arc::new(AtomicUsize::new(0));
        let total = Arc::new(AtomicUsize::new(0));
        let stage = Arc::new(Mutex::new("Reading file…".to_owned()));
        let cancel = Arc::new(AtomicBool::new(false));
        let (d2, t2, s2, c3) = (done.clone(), total.clone(), stage.clone(), cancel.clone());
        let kind = self.segmenter;
        let settings = self.settings.clone();
        let cache = self.cache.clone();
        let words = self.user_words.clone();
        let korean_names = self.known.settings.korean.names.clone();
        // Imported word lists join words the segmenter split.
        let known_words = self.known.settings.segmenter_words();
        let saved_sections: HashMap<_, _> = self
            .history
            .all()
            .filter_map(|e| e.sections.clone().map(|s| (e.id.clone(), s)))
            .collect();
        let fold = self.fold_chars();
        let llm_review = self.settings.llm_segmentation;
        let books_dir = self.history.books();
        std::thread::spawn(move || {
            let res = (|| {
                let input = settings.inputs_for(&path, None);
                let book = match cached {
                    Some(b) => b,
                    None => Arc::new(input.load(&path, cache.as_ref())?),
                };
                // First use of a model: download it (pinned + checksummed) with visible progress.
                let (tr, si) = analyze::detect_variant(&book);
                let resolved = kind.for_book(&book, hanstat::script::classify(tr, si));
                if let Some(m) = hanstat::segment::model_for(resolved)
                    && !m.is_cached()
                {
                    *s2.lock().unwrap() = format!(
                        "Downloading {} ({:.0} MB, first use only)…",
                        m.title,
                        m.total_size() as f64 / 1e6
                    );
                    let c2 = ctx.clone();
                    m.ensure(&|d, t| {
                        t2.store(t as usize, Ordering::Relaxed);
                        d2.store(d as usize, Ordering::Relaxed);
                        c2.request_repaint_after(std::time::Duration::from_millis(100));
                    })?;
                    d2.store(0, Ordering::Relaxed);
                }
                if llm_review && !resolved.is_korean() && hanstat::seg_llm::supported() {
                    let dl = hanstat::seg_llm::download_size();
                    if dl > 0 {
                        *s2.lock().unwrap() = format!(
                            "Downloading local AI model ({:.1} GB, first use only)…",
                            dl as f64 / 1e9
                        );
                        let c2 = ctx.clone();
                        let _ = hanstat::seg_llm::ensure_models(&|d, t| {
                            t2.store(t as usize, Ordering::Relaxed);
                            d2.store(d as usize, Ordering::Relaxed);
                            c2.request_repaint_after(std::time::Duration::from_millis(100));
                        });
                        d2.store(0, Ordering::Relaxed);
                    }
                }
                let para_total: usize = book.sections.iter().map(|s| s.paragraphs.len()).sum();
                *s2.lock().unwrap() = format!("Segmenting with {}…", resolved.label());
                t2.store(para_total, Ordering::Relaxed);
                let c2 = ctx.clone();
                let seg_label = resolved.label();
                let on_llm = |stage: analyze::LlmProgress| {
                    match stage {
                        analyze::LlmProgress::Starting => {
                            *s2.lock().unwrap() = "Starting local AI (Qwen3.5-4B)…".to_owned();
                            t2.store(0, Ordering::Relaxed);
                            d2.store(0, Ordering::Relaxed);
                        }
                        analyze::LlmProgress::ConfirmingNames(done, total) => {
                            *s2.lock().unwrap() = "Checking book names with local AI…".to_owned();
                            t2.store(total, Ordering::Relaxed);
                            d2.store(done, Ordering::Relaxed);
                        }
                        analyze::LlmProgress::Segmenting => {
                            *s2.lock().unwrap() = format!("Segmenting with {seg_label}…");
                            t2.store(para_total, Ordering::Relaxed);
                            d2.store(0, Ordering::Relaxed);
                        }
                        analyze::LlmProgress::Reviewing(done, total) => {
                            *s2.lock().unwrap() = "Refining segmentation with local AI…".to_owned();
                            t2.store(total, Ordering::Relaxed);
                            d2.store(done, Ordering::Relaxed);
                        }
                    }
                    c2.request_repaint_after(std::time::Duration::from_millis(100));
                };
                let prep = analyze::analyze_book_ext(
                    &book,
                    kind,
                    if book.korean { &korean_names } else { &words },
                    if book.korean { &[] } else { &known_words },
                    analyze::AnalysisOptions { llm_review },
                    cache.as_ref(),
                    &|d, _| {
                        d2.fetch_max(d, Ordering::Relaxed);
                        c2.request_repaint_after(std::time::Duration::from_millis(100));
                    },
                    Some(&on_llm),
                    &c3,
                )?;
                // The Library's own copy, read from now on.
                let (path, file_id, copy_error) = match books::import(&books_dir, &path, None) {
                    Ok(i) => {
                        if i.copied && c3.load(Ordering::Relaxed) {
                            // Replaced by another analysis meanwhile: not kept.
                            books::delete(&books_dir, &i.id);
                            return Err(analyze::CANCELLED.to_owned());
                        }
                        (i.path, Some(i.id), None)
                    }
                    Err(e) => (path.clone(), history::file_id(&path).ok(), Some(e)),
                };
                // The cover's thumbnail for the History view; the same file always has the same cover.
                if let (Some(id), Some(cover)) = (&file_id, &book.cover) {
                    let dest = history::cover_path(id);
                    if !dest.is_file() {
                        let _ = history::save_cover(cover, &dest);
                    }
                    // And a large one for Home.
                    let large = history::large_cover_path(id);
                    if !large.is_file() {
                        let _ = history::save_large_cover(cover, &large);
                    }
                }
                let included = current_sections
                    .or_else(|| {
                        file_id
                            .as_ref()
                            .and_then(|id| saved_sections.get(id).cloned())
                    })
                    .filter(|s| s.len() == book.sections.len())
                    .unwrap_or_else(|| {
                        book.sections.iter().map(|s| s.default_included()).collect()
                    });
                let built = BuiltReport::new(&book, &prep, &included, fold);
                Ok(Loaded {
                    book,
                    input,
                    prep: Arc::new(prep),
                    included,
                    built,
                    file_id,
                    path,
                    copy_error,
                    replace,
                })
            })();
            let _ = tx.send(JobMsg::Done(res));
            ctx.request_repaint();
        });
        self.job = Some(Job {
            rx,
            done,
            total,
            stage,
            cancel,
        });
    }

    /// Show `e` above the content, replacing an earlier error of the same kind.
    fn set_error(&mut self, kind: &'static str, e: String) {
        self.errors.retain(|(k, _)| *k != kind);
        self.errors.push((kind, e));
    }

    fn clear_error(&mut self, kind: &'static str) {
        self.errors.retain(|(k, _)| *k != kind);
    }

    fn open(&mut self, path: PathBuf, ctx: &egui::Context) {
        self.open_replacing(path, Vec::new(), ctx);
    }

    fn open_replacing(&mut self, path: PathBuf, replace: Vec<String>, ctx: &egui::Context) {
        self.show_history = false;
        self.home = false;
        self.clear_book();
        self.segmenter = self.default_segmenter;
        self.start_replacing(path, replace, ctx.clone());
    }

    /// Let go of the open book's analysis.
    fn clear_book(&mut self) {
        self.package_dialog = false;
        self.book = None;
        self.prep = None;
        self.report = None;
        self.report_job = None;
        if let Some(c) = self.discover_cancel.take() {
            c.store(true, Ordering::Relaxed);
        }
        self.discover_due = None;
        self.suggest_rx = None;
        self.suggestions = None;
        self.selected.clear();
        self.book_input = InputOptions::default();
    }

    /// Close the book being shown or analysed if it is `entry`'s. A removed
    /// book left open would be recorded in the Library again by the next
    /// change to its numbers, and reopened by a restart, without its file.
    fn close_if_open(&mut self, entry: &history::Entry) {
        let shown = self.book.is_some() && self.book_id.as_deref() == Some(entry.id.as_str());
        let same_file = self
            .path
            .as_deref()
            .is_some_and(|p| history::same_path(p, &entry.path));
        if !shown && !same_file {
            return;
        }
        // Its analysis: while another book's runs, none is shown and `path` is
        // that one's.
        if let Some(j) = self.job.take() {
            j.cancel.store(true, Ordering::Relaxed);
        }
        self.clear_book();
        self.included.clear();
        self.book_id = None;
        self.report_id = None;
        self.path = None;
        self.clear_error("open");
    }

    /// Re-run with the same file (e.g. different segmenter/dictionary/encoding).
    fn rerun(&mut self, ctx: &egui::Context, reextract: bool) {
        if let Some(p) = self.path.clone() {
            if reextract {
                self.book = None;
            }
            self.start(p, ctx.clone());
        }
    }

    fn rebuild_report(&mut self, ctx: &egui::Context) {
        if self.report_job.is_some() {
            return;
        }
        let (Some(book), Some(prep)) = (self.book.clone(), self.prep.clone()) else {
            return;
        };
        let (tx, rx) = channel();
        self.report_job = Some((rx, ctx.clone()));
        let included = self.included.clone();
        let fold = self.fold_chars();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(BuiltReport::new(&book, &prep, &included, fold));
            ctx.request_repaint();
        });
    }

    fn publish_report(&mut self, built: BuiltReport, ctx: &egui::Context) {
        if let Some(c) = self.discover_cancel.take() {
            c.store(true, Ordering::Relaxed);
        }
        self.suggest_rx = None;
        self.discover_due = Some(std::time::Instant::now() + DISCOVER_DELAY);
        self.char_cum = built.char_cum;
        self.word_cum = built.word_cum;
        self.report = Some(built.report);
        self.report_id = self.book_id.clone();
        self.report_revision += 1;
        self.report_gen += 1;
        self.refresh_anki_coverage(ctx);
    }

    fn poll_report(&mut self, wait: bool) {
        while let Some((rx, ctx)) = self.report_job.take() {
            let ready = if wait {
                rx.recv().ok()
            } else {
                match rx.try_recv() {
                    Ok(built) => Some(built),
                    Err(TryRecvError::Empty) => {
                        self.report_job = Some((rx, ctx));
                        return;
                    }
                    Err(TryRecvError::Disconnected) => None,
                }
            };
            let Some(built) = ready else { return };
            if built.report.chars_folded == self.fold_chars()
                && built
                    .report
                    .sections
                    .iter()
                    .map(|s| s.included)
                    .eq(self.included.iter().copied())
            {
                self.publish_report(built, &ctx);
                return;
            }
            self.rebuild_report(&ctx);
            if !wait {
                return;
            }
        }
    }

    /// Start word discovery once [`DISCOVER_DELAY`] has passed since the
    /// report last changed.
    fn start_discovery(&mut self, ctx: &egui::Context) {
        let Some(due) = self.discover_due else { return };
        let now = std::time::Instant::now();
        if now < due {
            ctx.request_repaint_after(due - now);
            return;
        }
        self.discover_due = None;
        let (Some(book), Some(r)) = (&self.book, &self.report) else {
            return;
        };
        if r.segmenter.is_korean() {
            self.suggestions = Some(
                r.proper_names
                    .iter()
                    .filter(|(word, _)| !self.known.korean_names.contains(word))
                    .map(|(word, n)| discover::Candidate {
                        word: word.clone(),
                        occurrences: *n,
                        kept_whole: *n,
                        cohesion: 0.0,
                        dependency: 0.0,
                        left_entropy: 0.0,
                        right_entropy: 0.0,
                        in_dictionary: false,
                        recommended: false,
                    })
                    .collect(),
            );
            return;
        }
        let (tx, rx) = channel();
        let (book, included, word_freq) =
            (book.clone(), self.included.clone(), r.word_freq.clone());
        let mut known: HashSet<String> = self.user_words.iter().cloned().collect();
        known.extend(r.auto_names.iter().cloned());
        let opts = discover::Options::for_report(r);
        let cancel = Arc::new(AtomicBool::new(false));
        let c2 = cancel.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            if let Some(found) =
                discover::discover_cancellable(&book, &included, &word_freq, &known, &opts, &c2)
            {
                let _ = tx.send(found);
                ctx.request_repaint();
            }
        });
        self.discover_cancel = Some(cancel);
        self.suggest_rx = Some(rx);
    }

    // ----- Anki -----

    /// Load the saved settings: forced words, Anki, known words.
    fn anki_init(&mut self, ctx: &egui::Context) {
        let (w, warn) = hanstat::load_user_dict();
        self.user_words = w;
        self.forced_set = Arc::new(self.user_words.iter().cloned().collect());
        self.dict_error = warn;
        let (s, warn) = anki::Settings::load();
        self.anki.settings = s;
        self.anki.error = warn;
        let (k, warn) = known::Settings::load();
        self.known.settings = k;
        self.known.error = warn;
        self.refresh_anki_coverage(ctx);
        self.anki.profiles = anki::find_profiles();
        if self.anki.settings.enabled && self.anki.settings.collection.is_some() {
            // Clears copies left behind by earlier runs before making its own.
            self.anki_open(ctx);
        } else {
            std::thread::spawn(|| anki::remove_stale_copies(&anki::copies_root(), None));
        }
    }

    /// Open the saved collection, or the first profile's if none is chosen yet.
    fn anki_open_default(&mut self, ctx: &egui::Context) {
        if self.anki.settings.collection.is_none() {
            self.anki.profiles = anki::find_profiles();
            self.anki.settings.collection =
                self.anki.profiles.first().map(|p| p.collection.clone());
        }
        self.anki_open(ctx);
    }

    fn anki_open(&mut self, ctx: &egui::Context) {
        let Some(path) = self.anki.settings.collection.clone() else {
            return;
        };
        self.anki.error = None;
        self.anki.col = None;
        self.anki.info = None;
        self.anki.knowledge = None;
        self.anki.dirty = false;
        self.anki.busy = "Reading Anki collection…";
        let (tx, rx) = channel();
        let wake = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(AnkiMsg::Opened(anki::Collection::open(&path)));
            wake.request_repaint();
        });
        // Replacing the receiver discards any job still running for the old collection.
        self.anki.rx = Some(rx);
        self.refresh_anki_coverage(ctx);
    }

    /// Sentence fields are segmented like the current book.
    fn anki_seg_config(&self) -> anki::SegConfig {
        anki::SegConfig::new(
            self.segmenter,
            self.prep
                .as_ref()
                .map(|p| p.segmenter_kind)
                .filter(|k| !k.is_korean()),
            &self.user_words,
        )
    }

    fn anki_rebuild(&mut self, ctx: &egui::Context) {
        if self.anki.rx.is_some() {
            self.anki.dirty = true;
            return;
        }
        let Some(col) = self.anki.col.clone() else {
            return;
        };
        if !self.anki.settings.has_selection() {
            self.anki.knowledge = None;
            self.anki.korean = None;
            self.refresh_anki_coverage(ctx);
            return;
        }
        self.anki.busy = "Classifying Anki notes…";
        let s = self.anki.settings.clone();
        let seg = self.anki_seg_config();
        let korean_names = self.known.settings.korean.names.clone();
        let korean_ready = hanstat::models::KIWI.is_some_and(|model| model.is_cached());
        self.anki.built_with = Some(seg.clone());
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let col = col.lock().unwrap_or_else(|e| e.into_inner());
            let chinese = Box::new(col.knowledge(&s, &seg));
            let korean = korean_ready.then(|| {
                Box::new(col.knowledge(
                    &s,
                    &anki::SegConfig::new(SegmenterKind::Kiwi, None, &korean_names),
                ))
            });
            let _ = tx.send(AnkiMsg::Built { chinese, korean });
            ctx.request_repaint();
        });
        self.anki.rx = Some(rx);
    }

    /// The user changed the selection or an option: persist it, then re-classify.
    fn anki_changed(&mut self, ctx: &egui::Context) {
        if let Err(e) = self.anki.settings.save() {
            self.anki.error = Some(e);
        }
        self.anki_rebuild(ctx);
        // "Match Traditional ↔ Simplified" also decides how the book's
        // characters are counted.
        if self.report_job.is_some()
            || self
                .report
                .as_ref()
                .is_some_and(|r| r.chars_folded != self.fold_chars())
        {
            self.rebuild_report(ctx);
        } else {
            self.refresh_anki_coverage(ctx);
        }
    }

    /// Count the Traditional and Simplified forms of a Chinese character as
    /// one: the "Match Traditional ↔ Simplified" option.
    fn fold_chars(&self) -> bool {
        self.anki.settings.match_across_scripts
    }

    fn poll_anki(&mut self, ctx: &egui::Context) {
        let Some(rx) = &self.anki.rx else { return };
        let msg = match rx.try_recv() {
            Ok(m) => m,
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
                return;
            }
            Err(_) => {
                self.anki.rx = None;
                return;
            }
        };
        self.anki.rx = None;
        self.anki.busy = "";
        match msg {
            AnkiMsg::Opened(Ok(c)) => {
                let before = self.anki.settings.clone();
                self.anki.settings.rebind(&c.info);
                if self.anki.settings != before
                    && let Err(e) = self.anki.settings.save()
                {
                    self.anki.error = Some(e);
                }
                self.anki.info = Some(c.info.clone());
                self.anki.col = Some(Arc::new(Mutex::new(c)));
                self.anki_rebuild(ctx);
            }
            AnkiMsg::Built { chinese, korean } => {
                match *chinese {
                    Ok(k) => self.anki.knowledge = Some(Arc::new(k)),
                    Err(e) => self.anki.error = Some(e),
                }
                if let Some(result) = korean {
                    match *result {
                        Ok(k) => self.anki.korean = Some(Arc::new(k)),
                        Err(e) => self.anki.error = Some(e),
                    }
                }
                self.refresh_anki_coverage(ctx);
                if std::mem::take(&mut self.anki.dirty) {
                    self.anki_rebuild(ctx);
                }
            }
            AnkiMsg::Opened(Err(e)) => self.anki.error = Some(e),
        }
    }

    /// Make the known words (Anki, if on, plus the levels, word lists and
    /// books marked known) again, if what they are made from has changed.
    fn update_merged(&mut self) {
        let from = MergedFrom {
            anki: self
                .anki
                .knowledge
                .clone()
                .filter(|_| self.anki.settings.enabled),
            korean_anki: self
                .anki
                .korean
                .clone()
                .filter(|_| self.anki.settings.enabled),
            match_across_scripts: self.anki.settings.match_across_scripts,
            known: self.known.settings.clone(),
        };
        if self.known.merged_from.as_ref() == Some(&from) {
            return;
        }
        self.known.breakdown = None;
        self.known.merged = read_books::merged_knowledge(&self.anki, &self.known.settings);
        self.known.korean_merged = self
            .known
            .settings
            .korean_knowledge(from.korean_anki.as_deref())
            .map(Arc::new);
        self.known.merged_from = Some(from);
        self.known.marked_set = Arc::new(self.known.settings.marked.iter().cloned().collect());
        self.known.korean_marked =
            Arc::new(self.known.settings.korean.marked.iter().cloned().collect());
        self.known.korean_names =
            Arc::new(self.known.settings.korean.names.iter().cloned().collect());
    }

    fn poll_korean_lists(&mut self, ctx: &egui::Context) {
        let Some(rx) = &self.known.korean_import else {
            return;
        };
        let result = match rx.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => {
                self.known.korean_import = None;
                return;
            }
        };
        self.known.korean_import = None;
        let mut errors = Vec::new();
        let mut changed = false;
        for list in result {
            match list {
                Ok(list) => {
                    let lists = &mut self.known.settings.korean.lists;
                    lists.retain(|l| l.path != list.path);
                    lists.push(list);
                    changed = true;
                }
                Err(e) => errors.push(e),
            }
        }
        self.known.error = (!errors.is_empty()).then(|| errors.join("\n"));
        if changed {
            self.known_changed(ctx);
        }
    }

    fn refresh_anki_coverage(&mut self, ctx: &egui::Context) {
        self.update_merged();
        // Names don't count against the difficulty: the user dictionary plus
        // the recommended Suggested words (once discovery has finished).
        let korean = self
            .report
            .as_ref()
            .is_some_and(|r| r.segmenter.is_korean());
        let mut names = if korean {
            (*self.known.korean_names).clone()
        } else {
            (*self.forced_set).clone()
        };
        if let Some(r) = &self.report {
            names.extend(r.auto_names.iter().cloned());
        }
        if !korean {
            names.extend(
                self.suggestions
                    .iter()
                    .flatten()
                    .filter(|c| c.recommended)
                    .map(|c| c.word.clone()),
            );
        }
        let skip_hapax = self.settings.skip_hapax;
        let Some(r) = &mut self.report else { return };
        self.report_gen += 1;
        r.anki = if korean {
            &self.known.korean_merged
        } else {
            &self.known.merged
        }
        .as_ref()
        .map(|k| BookCoverage::compute(k, &r.char_freq, &r.word_freq, &names, skip_hapax));
        if r.anki.is_none() {
            self.anki_filter = AnkiFilter::All;
        }
        self.record_history(&names, ctx);
    }

    /// Save the Overview's numbers as the book's history entry, replacing
    /// the one from an earlier analysis, and its words for the reading path
    /// when they changed. `names`: as left out of the difficulty.
    fn record_history(&mut self, names: &HashSet<String>, ctx: &egui::Context) {
        let (Some(r), Some(id), Some(path)) = (&self.report, &self.report_id, &self.path) else {
            return;
        };
        let requested = self
            .profile_requested
            .as_ref()
            .is_some_and(|(rev, saved_names)| *rev == self.report_revision && saved_names == names);
        if !requested && let (Some(book), Some(prep)) = (&self.book, &self.prep) {
            let profile = Profile::from_report(id, r, names);
            let (book, prep) = (book.clone(), prep.clone());
            let included: Vec<_> = r.sections.iter().map(|s| s.included).collect();
            let profile_path = self.history.profile(id);
            let pos_path = self.history.positions(id);
            let (tx, rx) = channel();
            let cancel = Arc::new(AtomicBool::new(false));
            let changed = self.profile_jobs.remove(id).map_or_else(
                || Arc::new(AtomicBool::new(false)),
                |old| {
                    old.cancel.store(true, Ordering::Release);
                    old.changed
                },
            );
            self.profile_jobs.insert(
                id.clone(),
                ProfileJob {
                    cancel: cancel.clone(),
                    changed: changed.clone(),
                    rx,
                },
            );
            let writes = self.profile_writes.clone();
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                let result = (|| {
                    if cancel.load(Ordering::Relaxed) {
                        return Ok(());
                    }
                    let positions =
                        profile::Positions::from_analysis(&book, &prep, &included, &profile.words);
                    let digest = profile.digest();
                    let _write = writes.lock().unwrap_or_else(|e| e.into_inner());
                    if cancel.load(Ordering::Acquire) {
                        return Ok(());
                    }
                    let profile_changed =
                        Profile::load(&profile_path).map(|p| p.digest()) != Some(digest);
                    if profile_changed {
                        profile.save(&profile_path)?;
                        changed.store(true, Ordering::Release);
                    }
                    let positions_changed =
                        profile::Positions::load(&pos_path, digest, profile.words.len()).as_ref()
                            != Some(&positions);
                    if positions_changed {
                        positions.save(&pos_path, digest)?;
                        changed.store(true, Ordering::Release);
                    }
                    Ok(())
                })();
                let _ = tx.send(result);
                ctx.request_repaint();
            });
            self.profile_requested = Some((self.report_revision, names.clone()));
        }
        let entry = history::Entry {
            id: id.clone(),
            path: std::path::absolute(path).unwrap_or_else(|_| path.clone()),
            title: r
                .title
                .clone()
                .filter(|t| !t.trim().is_empty())
                .unwrap_or_else(|| file_stem(path)),
            analysed: history::now(),
            stats: history::Stats::from_report(r),
            sections: Some(r.sections.iter().map(|s| s.included).collect()),
            inputs: String::new(),
        };
        let mut entry = entry;
        entry.inputs = self
            .lang_inputs(entry.stats.language.is_korean())
            .map(|i| i.joined())
            .unwrap_or_default();
        let touch = std::mem::take(&mut self.history_touch);
        if let Err(e) = self.history.record(entry, touch) {
            self.history_error = Some(e);
        }
    }

    fn poll_profiles(&mut self, wait: bool) {
        self.profile_jobs.retain(|id, job| {
            let result = if wait {
                job.rx.recv().ok()
            } else {
                match job.rx.try_recv() {
                    Ok(result) => Some(result),
                    Err(TryRecvError::Empty) => return true,
                    Err(TryRecvError::Disconnected) => None,
                }
            };
            if job.changed.load(Ordering::Acquire) {
                self.exists.set(self.history.profile(id), true);
                self.profiles_version += 1;
            }
            if let Some(Err(err)) = result {
                if self.report_id.as_ref() == Some(id) {
                    self.profile_requested = None;
                }
                self.history_error = Some(err);
            }
            false
        });
    }

    fn finish_profile_for(&mut self, id: &str) {
        if let Some(job) = self.profile_jobs.remove(id) {
            job.cancel.store(true, Ordering::Release);
        }
        if self.report_id.as_deref() == Some(id) {
            self.profile_requested = None;
        }
        let _write = self
            .profile_writes
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if hanstat::saver::is_pending(&self.history.profile(id))
            || hanstat::saver::is_pending(&self.history.positions(id))
        {
            hanstat::saver::flush();
        }
    }

    fn anki_page(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let mut changed = false;
        let mut reopen = false;
        ui.horizontal_wrapped(|ui| {
            ui.heading("Anki collection");
            if ui.button("Set up card creation…").clicked() {
                self.app_dict.open_card_setup(ctx);
            }
        });
        ui.scope(|ui| {
                let a = &mut self.anki;
                changed |= ui
                    .checkbox(&mut a.settings.enabled, "Show known-vocabulary statistics from Anki")
                    .changed();
                ui.horizontal_wrapped(|ui| {
                    ui.label("Collection:");
                    let current = a.settings.collection.clone();
                    let shown = current
                        .as_ref()
                        .map(|p| {
                            a.profiles
                                .iter()
                                .find(|pr| &pr.collection == p)
                                .map(|pr| format!("Profile: {}", pr.name))
                                .unwrap_or_else(|| p.display().to_string())
                        })
                        .unwrap_or_else(|| "(none)".into());
                    egui::ComboBox::from_id_salt("anki-profile")
                        .selected_text(shown)
                        .width(260.0)
                        .show_ui(ui, |ui| {
                            for p in &a.profiles {
                                if ui
                                    .selectable_label(current.as_ref() == Some(&p.collection), &p.name)
                                    .on_hover_text(p.collection.display().to_string())
                                    .clicked()
                                    && current.as_ref() != Some(&p.collection)
                                {
                                    a.settings.collection = Some(p.collection.clone());
                                    reopen = true;
                                }
                            }
                        });
                    if ui.button("Browse…").clicked()
                        && let Some(p) = rfd::FileDialog::new()
                            .add_filter("Anki collection", &["anki2", "anki21"])
                            .pick_file()
                    {
                        a.settings.collection = Some(p);
                        reopen = true;
                    }
                    if ui
                        .add_enabled(a.settings.collection.is_some(), egui::Button::new(icons::rich(ui, format!("{ARROW_CLOCKWISE} Reload"))))
                        .on_hover_text("Re-read the collection, e.g. after reviewing in Anki")
                        .clicked()
                    {
                        reopen = true;
                    }
                    if !a.busy.is_empty() {
                        palette::spinner(ui);
                        ui.label(a.busy);
                    }
                });
                if let Some(e) = &a.error {
                    ui.label(icons::rich(ui, RichText::new(format!("{WARNING} {e}")).color(palette::error())));
                }
                if a.profiles.is_empty() && a.settings.collection.is_none() {
                    let base = anki::anki_base()
                        .map_or_else(|| "Anki's data folder".to_owned(), |b| b.display().to_string());
                    ui.label(format!("No Anki profiles found in {base}. Use Browse… to pick a collection.anki2."));
                }
                let Some(info) = a.info.clone() else { return };
                // Options and results are pinned to the bottom; the deck and
                // field lists get whatever height is left and scroll inside it.
                let bottom_max = (ui.available_height() * 0.45).max(80.0);
                egui::Panel::bottom("anki-bottom")
                    .frame(egui::Frame::NONE.inner_margin(egui::Margin { top: 6, ..Default::default() }))
                    .show(ui, |ui| {
                egui::ScrollArea::both()
                    .id_salt("anki-bottom-scroll")
                    .max_height(bottom_max)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    changed |= ui
                        .checkbox(&mut a.settings.include_suspended, "Count suspended cards")
                        .on_hover_text("On: a suspended card counts like any other card. Off: suspended cards are ignored.")
                        .changed();
                });
                ui.horizontal_wrapped(|ui| {
                    changed |= ui
                        .checkbox(&mut a.settings.mature_by_stability, "Mature by FSRS stability")
                        .on_hover_text(format!(
                            "Off: a review card is mature at an interval of {} days or more (Anki's definition). The interval depends on desired retention: \
                             at 90% it is about the stability, above 90% shorter, below 90% longer.\n\
                             On: a review card is mature once its FSRS stability (the days until recall falls to 90%) reaches the value on the slider, \
                             whatever the desired retention. Cards without FSRS data keep the interval rule.",
                            anki::MATURE_IVL
                        ))
                        .changed();
                    let r = ui.add_enabled(
                        a.settings.mature_by_stability,
                        egui::Slider::new(&mut a.settings.mature_stability_days, 1..=365)
                            .logarithmic(true)
                            .prefix("≥ ")
                            .suffix(" d"),
                    );
                    // Reclassify once the drag ends, not on every frame of it.
                    changed |= r.drag_stopped() || (r.changed() && !r.dragged());
                });
                if !a.settings.has_selection() {
                    ui.label(RichText::new("Select at least one deck and one field.").color(palette::warn()));
                } else if let Some(k) = &a.knowledge {
                    let s = &k.summary;
                    ui.add_space(4.0);
                    ui.label(format!(
                        "{}{}{}{}{}",
                        plural(s.notes, "note"),
                        if s.notes_without_chinese > 0 {
                            format!(
                                " ({} {} no Chinese in the ticked fields)",
                                fmt_int(s.notes_without_chinese),
                                if s.notes_without_chinese == 1 { "has" } else { "have" }
                            )
                        } else {
                            String::new()
                        },
                        if s.suspended_excluded > 0 {
                            format!(", {} ignored", plural(s.suspended_excluded, "suspended card"))
                        } else {
                            String::new()
                        },
                        if s.no_stability > 0 {
                            format!(
                                ", {} without FSRS stability counted using the {}-day interval",
                                plural(s.no_stability, "review card"),
                                anki::MATURE_IVL
                            )
                        } else {
                            String::new()
                        },
                        match s.segmenter {
                            Some(k) if s.sentences > 0 => format!(
                                ", {} split into words ({})",
                                plural(s.sentences, "sentence"),
                                k.label()
                            ),
                            _ => String::new(),
                        }
                    ));
                    status_grid(ui, "anki-summary", &[("Cards", &s.cards), ("Words", &s.words), ("Characters", &s.chars)]);
                }
                ui.add_space(6.0);
                ui.label(
                    RichText::new(format!(
                        "{0} Learning and relearning cards are not counted as known. \
                         {2} HTML, sound tags and [readings] are ignored. \
                         Analysis reads a temporary copy and leaves your collection unchanged. Adding notes from the popup uses AnkiConnect. Choices are saved to {1}.",
                        match a.settings.stability_threshold() {
                            None => format!(
                                "Young = review interval under {0} days, mature = {0}+ days (Anki's definitions).",
                                anki::MATURE_IVL
                            ),
                            Some(t) => format!(
                                "Mature = review card with FSRS stability of {t}+ days, young = below that (cards without FSRS data: interval of {}+ days).",
                                anki::MATURE_IVL
                            ),
                        },
                        anki::Settings::path().display(),
                        "A ticked field holding a word counts as that word; one holding a sentence is split into words with the book's segmenter.",
                    ))
                    .weak()
                    .small(),
                );
                    });
                    });
                egui::CentralPanel::no_frame().show(ui, |ui| {
                ui.separator();
                ui.columns(2, |cols| {
                    let ui = &mut cols[0];
                    ui.strong("Decks");
                    ui.label(RichText::new("A deck includes its subdecks.").weak());
                    egui::ScrollArea::both()
                        .id_salt("anki-decks")
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            for d in &info.decks {
                                ui.horizontal(|ui| {
                                    ui.add_space(d.depth() as f32 * 18.0);
                                    let mut v = a.settings.deck_selected(d);
                                    if ui
                                        .checkbox(&mut v, format!("{}  ({})", d.leaf(), plural(d.cards, "card")))
                                        .on_hover_text(&d.name)
                                        .changed()
                                    {
                                        a.settings.set_deck(d, v);
                                        a.settings.enabled = true;
                                        changed = true;
                                    }
                                });
                            }
                        });

                    let ui = &mut cols[1];
                    ui.horizontal(|ui| {
                        ui.strong("Note types → fields");
                        ui.checkbox(&mut a.show_unused_types, "show unused");
                    });
                    ui.label(RichText::new("Tick the fields that hold Chinese words or sentences. Sentences are split into words.").weak());
                    egui::ScrollArea::both()
                        .id_salt("anki-types")
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            for nt in info
                                .note_types
                                .iter()
                                .filter(|n| n.notes > 0 || a.show_unused_types)
                            {
                                let n_sel = nt
                                    .fields
                                    .iter()
                                    .filter(|f| a.settings.field_selected(nt, f))
                                    .count();
                                let title = if n_sel > 0 {
                                    RichText::new(format!("{}  ({}, {})", nt.name, plural(nt.notes, "note"), plural(n_sel as u64, "field"))).strong()
                                } else {
                                    RichText::new(format!("{}  ({})", nt.name, plural(nt.notes, "note")))
                                };
                                egui::CollapsingHeader::new(title)
                                    .id_salt(("anki-nt", nt.id))
                                    .default_open(n_sel > 0)
                                    .show(ui, |ui| {
                                        for f in &nt.fields {
                                            let mut v = a.settings.field_selected(nt, f);
                                            if ui.checkbox(&mut v, f).changed() {
                                                a.settings.set_field(nt, f, v);
                                                a.settings.enabled = true;
                                                changed = true;
                                            }
                                        }
                                    });
                            }
                        });
                });
                });
            });
        if reopen {
            if let Err(e) = self.anki.settings.save() {
                self.anki.error = Some(e);
            }
            self.anki_open(ctx);
        } else if changed {
            self.anki_changed(ctx);
        }
    }

    fn poll_suggestions(&mut self, ctx: &egui::Context) {
        let Some(rx) = &self.suggest_rx else { return };
        match rx.try_recv() {
            Ok(v) => {
                self.selected = v
                    .iter()
                    .filter(|c| c.recommended)
                    .map(|c| c.word.clone())
                    .collect();
                self.suggestions = Some(v);
                self.suggest_rx = None;
                // The recommended ones are left out of the difficulty.
                self.refresh_anki_coverage(ctx);
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(100))
            }
            Err(_) => self.suggest_rx = None,
        }
    }

    /// Add the selected suggestions to the forced words and re-segment.
    fn apply_selected(&mut self, ctx: &egui::Context) {
        let korean = self
            .report
            .as_ref()
            .is_some_and(|r| r.segmenter.is_korean());
        let mut words = self.names_for(korean).to_vec();
        let have: HashSet<String> = words.iter().cloned().collect();
        let mut new: Vec<String> = self
            .selected
            .iter()
            .filter(|w| !have.contains(*w))
            .cloned()
            .collect();
        new.sort();
        words.extend(new);
        self.set_names_for(words, korean, ctx);
    }

    fn names_for(&self, korean: bool) -> &[String] {
        if korean {
            &self.known.settings.korean.names
        } else {
            &self.user_words
        }
    }

    fn set_names_for(&mut self, words: Vec<String>, korean: bool, ctx: &egui::Context) {
        if !korean {
            self.set_user_words(words, ctx);
        } else if words != self.known.settings.korean.names {
            if let Some(r) = &mut self.reader
                && r.is_korean()
            {
                r.set_user_words(&words);
            }
            self.known.settings.korean.names = words;
            self.known_changed(ctx);
            if self.book.as_ref().is_some_and(|b| b.korean) {
                self.rerun(ctx, false);
            }
        }
    }

    /// Replace the forced words, save them, and re-segment the open book.
    fn set_user_words(&mut self, words: Vec<String>, ctx: &egui::Context) {
        if words == self.user_words {
            return;
        }
        self.user_words = words;
        self.forced_set = Arc::new(self.user_words.iter().cloned().collect());
        self.dict_error = hanstat::save_user_dict(&self.user_words).err();
        // The open book's pages (marks, the popup's words) are cut again too.
        if let Some(r) = &mut self.reader
            && !r.is_korean()
        {
            r.set_user_words(&self.user_words);
        }
        if self.book.as_ref().is_some_and(|b| !b.korean) {
            self.rerun(ctx, false);
        }
    }

    /// Words forced (true) or unforced in the dictionary popup: saved, and
    /// the book analysed again.
    fn apply_forced_toggles(&mut self, ctx: &egui::Context) {
        let toggles = self.app_dict.take_forced_toggles();
        if toggles.is_empty() {
            return;
        }
        ctx.request_repaint();
        for korean in [false, true] {
            let mut words = self.names_for(korean).to_vec();
            for (w, on, _) in toggles.iter().filter(|(_, _, lang)| *lang == korean) {
                words.retain(|x| x != w);
                if *on {
                    words.push(w.clone());
                }
            }
            self.set_names_for(words, korean, ctx);
        }
    }

    fn apply_popup_known_toggles(&mut self, ctx: &egui::Context) {
        let toggles = self.app_dict.take_known_toggles();
        if toggles.is_empty() {
            return;
        }
        ctx.request_repaint();
        let fold = self.anki.settings.match_across_scripts;
        self.edit_known(ctx, |k| {
            let mut changed = false;
            for (word, on, korean) in toggles {
                changed |= if korean {
                    k.mark_korean(&word, on)
                } else {
                    k.set_known_by_hand(&word, on, fold)
                };
            }
            changed
        });
    }

    /// Words typed in the "Force a word" box: separated by spaces, commas or
    /// 、, each needing at least one non-punctuation character.
    fn parse_force_input(s: &str) -> Vec<String> {
        s.split(|c: char| c.is_whitespace() || matches!(c, ',' | '，' | '、' | ';' | '；'))
            .map(str::trim)
            .filter(|w| w.chars().any(char::is_alphanumeric))
            .map(str::to_owned)
            .collect()
    }

    /// Edit the dictionary shared by all analyses.
    fn forced_words_ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, korean: bool) {
        let busy = self.job.is_some();
        let mut words = self.names_for(korean).to_vec();
        ui.horizontal_wrapped(|ui| {
            ui.label("Add a name:");
            let r = ui.add(
                egui::TextEdit::singleline(&mut self.force_input)
                    .hint_text(if korean { "민지" } else { "蒋舸" })
                    .desired_width(160.0),
            );
            let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let new = Self::parse_force_input(&self.force_input);
            let add = ui
                .add_enabled(!busy && !new.is_empty(), egui::Button::new("Add"))
                .on_hover_text("Count each as one word, a name, in every book. Separate names with spaces or commas.")
                .on_disabled_hover_text(if busy { "Wait for the current analysis to finish" } else { "Type a name to add" })
                .clicked();
            if (add || enter) && !busy && !new.is_empty() {
                for w in new {
                    if !words.contains(&w) {
                        words.push(w);
                    }
                }
                self.force_input.clear();
                if enter {
                    r.request_focus();
                }
            }
            if !words.is_empty() {
                let remove = ui.add_enabled(!busy, egui::Button::new("Remove all"))
                    .on_hover_text("Remove every name you added");
                if palette::confirm_action(&remove, "Remove all your names?", "Remove all") {
                    words.clear();
                }
            }
        });
        if !self.names_for(korean).is_empty() {
            ui.horizontal_wrapped(|ui| {
                let n = self.names_for(korean).len();
                ui.label(format!("Names & terms ({n}):"));
                for w in self.names_for(korean) {
                    let b = egui::Button::new(icons::rich(ui, format!("{w} {X}"))).small();
                    if ui
                        .add_enabled(!busy, b)
                        .on_hover_text("Remove this name")
                        .clicked()
                    {
                        words.retain(|x| x != w);
                    }
                }
            });
        }
        if let Some(e) = &self.dict_error {
            ui.colored_label(palette::error(), e);
        }
        self.set_names_for(words, korean, ctx);
    }

    fn names_page(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let korean = self.vocabulary_korean();
        ui.heading(if korean {
            "Korean names & terms"
        } else {
            "Chinese names & terms"
        });
        if !self.names_for(korean).is_empty()
            && ui.button("Export dictionary (TXT)…").clicked()
            && let Some(message) = save(
                if korean {
                    "korean-dictionary.txt"
                } else {
                    "dictionary.txt"
                },
                "txt",
                self.names_for(korean).join("\n") + "\n",
            )
        {
            self.toast = Some((message, ui.input(|i| i.time) + 3.0));
        }
        ui.label(if korean {
            "Saved names count as one word and are excluded from difficulty in Korean books. Kiwi proposes proper names in the open book's Name suggestions tab."
        } else {
                    "Each name always counts as one word and is left out of the difficulty, in every book. \
                     Add the names and terms 夜读 cuts apart or glues to the next word (蒋舸没, 蒋舸问). \
                     The Name suggestions tab suggests them for the open book. Saved between runs."
        });
        ui.add_space(4.0);
        self.forced_words_ui(ui, ctx, korean);
    }

    /// Status-bar part of the updater: download progress, then a restart button.
    fn update_status(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        match self.updater.phase() {
            UpdatePhase::Downloading { tag, done, total } => {
                ui.separator();
                palette::spinner(ui);
                ui.label(format!(
                    "Downloading 夜读 {tag} ({:.0} of {:.0} MB)",
                    done as f64 / 1e6,
                    total as f64 / 1e6
                ));
                ui.add(
                    egui::ProgressBar::new(done as f32 / total.max(1) as f32)
                        .desired_width(160.0)
                        .show_percentage(),
                );
            }
            UpdatePhase::Available(rel) => {
                ui.separator();
                if ui
                    .button(icons::rich(ui, format!("{DOWNLOAD} Update to {}", rel.tag)))
                    .on_hover_text(notes_preview(&rel))
                    .clicked()
                {
                    self.updater.install(ctx, rel);
                }
            }
            UpdatePhase::Installed(rel) => {
                ui.separator();
                let label = icons::rich(
                    ui,
                    RichText::new(format!("{ARROW_CLOCKWISE} Restart to use {}", rel.tag))
                        .color(palette::good()),
                );
                let hover = format!(
                    "夜读 {} is installed and starts next time. Restart now to use it; the open file is reopened.\n\n{}",
                    rel.tag,
                    notes_preview(&rel)
                );
                if ui.button(label).on_hover_text(hover).clicked() {
                    self.restart(ctx);
                }
            }
            UpdatePhase::Failed(e) => {
                ui.separator();
                ui.label(icons::rich(
                    ui,
                    RichText::new(format!("{WARNING} Update failed")).color(palette::warn()),
                ))
                .on_hover_text(e);
            }
            UpdatePhase::Idle | UpdatePhase::Checking | UpdatePhase::UpToDate => {}
        }
    }

    fn about_page(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.heading(format!("夜读 {}", update::version_string()));
        ui.label("Licensed under MIT or Apache 2.0");
        if let Some(reason) = &self.updater.disabled {
            ui.label(RichText::new(reason).weak());
        } else {
            if ui
                        .checkbox(
                            &mut self.updater.settings.auto_update,
                            "Install updates automatically",
                        )
                        .on_hover_text("Check GitHub for a new release at startup and install it in the background. It runs after a restart.")
                        .changed()
                        && let Err(e) = self.updater.settings.save()
                    {
                        self.set_error("settings", e);
                    }
            let busy = self.updater.busy();
            if ui
                .add_enabled(!busy, egui::Button::new("Check for updates now"))
                .clicked()
            {
                self.updater.check(ctx, self.updater.settings.auto_update);
            }
            match self.updater.phase() {
                UpdatePhase::Idle => {}
                UpdatePhase::Checking => {
                    ui.horizontal(|ui| {
                        palette::spinner(ui);
                        ui.label("Checking…");
                    });
                }
                UpdatePhase::UpToDate => {
                    ui.label("夜读 is up to date.");
                }
                UpdatePhase::Available(rel) => {
                    ui.label(format!("{} is available.", rel.tag));
                }
                UpdatePhase::Downloading { tag, .. } => {
                    ui.label(format!("Downloading {tag}…"));
                }
                UpdatePhase::Installed(rel) => {
                    ui.label(format!("{} is installed; restart to use it.", rel.tag));
                }
                UpdatePhase::Failed(e) => {
                    ui.colored_label(palette::warn(), e);
                }
            }
        }
        ui.separator();
        if ui
            .button("Changelog")
            .on_hover_text("What changed in every release, newest first.")
            .clicked()
        {
            self.whats_new = Some(whats_new::WhatsNew::all());
        }
        ui.hyperlink_to("Releases on GitHub", update::RELEASES_PAGE);
    }

    /// Whether writing-style ratings are on (and can run here).
    fn style_on(&self) -> bool {
        self.settings.writing_style && style::supported()
    }

    /// Percentage points a book's writing style takes off its share of
    /// running words known for its difficulty, and adds to its target in the
    /// reading path; 0 while ratings are off or the book isn't rated.
    fn style_offset(&self, id: &str) -> f64 {
        if !self.style_on()
            || self
                .history
                .find(id)
                .is_some_and(|e| e.stats.language.is_korean())
        {
            return 0.0;
        }
        self.style.store.get_for(id, false).map_or(0.0, |r| {
            style::target_offset(r.score, self.settings.style_weight)
        })
    }

    /// While ratings are on: start the rater, keep what it rated, and queue
    /// the Chinese books without a rating, the open one first.
    fn style_tick(&mut self, ctx: &egui::Context) {
        if !self.style_on() {
            return;
        }
        let st = &mut self.style;
        let rater = st.rater.get_or_insert_with(|| {
            let c = ctx.clone();
            style::Rater::new(move || c.request_repaint())
        });
        let mut changed = false;
        for o in rater.take() {
            match o {
                style::Outcome::Rated(id, r) => {
                    st.skipped.remove(&id);
                    st.store.insert(id, r);
                    changed = true;
                }
                style::Outcome::Skipped(id, why) => {
                    st.skipped.insert(id, why);
                }
            }
        }
        if changed {
            st.version += 1;
            st.error = st.store.save().err();
        }
        if let (Some(id), Some(r), Some(path)) = (&self.report_id, &self.report, &self.path)
            && st.store.get_for(id, r.segmenter.is_korean()).is_none()
            && st.asked.insert((id.clone(), r.segmenter.is_korean()))
        {
            let title = r
                .title
                .clone()
                .filter(|t| !t.trim().is_empty())
                .unwrap_or_else(|| file_stem(path));
            rater.push(
                style::Job {
                    id: id.clone(),
                    path: path.clone(),
                    title,
                    korean: r.segmenter.is_korean(),
                },
                true,
            );
        }
        for e in self.history.all() {
            let korean = e.stats.language.is_korean();
            if st.store.get_for(&e.id, korean).is_some() || !st.asked.insert((e.id.clone(), korean))
            {
                continue;
            }
            if e.path.is_file() {
                rater.push(
                    style::Job {
                        id: e.id.clone(),
                        path: e.path.clone(),
                        title: e.title.clone(),
                        korean,
                    },
                    false,
                );
            } else {
                st.skipped
                    .insert(e.id.clone(), "The file is no longer where it was.".into());
            }
        }
    }

    /// What the writing-style rater is doing, in the status bar.
    fn style_status(&self, ui: &mut egui::Ui) {
        let Some(r) = self.style.rater.as_ref().filter(|_| self.style_on()) else {
            return;
        };
        match r.phase() {
            style::Phase::Idle => {}
            style::Phase::Downloading { done, total } => {
                ui.separator();
                palette::spinner(ui);
                ui.label(format!(
                    "Downloading the writing-style model ({:.0} of {:.0} MB, first use only)",
                    done as f64 / 1e6,
                    total as f64 / 1e6
                ));
                ui.add(
                    egui::ProgressBar::new(done as f32 / total.max(1) as f32)
                        .desired_width(160.0)
                        .show_percentage(),
                );
            }
            style::Phase::WaitingForMemory(why) => {
                ui.separator();
                ui.label(icons::rich(
                    ui,
                    format!("{HOURGLASS} Writing style waits for free memory"),
                ))
                .on_hover_text(format!(
                    "{why}. The model starts when other programs leave enough; closing some helps."
                ));
            }
            style::Phase::Starting => {
                ui.separator();
                palette::spinner(ui);
                ui.label("Loading the writing-style model…");
            }
            style::Phase::Rating { title, left } => {
                ui.separator();
                palette::spinner(ui);
                ui.label(if left > 0 {
                    format!("Rating the writing style of {title} ({left} more to go)")
                } else {
                    format!("Rating the writing style of {title}")
                });
            }
            style::Phase::Failed(e) => {
                ui.separator();
                ui.label(icons::rich(
                    ui,
                    RichText::new(format!("{WARNING} Writing-style rating failed"))
                        .color(palette::warn()),
                ))
                .on_hover_text(e);
            }
            style::Phase::Paused(why) => {
                ui.separator();
                ui.label(icons::rich(
                    ui,
                    RichText::new(format!("{PAUSE_CIRCLE} Writing-style rating paused"))
                        .color(palette::warn()),
                ))
                .on_hover_text(why);
            }
        }
    }

    /// The Settings window, opened with ⚙ at the right of the toolbar.
    fn settings_window(&mut self, ctx: &egui::Context) {
        let mut open = self.settings_window;
        let max_inner = palette::popup_max_inner(ctx, palette::popup_bounds(ctx));
        palette::popup_window(ctx, "Settings")
            .id(egui::Id::unique("settings-window"))
            .open(&mut open)
            .scroll(false)
            .default_width(930.0_f32.min(max_inner.x))
            .min_width(palette::text_min_width(ctx, 480.0, max_inner.x))
            .default_height((max_inner.y * 0.85).min(680.0))
            .show(ctx, |ui| {
                navigation::category(ui, &mut self.preferences, Preferences::PAGES);
                if self.preferences != Preferences::Shortcuts {
                    self.shortcut_capture = None;
                }
                egui::ScrollArea::both()
                    .auto_shrink(false)
                    .id_salt(self.preferences)
                    .show(ui, |ui| self.preference_page(ui, ctx));
            });
        self.settings_window &= open;
    }

    fn preference_page(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        match self.preferences {
            Preferences::Appearance => self.appearance_preferences(ui, ctx),
            Preferences::Analysis => self.analysis_preferences(ui, ctx),
            Preferences::Reading => self.reading_preferences(ui, ctx),
            Preferences::Path => self.path_preferences(ui),
            Preferences::Dictionary => {
                ui.heading("Popup dictionary");
                ui.label(
                        RichText::new(
                            "Works everywhere in the app and reader: hold the lookup key over any word (or rest the pointer with no key).",
                        )
                        .weak()
                        .small(),
                    );
                self.app_dict.settings_section_ui(ui, self.reader.is_some());
            }
            Preferences::Shortcuts => self.shortcuts_ui(ui),
            Preferences::Storage => self.storage_page(ui),
            Preferences::About => self.about_page(ui, ctx),
            Preferences::Method => {
                ui.heading("How analysis works");
                for line in METHOD {
                    ui.label(format!("• {line}"));
                }
            }
            Preferences::Reader | Preferences::Audio => {
                let audio = self.preferences == Preferences::Audio;
                if let Some(r) = &mut self.reader {
                    r.preferences_ui(ui, audio);
                } else if let Err(err) = self
                    .reader_preferences
                    .get_or_insert_with(|| reader::Preferences::new(ctx))
                    .show(ui, audio)
                {
                    self.set_error("reader", err);
                }
            }
            Preferences::System => self.system_preferences(ui, ctx),
        }
    }

    fn appearance_preferences(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.strong("Appearance");
        ui.horizontal(|ui| {
            ui.label("Theme");
            let mut theme = self.settings.theme;
            for (t, label) in [
                (settings::Theme::System, "System"),
                (settings::Theme::Light, "Light"),
                (settings::Theme::Dark, "Dark"),
            ] {
                ui.selectable_value(&mut theme, t, label);
            }
            if theme != self.settings.theme {
                self.set_theme(ctx, theme);
            }
        });
        ui.horizontal(|ui| {
            ui.label("UI font size");
            let now = self.settings.text_scale();
            let mut percent = (self.ui_text_draft.unwrap_or(now) * 100.0).round();
            let (lo, hi) = (*settings::UI_TEXT.start(), *settings::UI_TEXT.end());
            // Applied on release: the slider would move under the pointer.
            let slider = egui::Slider::new(&mut percent, lo * 100.0..=hi * 100.0)
                .step_by(5.0)
                .fixed_decimals(0)
                .suffix("%")
                .update_while_editing(false);
            let mut changed = ui.add(slider).changed();
            if ui
                .add_enabled(percent != 100.0, egui::Button::new("Reset"))
                .clicked()
            {
                percent = 100.0;
                changed = true;
            }
            if changed {
                self.ui_text_draft = Some(percent / 100.0);
                ui.ctx().request_repaint();
            }
        });
        ui.label(
            RichText::new(
                "Text only: icons, covers and pictures keep their size. \
                     Book text in the reader has its own size, under Aa.",
            )
            .weak()
            .small(),
        );
        ui.separator();
        ui.collapsing("Mascot", |ui| {
            ui.horizontal(|ui| {
                let mut changed = ui
                    .checkbox(&mut self.settings.mascot, "Show the mascot")
                    .on_hover_text("Click for some encouragement; drag where you like")
                    .changed();
                if changed && !self.settings.mascot {
                    self.mascot.hush();
                }
                if ui
                    .add_enabled(
                        self.settings.mascot && self.settings.mascot_pos.is_some(),
                        egui::Button::new("Back to the corner"),
                    )
                    .clicked()
                {
                    self.settings.mascot_pos = None;
                    changed = true;
                }
                if ui
                    .button("Custom lines")
                    .on_hover_text("Lines of your own, said by an Azure or local voice, for the mascots you choose")
                    .clicked()
                {
                    self.mascot_lines.open(self.settings.mascot_design);
                }
                if changed && let Err(e) = self.settings.save() {
                    self.set_error("settings", e);
                }
            });
            ui.add_enabled_ui(self.settings.mascot, |ui| {
                let mut design = self.settings.mascot_design;
                if self.mascot.picker(ui, &mut design) {
                    self.settings.mascot_design = design;
                    self.mascot.hush();
                    if let Err(e) = self.settings.save() {
                        self.set_error("settings", e);
                    }
                    ui.ctx().request_repaint();
                }
            });
            ui.add_enabled_ui(self.settings.mascot, |ui| {
                ui.horizontal(|ui| {
                    let mut save = ui
                        .checkbox(&mut self.settings.mascot_shuffle, "Switch at random")
                        .on_hover_text("Shows another of the mascots now and then, picked at random from all of them")
                        .changed();
                    ui.add_enabled_ui(self.settings.mascot_shuffle, |ui| {
                        let every = self.settings.mascot_shuffle_every;
                        let mut step = settings::shuffle_step(every);
                        ui.spacing_mut().slider_width = 220.0;
                        let r = ui
                            .add(
                                egui::Slider::new(&mut step, 0..=settings::SHUFFLE_STEPS - 1)
                                    .show_value(false),
                            )
                            .on_hover_text("How often: from only when the app starts (left) to every minute (right)");
                        if r.changed() {
                            self.settings.mascot_shuffle_every = settings::shuffle_minutes(step);
                            save = true;
                        }
                        ui.label(match self.settings.mascot_shuffle_every {
                            0 => "Only on app start".to_owned(),
                            1 => "Every minute".to_owned(),
                            m if m % 60 == 0 && m >= 120 => format!("Every {} hours", m / 60),
                            m => format!("Every {m} minutes"),
                        });
                    });
                    if save {
                        self.settings_unsaved = true;
                        ui.ctx().request_repaint();
                    }
                });
            });
            if ui
                .add_enabled(
                    self.settings.mascot,
                    egui::Checkbox::new(&mut self.settings.mascot_in_reader, "Keep in the reader too"),
                )
                .on_hover_text("Otherwise the mascot only comes out there to celebrate when today's reading goal is met")
                .changed()
                && let Err(e) = self.settings.save()
            {
                self.set_error("settings", e);
            }
            ui.add_enabled_ui(self.settings.mascot, |ui| {
                ui.horizontal(|ui| {
                    ui.label("Night starts at");
                    let mut start = self.settings.night_start();
                    let edit = egui::DragValue::new(&mut start)
                        .range(0..=settings::DAY_MINUTES - 1)
                        .speed(1.0)
                        .update_while_editing(false)
                        .custom_formatter(|m, _| mascot::clock_text(m))
                        .custom_parser(mascot::parse_clock);
                    if ui
                        .add(edit)
                        .on_hover_text("Night mode (reading by fireflies) starts at this time. Drag, or click to type.")
                        .changed()
                    {
                        self.settings.mascot_night = start;
                        self.settings_unsaved = true;
                        ui.ctx().request_repaint();
                    }
                    ui.add_space(12.0);
                    ui.label("Night ends at");
                    let mut end = self.settings.night_end();
                    let end_edit = egui::DragValue::new(&mut end)
                        .range(0..=settings::DAY_MINUTES - 1)
                        .speed(1.0)
                        .update_while_editing(false)
                        .custom_formatter(|m, _| mascot::clock_text(m))
                        .custom_parser(mascot::parse_clock);
                    if ui
                        .add(end_edit)
                        .on_hover_text("Night mode ends at this time. Drag, or click to type.")
                        .changed()
                    {
                        self.settings.mascot_night_end = end;
                        self.settings_unsaved = true;
                        ui.ctx().request_repaint();
                    }
                });
            });
            });
    }

    fn analysis_preferences(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.horizontal_wrapped(|ui| {
            ui.label("Default segmenter for new analyses");
            egui::ComboBox::from_id_salt("default-segmenter")
                .selected_text(self.default_segmenter.label())
                .show_ui(ui, |ui| {
                    for k in SegmenterKind::ALL {
                        ui.selectable_value(&mut self.default_segmenter, k, k.label())
                            .on_hover_text(k.description());
                    }
                });
        });
        ui.separator();
        ui.strong("Counting rules");
        if ui
            .checkbox(
                &mut self.settings.skip_hapax,
                "Leave out words that occur only once",
            )
            .changed()
        {
            if let Err(e) = self.settings.save() {
                self.set_error("settings", e);
            }
            // The open book now; the reading path and Library statistics
            // rebuild on their own (their key has the setting), and the
            // other books' rows are updated in the background.
            self.refresh_anki_coverage(ctx);
        }
        ui.label(
                RichText::new(
                    "This applies to known and unknown word counts, difficulty, Reading path and Library vocabulary statistics. \
                     A book's total and unique word counts and its Overview coverage table include every word.",
                )
                .weak()
                .small(),
            );
        ui.add_space(6.0);
        let llm_seg_supported = hanstat::seg_llm::supported();
        let mut llm_seg = self.settings.llm_segmentation;
        ui.add_enabled(
                llm_seg_supported,
                egui::Checkbox::new(&mut llm_seg, "Refine word segmentation with a local AI model"),
            )
            .on_disabled_hover_text(
                "llama.cpp, which runs the model, has no build for this platform (only Windows x64, macOS on Apple silicon and Linux x86-64).",
            );
        if llm_seg != self.settings.llm_segmentation {
            self.settings.llm_segmentation = llm_seg;
            if let Err(e) = self.settings.save() {
                self.set_error("settings", e);
            }
            self.rerun(ctx, false);
        }
        let now_seg = ui.input(|i| i.time);
        let seg_dl_id = egui::Id::unique("settings_seg_llm_dl_size");
        let seg_dl = match ui.ctx().data(|d| d.get_temp::<(f64, u64)>(seg_dl_id)) {
            Some((t, v)) if now_seg - t < 2.0 => v,
            _ => {
                let v = hanstat::seg_llm::download_size();
                ui.ctx()
                    .data_mut(|d| d.insert_temp(seg_dl_id, (now_seg, v)));
                v
            }
        };
        let seg_note = if seg_dl > 0 {
            format!(
                "Confirms book-specific names before segmenting and splits leftover non-dictionary fragments or glued phrases afterwards; results are cached per book. \
                     First use downloads llama.cpp and Qwen3.5-4B ({:.1} GB, shared with Writing style). Runs on your GPU if available (~5–15 seconds per book), otherwise slower on CPU.",
                seg_dl as f64 / 1e9
            )
        } else {
            "Confirms book-specific names before segmenting and splits leftover non-dictionary fragments or glued phrases afterwards; results are cached per book. \
                 Uses the same local Qwen3.5-4B model as Writing style (already downloaded; ~5–15 seconds per book on GPU)."
                    .to_owned()
        };
        ui.label(RichText::new(seg_note).weak().small());
        self.style_preferences(ui);
    }

    fn reading_preferences(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        self.goal_settings(ui, ctx);
        ui.separator();
        ui.strong("Reading speed");
        let measured = reading_stats::measured_now();
        let ko_measured = reading_stats::measured_now_of(true);
        egui::Grid::new("speeds")
            .num_columns(2)
            .spacing([12.0, 4.0])
            .show(ui, |ui| {
                let s = &mut self.settings;
                let mut changed = speed_row(
                    ui,
                    "Chinese",
                    "chars",
                    "Chinese characters",
                    &mut s.cpm,
                    &mut s.cpm_by_hand,
                    measured,
                );
                changed |= speed_row(
                    ui,
                    "Korean",
                    "syllables",
                    "Hangul syllables",
                    &mut s.ko_cpm,
                    &mut s.ko_cpm_by_hand,
                    ko_measured,
                );
                if changed {
                    self.settings_unsaved = true;
                }
            });
        ui.label(
                RichText::new(
                    "For the reading times in the Library and on each book's Overview, where a book's speed can be changed on its own to try another, and for the time left in the reader.",
                )
                .weak()
                .small(),
            );
        ui.separator();
        ui.strong("Reading stats");
        let mut listening = reading_stats::with(|s| s.settings.goal_listening);
        if ui
            .checkbox(
                &mut listening,
                "Count listening (read aloud) as reading time",
            )
            .changed()
        {
            reading_stats::update_meta(|s| s.settings.goal_listening = listening);
            if let Err(e) = reading_stats::save() {
                self.set_error("reading stats", e);
            }
        }
        ui.label(
                RichText::new(
                    "Time and characters while read aloud plays count toward the daily goal and its streak, \
                     in the reader, on Home and in Reading activity. Reading speed leaves them out either way.",
                )
                .weak()
                .small(),
            );
        ui.separator();
        ui.strong("Data management");
        let any = reading_stats::with(|s| !s.books.is_empty());
        if ui
            .add_enabled(
                any && self.reader.is_none(),
                egui::Button::new("Reset all reading stats…"),
            )
            .on_hover_text("Every book's reading time, characters, days and sessions")
            .on_disabled_hover_text(if self.reader.is_some() {
                "Close the reader before resetting reading history."
            } else {
                "No reading history yet."
            })
            .clicked()
        {
            self.reset_stats = true;
        }
    }

    fn path_preferences(&mut self, ui: &mut egui::Ui) {
        self.learning_defaults(ui);
        if !self.settings.duchinese.enabled {
            return;
        }
        ui.separator();
        ui.strong("Reading path");
        ui.horizontal_wrapped(|ui| {
            ui.label("Exclude DuChinese content");
            let out = &mut self.plan.settings.duchinese_out;
            let mut changed = false;
            for (v, label, hover) in [
                (
                    plan::DuChineseOut::Nothing,
                    "Nothing",
                    "Every DuChinese import is on the path",
                ),
                (
                    plan::DuChineseOut::Articles,
                    "Articles",
                    "Single articles stay off the path; stories and courses are on it",
                ),
                (
                    plan::DuChineseOut::All,
                    "Everything",
                    "No DuChinese import is on the path",
                ),
            ] {
                changed |= ui.radio_value(out, v, label).on_hover_text(hover).changed();
            }
            if changed && let Err(e) = self.plan.settings.save() {
                self.plan.error = Some(e);
            }
        });
        ui.label(
                RichText::new(
                    "Excluded books stay in the Library and its statistics. You can still read them and mark them as read.",
                )
                .weak()
                .small(),
            );
    }

    fn style_preferences(&mut self, ui: &mut egui::Ui) {
        ui.separator();
        ui.strong("Writing style analysis");
        let supported = style::supported();
        let mut on = self.settings.writing_style;
        ui.add_enabled(
                supported,
                egui::Checkbox::new(&mut on, "Rate writing style with a local AI model"),
            )
            .on_disabled_hover_text(
                "llama.cpp, which runs the model, has no build for this platform (only Windows x64, macOS on Apple silicon and Linux x86-64).",
            );
        if on != self.settings.writing_style {
            self.settings.writing_style = on;
            if let Err(e) = self.settings.save() {
                self.set_error("settings", e);
            }
            if !on {
                self.style.stop();
            }
        }
        ui.label(
                RichText::new(
                    "Rates how hard a book's prose is to read when you know its words \
                     (sentence structure, written and classical register, rhetoric and description, what you must infer) \
                     from four samples, shown as a percentage of the rated books in your Library (50% is their median) and a word: plain, typical, literary or very literary. \
                     It counts toward each book's difficulty, with the words you know, and toward the reading path.",
                )
                .weak()
                .small(),
            );
        let now_t = ui.input(|i| i.time);
        let dl_id = egui::Id::unique("settings_style_dl_size");
        let dl = match ui.ctx().data(|d| d.get_temp::<(f64, u64)>(dl_id)) {
            Some((t, v)) if now_t - t < 2.0 => v,
            _ => {
                let v = style::download_size();
                ui.ctx().data_mut(|d| d.insert_temp(dl_id, (now_t, v)));
                v
            }
        };
        if dl > 0 {
            ui.label(
                    RichText::new(format!(
                        "First use downloads llama.cpp and the Qwen3.5-4B model ({:.1} GB). They run on this computer, \
                         on the GPU if it has one (about 5 seconds a book with 4 GB or more of graphics memory; \
                         less memory puts part of the model on the CPU, which is slower), otherwise on the CPU (much longer). \
                         While rating they need about 4.5 GB of free memory; the books never leave the computer.",
                        dl as f64 / 1e9
                    ))
                    .weak()
                    .small(),
                );
        }
        // Only with Writing style on; the System section below shows either way.
        if self.style_on() {
            let hover = format!(
                "Weight sets how much writing style affects difficulty and your reading path. For each point above the typical \
                     style rating ({:.2}), subtract this many percentage points from vocabulary coverage. For easier prose, add them. \
                     Set the weight to 0 to show the rating without adjusting difficulty. The default ({}) is an estimate. \
                     See {INFO} on the Difficulty tile for the rating, from 1 (plain) to 9 (almost classical Chinese).",
                style::TYPICAL,
                style::DEFAULT_WEIGHT
            );
            ui.horizontal_wrapped(|ui| {
                ui.label("Weight")
                    .on_hover_text(icons::rich(ui, hover.as_str()));
                let mut weight = self
                    .style_weight_draft
                    .unwrap_or(self.settings.style_weight);
                if ui
                    .add(
                        egui::DragValue::new(&mut weight)
                            .range(0.0..=10.0)
                            .speed(0.05)
                            .max_decimals(1)
                            .suffix(" % known per point of the model's rating"),
                    )
                    .on_hover_text(icons::rich(ui, hover.as_str()))
                    .changed()
                {
                    self.style_weight_draft = Some(weight);
                    ui.ctx().request_repaint();
                }
            });
            ui.separator();
            for (korean, name) in [(false, "Chinese"), (true, "Korean")] {
                let books = self.history.rows(korean);
                let rated = books
                    .iter()
                    .filter(|e| self.style.store.get_for(&e.id, korean).is_some())
                    .count();
                ui.label(format!(
                    "{name} books rated · {} of {}",
                    fmt_int(rated as u64),
                    fmt_int(books.len() as u64)
                ));
            }
            if let Some(place) = self.style.rater.as_ref().and_then(|r| r.placement()) {
                ui.label(RichText::new(format!("The model runs with {place}.")).weak())
                        .on_hover_text(
                            "llama.cpp puts as many of the model's layers on the graphics card as its free memory holds, \
                             keeping 1 GB for 夜读's window and the desktop, and runs the rest on the CPU. \
                             More on the card is faster; the ratings are the same either way.",
                        );
            }
            if let Some(style::Phase::WaitingForMemory(why)) =
                self.style.rater.as_ref().map(|r| r.phase())
            {
                ui.colored_label(
                    palette::warn(),
                    format!("Waiting for free memory: {why}. Closing other programs helps."),
                );
            }
            if let Some(mode) = self
                .style
                .rater
                .as_ref()
                .map(|r| r.mode())
                .filter(|&m| m != style::Mode::Gpu)
            {
                ui.label(
                    RichText::new(format!(
                        "llama.cpp runs {}: it crashed with faster settings on this computer.",
                        mode.describe()
                    ))
                    .weak(),
                )
                .on_hover_text(
                    "Kept until llama.cpp is updated. The log has the crash. \
                         Seen with AMD's Vulkan driver on an RX 7600 XT.",
                );
            }
            let skipped: Vec<String> = self
                .history
                .all()
                .filter_map(|e| {
                    self.style
                        .skipped
                        .get(&e.id)
                        .map(|w| format!("{}: {w}", e.title))
                })
                .collect();
            if !skipped.is_empty() {
                ui.label(
                    RichText::new(format!(
                        "{} could not be rated.",
                        plural(skipped.len() as u64, "book")
                    ))
                    .weak(),
                )
                .on_hover_text(skipped.join("\n"));
            }
            let phase = self.style.rater.as_ref().map(|r| r.phase());
            let failed = matches!(
                phase,
                Some(style::Phase::Failed(_) | style::Phase::Paused(_))
            );
            if let Some(style::Phase::Failed(e) | style::Phase::Paused(e)) = &phase {
                ui.colored_label(palette::warn(), e);
            }
            let unrated = self
                .history
                .all()
                .filter(|e| {
                    self.style
                        .store
                        .get_for(&e.id, e.stats.language.is_korean())
                        .is_none()
                })
                .count();
            // Busy: the books without a rating are already waiting their turn.
            // (Downloading or starting counts too: stopping then would wait for it.)
            let busy =
                !failed
                    && self.style.rater.as_ref().is_some_and(|r| {
                        r.pending() > 0 || !matches!(phase, Some(style::Phase::Idle))
                    });
            let mut again = false;
            ui.horizontal(|ui| {
                again = ui
                    .add_enabled(
                        unrated > 0 && !busy,
                        egui::Button::new(if unrated == 0 {
                            "Rate unrated books".to_owned()
                        } else {
                            format!("Rate {} without a rating", plural(unrated as u64, "book"))
                        }),
                    )
                    .on_hover_text(
                        "Start the rater afresh, with a new log, and try every book in the Library \
                             that has no rating yet, those that failed included.",
                    )
                    .on_disabled_hover_text(if self.history.all().next().is_none() {
                        "Add a book to the Library first."
                    } else if busy {
                        "Still rating: the books without a rating are waiting their turn."
                    } else {
                        "Every book in the Library is rated."
                    })
                    .clicked();
                let log = style::Log::path();
                let log_id = egui::Id::unique("settings_style_log_exists");
                let log_exists = match ui.ctx().data(|d| d.get_temp::<(f64, bool)>(log_id)) {
                    Some((t, v)) if now_t - t < 2.0 => v,
                    _ => {
                        let v = log.is_file();
                        ui.ctx().data_mut(|d| d.insert_temp(log_id, (now_t, v)));
                        v
                    }
                };
                if log_exists
                    && ui
                        .button("Open the log")
                        .on_hover_text(format!(
                            "What the rater did in its last run, and why a book failed: {}",
                            log.display()
                        ))
                        .clicked()
                    && let Err(e) = open_with_system(&log)
                {
                    self.style.error = Some(e);
                }
            });
            if again {
                self.style.stop();
                self.style.error = None;
            }
            if let Some(e) = &self.style.error {
                ui.colored_label(palette::warn(), e);
            }
        }
    }

    fn system_preferences(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let now_t = ui.input(|i| i.time);
        ui.strong("System");
        if ui
            .checkbox(&mut self.settings.duchinese.enabled, "Enable DuChinese")
            .on_hover_text("Browse and import DuChinese books and receive chapter updates")
            .changed()
        {
            if !self.settings.duchinese.enabled {
                self.du_stop();
            }
            if let Err(e) = self.settings.save() {
                self.set_error("settings", e);
            }
            ctx.request_repaint();
        }
        if ui
            .checkbox(&mut self.settings.vsync, "Vertical sync (vsync)")
            .on_hover_text(
                "Pace redraws to the screen refresh rate without tearing. Off, animations \
                     draw as fast as the GPU can, which can make it whine. Applies after a \
                     restart.",
            )
            .changed()
            && let Err(e) = self.settings.save()
        {
            self.set_error("settings", e);
        }
        // The running renderer differs (a fallback always waits for vsync).
        if !self.graphics.backend.is_empty()
            && self.graphics.fallback.is_none()
            && self.settings.vsync != self.graphics.vsync
        {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Applies after a restart.").weak());
                if ui.button("Restart now").clicked() {
                    self.restart(ctx);
                }
            });
        }
        egui::Grid::new("settings_system")
            .num_columns(2)
            .spacing([12.0, 4.0])
            .show(ui, |ui| {
                ui.label(RichText::new("Version").weak());
                ui.label(update::version_string());
                ui.end_row();

                ui.label(RichText::new("System").weak());
                ui.label(startup::system_label());
                ui.end_row();

                if !self.graphics.backend.is_empty() {
                    ui.label(RichText::new("Backend").weak());
                    let text = match &self.graphics.fallback {
                        Some(fb) => format!("{} (fallback: {fb})", self.graphics.backend),
                        None => self.graphics.backend.clone(),
                    };
                    let resp = ui.label(text);
                    if !self.graphics.prior_failures.is_empty() {
                        resp.on_hover_text(format!(
                            "Earlier graphics attempts failed:\n{}",
                            self.graphics.prior_failures.join("\n")
                        ));
                    }
                    ui.end_row();
                }

                if !self.graphics.adapter.is_empty() {
                    ui.label(RichText::new("Graphics").weak());
                    let gpu = if self.graphics.device_type.is_empty() {
                        self.graphics.adapter.clone()
                    } else {
                        format!("{} ({})", self.graphics.adapter, self.graphics.device_type)
                    };
                    ui.label(gpu);
                    ui.end_row();
                }

                if !self.graphics.driver.is_empty() {
                    ui.label(RichText::new("Driver").weak());
                    ui.label(&self.graphics.driver);
                    ui.end_row();
                }
            });
        ui.horizontal(|ui| {
            if ui
                .button("Copy info")
                .on_hover_text("Copy version, system and graphics details for troubleshooting.")
                .clicked()
            {
                ctx.copy_text(self.graphics.summary());
                self.toast = Some(("Copied system info".into(), now_t + 3.0));
            }
            let crash_log = startup::crash_log_path();
            let crash_id = egui::Id::unique("settings_crash_log_exists");
            let crash_exists = match ui.ctx().data(|d| d.get_temp::<(f64, bool)>(crash_id)) {
                Some((t, v)) if now_t - t < 2.0 => v,
                _ => {
                    let v = crash_log.is_file();
                    ui.ctx().data_mut(|d| d.insert_temp(crash_id, (now_t, v)));
                    v
                }
            };
            if crash_exists
                && ui
                    .button("Open crash log")
                    .on_hover_text(crash_log.display().to_string())
                    .clicked()
                && let Err(e) = open_with_system(&crash_log)
            {
                self.set_error("system", e);
            }
        });
    }

    /// Start the (now updated) exe on the same file and tab, then close.
    fn restart(&mut self, ctx: &egui::Context) {
        // The new copy reads the Library and known words: write them first.
        // (A removed book isn't open: `remove_books` closes it.)
        self.finish_removal();
        self.columns.finish_delete();
        self.poll_report(true);
        self.poll_profiles(true);
        hanstat::saver::flush();
        let exe = match update::exe_path() {
            Ok(p) => p,
            Err(e) => {
                self.set_error("restart", e);
                return;
            }
        };
        let mut cmd = std::process::Command::new(exe);
        // Not one that failed to open because it is gone.
        if let Some(p) = self.path.as_ref().filter(|p| p.is_file()) {
            cmd.arg(p);
        }
        cmd.args(["--tab", self.tab.arg()]);
        match cmd.spawn() {
            Ok(_) => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            Err(e) => self.set_error("restart", format!("Cannot start {}: {e}", exe.display())),
        }
    }

    fn poll_job(&mut self, ctx: &egui::Context) {
        let Some(job) = &self.job else { return };
        if let Ok(JobMsg::Done(res)) = job.rx.try_recv() {
            self.job = None;
            match res {
                Ok(l) => {
                    self.report_job = None;
                    let same_book = self.book.as_ref().is_some_and(|b| Arc::ptr_eq(b, &l.book));
                    if !same_book || self.included.len() != l.book.sections.len() {
                        self.included = l
                            .file_id
                            .as_ref()
                            .and_then(|id| {
                                self.history
                                    .find(id)
                                    .and_then(|e| e.sections_for(l.book.sections.len()))
                            })
                            .unwrap_or(&l.included)
                            .to_vec();
                    }
                    if !same_book {
                        self.cpm = None;
                    }
                    self.book_input = l.input;
                    self.book = Some(l.book);
                    self.prep = Some(l.prep);
                    // The old report is not this book's.
                    self.report = None;
                    self.report_id = None;
                    self.book_id = l.file_id;
                    self.path = Some(l.path);
                    match l.copy_error {
                        Some(e) => self.set_error("copy", e),
                        None => self.clear_error("copy"),
                    }
                    if let Some(new_id) = self.book_id.clone()
                        && !l.replace.is_empty()
                    {
                        self.replace_library_books(&l.replace, &new_id, ctx);
                    }
                    self.history_touch = true;
                    if self.included == l.included
                        && l.built.report.chars_folded
                            == (self.fold_chars() && !l.built.report.segmenter.is_korean())
                    {
                        self.publish_report(l.built, ctx);
                    } else {
                        self.rebuild_report(ctx);
                    }
                    // Anki sentences must be segmented like this book.
                    if self.anki.col.is_some()
                        && (self.anki.built_with.as_ref() != Some(&self.anki_seg_config())
                            || self.anki.korean.is_none()
                                && self
                                    .prep
                                    .as_ref()
                                    .is_some_and(|p| p.segmenter_kind.is_korean()))
                    {
                        self.anki_rebuild(ctx);
                    }
                }
                // Replaced by another analysis: nothing to show.
                Err(e) if e == analyze::CANCELLED => {}
                Err(e) => self.set_error("open", e),
            }
        }
    }
}

impl eframe::App for App {
    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        eframe::set_value(
            storage,
            UI_KEY,
            &UiState {
                tab: self.tab,
                default_segmenter: self.default_segmenter.label().into(),
                history_tab: self.history_tab,
                history_sort: self.history_sort,
                library_hide_read: false,
                char_sort: self.char_sort,
                word_sort: self.word_sort,
                section_sort: self.section_sort,
                suggest_sort: self.suggest_sort,
                window_size: self.window_size.map(<[f32; 2]>::from),
                window_maximized: self.window_maximized,
            },
        );
    }

    fn on_exit(&mut self) {
        if let Some(r) = &mut self.reader {
            r.end_stats();
            r.save();
        }
        self.finish_removal();
        self.columns.finish_delete();
        self.poll_report(true);
        self.poll_profiles(true);
        hanstat::saver::flush();
        reading_stats::flush();
        hanstat::llm::shutdown();
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.frame_pacer.pace(&ctx, frame);
        window_frame::resize_edges(&ctx);
        match ctx.cumulative_frame_nr() {
            0 => ctx.request_repaint(),
            1 => self.app_dict.ensure_init(&ctx),
            _ => {}
        }
        palette::set_dark(ui.visuals().dark_mode);
        let now = ctx.input(|i| i.time);
        if !ctx.input(|i| i.pointer.any_down()) {
            if let Some(weight) = self.style_weight_draft.take() {
                self.settings.style_weight = weight;
                self.settings_unsaved = true;
            }
            if self.reader.is_none()
                && let Some(scale) = self.ui_text_draft.take()
                && scale != self.settings.ui_text
            {
                self.settings.ui_text = scale;
                self.settings_unsaved = true;
                reader::fonts::set_text_scale(&ctx, self.settings.text_scale());
            }
            if std::mem::take(&mut self.plan.settings_dragged)
                && let Err(e) = self.plan.settings.save()
            {
                self.plan.error = Some(e);
            }
        }
        self.poll_job(&ctx);
        self.poll_report(false);
        self.poll_profiles(false);
        self.poll_suggestions(&ctx);
        self.start_discovery(&ctx);
        self.poll_anki(&ctx);
        self.poll_plan(&ctx);
        self.poll_across(&ctx);
        self.poll_stats(&ctx);
        self.poll_image(&ctx);
        self.covers.poll(&ctx);
        // Counted only while shown: it reads every book's word data.
        if self.show_history && self.history_tab == HistTab::Stats {
            self.refresh_stats(&ctx);
        }
        self.poll_batch(&ctx);
        self.poll_pending_open(&ctx);
        self.poll_book_transfer(&ctx);
        self.poll_moves(&ctx);
        // Each EPUB's series metadata, read once ([`book_series`]), only when
        // the library list changes (and not while the reader fills the window).
        if self.reader.is_none() {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            for e in self.history.all() {
                if e.stats.format == "EPUB" {
                    e.id.hash(&mut h);
                }
            }
            let key = h.finish();
            let id = egui::Id::unique("book_series_want_key");
            if ctx.data(|d| d.get_temp::<u64>(id)) != Some(key) {
                ctx.data_mut(|d| d.insert_temp(id, key));
                book_series::want(
                    self.history
                        .all()
                        .filter(|e| e.stats.format == "EPUB")
                        .map(|e| (e.id.as_str(), e.path.as_path())),
                    &ctx,
                );
            }
        }
        self.auto_refresh(&ctx);
        if self.show_history {
            let hist = &self.history;
            self.exists.refresh(
                || {
                    hist.all()
                        .flat_map(|e| [e.path.clone(), hist.profile(&e.id)])
                        .collect()
                },
                now,
                &ctx,
            );
        }
        if let Some(r) = &self.removed {
            if now >= r.until {
                self.finish_removal();
            } else {
                ctx.request_repaint_after(std::time::Duration::from_secs_f64(r.until - now));
            }
        }
        self.columns.tick(now, &ctx);
        if let Some(e) = self.columns.error.take() {
            self.set_error("columns", e);
        }
        if let Some(e) = hanstat::saver::take_error() {
            self.set_error("save", e);
        }
        let set_aside = hanstat::saver::take_notices();
        if !set_aside.is_empty() {
            self.set_error("unreadable", set_aside.join("\n"));
        }
        self.place_window(&ctx, now);
        if self.settings_unsaved && !ctx.input(|i| i.pointer.any_down()) {
            self.settings_unsaved = false;
            if let Err(e) = self.settings.save() {
                self.set_error("settings", e);
            }
        }
        self.style_tick(&ctx);
        self.du_tick(&ctx);
        self.poll_duru(&ctx);
        self.poll_slow_chinese(&ctx);

        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .filter(|p| !p.as_os_str().is_empty())
                .collect()
        });
        if self.reader.is_none() && self.audiobook.is_none() && !dropped.is_empty() {
            let (zips, books): (Vec<_>, Vec<_>) = dropped
                .into_iter()
                .partition(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip")));
            if !zips.is_empty() {
                self.app_dict.import(&ctx, zips);
                self.preferences = Preferences::Dictionary;
                self.settings_window = true;
            }
            if !books.is_empty() {
                self.open_files(books, &ctx);
            }
        }
        // The reader fills the window while a book is open in it.
        let (cpm, by_hand) = match &self.reader {
            Some(r) if r.is_korean() => (self.ko_cpm(), self.settings.ko_cpm_by_hand),
            _ => (self.cpm(), self.settings.cpm_by_hand),
        };
        let notice = self
            .reader
            .as_ref()
            .and_then(|r| self.du_reader_notice(r.book_id(), r.on_last_chapter()));
        if self.known.marked_set.len() != self.known.settings.marked.len() {
            self.known.marked_set = Arc::new(self.known.settings.marked.iter().cloned().collect());
        }
        self.app_dict.set_known(
            false,
            self.known.merged.clone(),
            self.known.marked_set.clone(),
        );
        self.app_dict.set_known(
            true,
            self.known.korean_merged.clone(),
            self.known.korean_marked.clone(),
        );
        self.app_dict.set_forced(false, self.forced_set.clone());
        self.app_dict
            .set_forced(true, self.known.korean_names.clone());
        self.popup_word_info(&ctx);
        if self.reader.is_some() && self.shortcut_capture.is_some() {
            // While rebinding a shortcut in Settings over the reader, capture keys
            // before the reader processes them.
            self.capture_shortcut_if_active(&ctx);
        }
        if let Some(r) = &mut self.reader {
            r.cpm = cpm;
            r.cpm_by_hand = by_hand;
            r.notice = notice;
            if r.shortcuts != self.reader_shortcuts {
                r.shortcuts = self.reader_shortcuts.clone();
            }
            let korean = r.is_korean();
            r.set_known(if korean {
                self.known.korean_merged.as_ref()
            } else {
                self.known.merged.as_ref()
            });
            let anki_on = self.anki.settings.enabled;
            let anki_knowledge = if korean {
                &self.anki.korean
            } else {
                &self.anki.knowledge
            };
            r.set_anki(
                anki_knowledge.as_ref().filter(|_| anki_on),
                anki_on && anki_knowledge.is_none() && self.anki.rx.is_some(),
            );
            if r.wants_word_setup() {
                r.set_word_setup(reader::WordSetup {
                    korean,
                    profile: self.history.profile(r.book_id()),
                    user_words: if korean {
                        self.known.settings.korean.names.clone()
                    } else {
                        self.user_words.clone()
                    },
                    known_words: if korean {
                        Vec::new()
                    } else {
                        self.known.settings.segmenter_words()
                    },
                });
            }
            self.reader_preferences = None;
            let open = r.ui(ui, &mut self.app_dict, &mut self.settings_window);
            if let Some(page) = r.requested_preferences.take() {
                self.preferences = page;
                self.settings_window = true;
            }
            if std::mem::take(&mut r.show_activity) {
                self.reading_activity();
            }
            if self.settings_window {
                self.settings_window(&ctx);
            }
            if let Some(w) = &mut self.whats_new
                && !whats_new::window(&ctx, w)
            {
                self.whats_new = None;
            }
            self.app_dict.cards_window(&ctx);
            if let Some(r) = &self.reader {
                r.finish_dict(&ctx, &mut self.app_dict);
            }
            if let Some(id) = self.reader.as_ref().map(|r| r.book_id().to_owned()) {
                self.count_lookups(&id);
            }
            if let Some(err) = self.app_dict.save_if_dirty(&ctx) {
                self.set_error("dictionary", err);
            }
            self.apply_popup_known_toggles(&ctx);
            self.apply_forced_toggles(&ctx);
            let Some(r) = &mut self.reader else { return };
            if r.take_notice_click() {
                self.du_reload(&ctx);
                ctx.request_repaint();
                return;
            }
            if let Some(c) = r.take_goal_cheer()
                && self.settings.mascot
            {
                self.mascot.cheer(c, now);
            }
            let finished = r.take_finished().then(|| r.book_id().to_owned());
            // A Library book read to the end: offer Mark read, unless it is.
            if let Some(id) = finished
                && self.history.all().any(|e| e.id == id)
                && !self.read_dates().contains_key(&id)
            {
                self.open_read_dialog(&id);
            }
            if self.read_dialog.is_some() {
                self.read_window(&ctx);
            }
            if !open {
                if let Some(r) = self.reader.take() {
                    r.close(&ctx);
                }
                self.app_dict.close();
                self.app_dict.clear_du_audio();
                ctx.set_theme(theme_preference(self.settings.theme));
                ctx.request_repaint();
            }
            let reader = mascot::InReader {
                stays: self.settings.mascot_in_reader,
                colors: reader::mascot_colors(&ctx),
                dark: reader::dark_pages(&ctx),
            };
            let said = self.show_mascot(&ctx, ctx.content_rect(), Some(reader));
            // Read aloud waits for him (with a little for the sound device).
            if let (Some(secs), Some(r)) = (said, &mut self.reader) {
                r.pause_for(secs + 0.4);
            }
            return;
        }
        self.app_dict.poll(&ctx);
        let book_title = self
            .book
            .as_ref()
            .and_then(|b| b.title.as_deref())
            .unwrap_or("");
        self.app_dict
            .set_book(if self.on_home() || self.show_history {
                ""
            } else {
                book_title
            });
        self.app_dict.clear_voice();
        if self.audiobook.is_none() {
            self.app_dict.handle_input_outside_reader(
                &ctx,
                self.typing_before || ctx.text_edit_focused(),
                egui::Popup::is_any_open(&ctx),
            );
            self.handle_shortcuts(&ctx);
        }

        self.toolbar(ui);

        let status = egui::Panel::bottom("status").frame(palette::bar(false)).show(ui, |ui| {
            // Toasts and background work share the status bar.
            let row = egui::vec2(ui.available_width(), ui.spacing().interact_size.y);
            ui.allocate_ui_with_layout(row, egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if let Some((m, until)) = &self.toast {
                    if now < *until {
                        ui.label(RichText::new(m).strong());
                        ctx.request_repaint_after(std::time::Duration::from_millis(250));
                    } else {
                        self.toast = None;
                    }
                }
                if let Some(label) = self.transfer.status() {
                    ui.label(label);
                    ui.spinner();
                }
                let mut undo = false;
                if let Some(r) = &self.removed {
                    undo = ui
                        .button(icons::rich(ui, format!("{ARROW_U_UP_LEFT} Undo")))
                        .on_hover_text("Restore this removal to the Library")
                        .clicked();
                    let message = match r.entries.as_slice() {
                        [(_, entry)] => format!("Removed “{}” from the Library.", entry.title),
                        entries => format!("Removed {} books from the Library.", entries.len()),
                    };
                    ui.label(message);
                }
                if undo {
                    self.undo_removal();
                }
                self.columns.undo_ui(ui);
                // The space left of them, in that row (not the panel's height).
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center).with_main_wrap(true), |ui| {
                if self.batch.is_some() {
                    self.batch_status(ui);
                    ui.separator();
                }
                if let Some(m) = &self.moves {
                    palette::spinner(ui);
                    ui.label(format!(
                        "Copying books into the Library: {} of {}",
                        (m.done.load(Ordering::Relaxed) + 1).min(m.total),
                        m.total
                    ))
                    .on_hover_text(
                        "The Library now keeps its own copy of each book, so the files you added them from can be moved or deleted. \
                         Books added before are copied once; the originals are not touched",
                    );
                    ui.separator();
                }
                if let Some(job) = &self.job {
                    palette::spinner(ui);
                    let (d, t) = (
                        job.done.load(Ordering::Relaxed),
                        job.total.load(Ordering::Relaxed),
                    );
                    let stage = job.stage.lock().unwrap().clone();
                    if t > 0 {
                        ui.label(stage);
                        ui.add(
                            egui::ProgressBar::new(d as f32 / t as f32)
                                .desired_width(260.0)
                                .show_percentage(),
                        );
                    } else {
                        ui.label(stage);
                    }
                } else if let Some(p) = &self.path && !self.show_history && !self.on_home() {
                    ui.label(file_name(p)).on_hover_text(p.display().to_string());
                } else if self.history.all().next().is_none() {
                    ui.label("Add books to start reading.");
                }
                if let Some(f) = &self.models {
                    if !f.finished.load(Ordering::Relaxed) {
                        let (d, t) = (
                            f.done.load(Ordering::Relaxed),
                            f.total.load(Ordering::Relaxed),
                        );
                        ui.separator();
                        palette::spinner(ui);
                        ui.label(format!(
                            "Downloading {} ({:.0} of {:.0} MB, first run only)",
                            *f.current.lock().unwrap(),
                            d as f64 / 1e6,
                            t as f64 / 1e6
                        ));
                        ui.add(
                            egui::ProgressBar::new(d as f32 / t.max(1) as f32)
                                .desired_width(160.0)
                                .show_percentage(),
                        );
                    } else {
                        let errors = f.errors.lock().unwrap();
                        if !errors.is_empty() {
                            ui.separator();
                            ui.label(icons::rich(
                                ui,
                                RichText::new(format!("{WARNING} Model download failed; it will be retried when the model is needed"))
                                    .color(palette::warn()),
                            ))
                            .on_hover_text(errors.join("\n\n"));
                        }
                    }
                }
                self.style_status(ui);
                self.update_status(ui, &ctx);
                });
            });
        });

        egui::CentralPanel::default()
            .frame(
                egui::Frame::central_panel(ui.style())
                    .inner_margin(egui::Margin::symmetric(18, 12)),
            )
            .show(ui, |ui| {
                if !self.errors.is_empty() {
                    let mut dismiss = None;
                    for (i, (_, e)) in self.errors.iter().enumerate() {
                        ui.horizontal(|ui| {
                            if ui
                                .small_button(icons::glyph(ui.ctx(), X, false))
                                .on_hover_text("Dismiss")
                                .clicked()
                            {
                                dismiss = Some(i);
                            }
                            ui.label(icons::rich(
                                ui,
                                RichText::new(format!("{WARNING} {e}")).color(palette::error()),
                            ));
                        });
                    }
                    if let Some(i) = dismiss {
                        self.errors.remove(i);
                    }
                    ui.separator();
                }
                if self.show_history {
                    self.history_view(ui, &ctx);
                    return;
                }
                if self.on_home() {
                    self.home_page(ui, &ctx);
                    return;
                }
                if self.report.is_none() {
                    ui.centered_and_justified(|ui| {
                        ui.label(RichText::new("Analysing…").size(22.0).weak());
                    });
                    return;
                }
                let tab_before = self.tab;
                let shortcuts = &self.shortcuts;
                let mut active = self.tab.parent();
                palette::tabs(ui, &mut active, TABS, 15.0, |t, r| {
                    if let Some(k) = shortcuts.text(&ctx, t.action()) {
                        r.on_hover_text(k);
                    }
                });
                if active != tab_before.parent() {
                    self.tab = active;
                }
                // Marking words or importing lists changes how the book is
                // segmented; it's redone on returning to the Overview, not per click.
                if self.tab == Tab::Overview
                    && tab_before != Tab::Overview
                    && self.known_resegment_due()
                {
                    self.rerun(&ctx, false);
                }
                ui.add_space(6.0);
                match self.tab {
                    Tab::Overview => self.overview(ui),
                    Tab::Characters => self.char_table(ui),
                    Tab::Words | Tab::ReadWords => self.word_table(ui),
                    Tab::Sections => self.sections(ui),
                    Tab::Suggestions => self.suggestions_tab(ui, &ctx),
                    Tab::Notes => self.notes(ui),
                }
            });

        if self.known.window {
            self.known_window(&ctx);
        }
        if self.settings_window {
            self.settings_window(&ctx);
        }
        if self.reset_stats {
            self.reset_stats_window(&ctx);
        }
        self.replace_window(&ctx);
        self.read_window(&ctx);
        self.du_windows(&ctx);
        self.duru_window(&ctx);
        self.slow_chinese_window(&ctx);
        if let Some(w) = &mut self.whats_new
            && !whats_new::window(&ctx, w)
        {
            self.whats_new = None;
        }
        if let Some(mut dialog) = self.audiobook.take() {
            match dialog.show(&ctx) {
                reader::AudiobookAction::Keep => self.audiobook = Some(dialog),
                reader::AudiobookAction::Close => {}
                reader::AudiobookAction::Read(reading) => match reading.open(&ctx) {
                    Ok(reader) => self.reader = Some(reader),
                    Err(error) => self.set_error("reader", error),
                },
            }
        }
        let mut home = ctx.content_rect();
        home.max.y = status.response.rect.top();
        self.show_mascot(&ctx, home, None);
        self.app_dict.cards_window(&ctx);
        self.app_dict
            .finish_app_frame(&ctx, self.shortcut_capture.is_none());
        self.apply_popup_known_toggles(&ctx);
        self.apply_forced_toggles(&ctx);
        if let Some(err) = self.app_dict.save_if_dirty(&ctx) {
            self.set_error("dictionary", err);
        }
        // Asked for but not drawn (no filter shown): not kept for later.
        self.focus_filter = false;
        self.typing_before = ctx.text_edit_focused();
    }
}

impl App {
    fn toolbar(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let on_home = self.on_home();
        let toolbar = palette::bar(true);
        egui::Panel::top("toolbar").frame(toolbar).show(ui, |ui| {
            window_frame::title_bar(ui, toolbar.inner_margin.sum() * 0.5);
            palette::compact(ui);
            // Keep navigation stable as the active book and vocabulary change.
            let row = egui::vec2(ui.available_width(), ui.spacing().interact_size.y);
            ui.allocate_ui_with_layout(row, egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if window_frame::custom() {
                    window_frame::buttons(ui, toolbar.inner_margin.sum() * 0.5);
                    ui.separator();
                }
                let mut gear_tip = self
                    .shortcuts
                    .hint(&ctx, Action::Settings, "Settings, popup dictionary, keyboard shortcuts");
                let dict_updates = self.app_dict.updates_count();
                if self.app_dict.working() {
                    gear_tip.push_str("\nDictionaries working…");
                } else if dict_updates > 0 {
                    gear_tip.push_str(&format!(
                        "\n{dict_updates} dictionary update{} available",
                        if dict_updates == 1 { "" } else { "s" }
                    ));
                }
                if ui
                    .selectable_label(self.settings_window, icons::glyph(&ctx, GEAR, false).size(16.0))
                    .on_hover_text(gear_tip)
                    .clicked()
                {
                    self.settings_window = !self.settings_window;
                }
                // The theme a click changes to.
                let (icon, theme, hover) = if palette::dark() {
                    (SUN, settings::Theme::Light, "Switch to light mode")
                } else {
                    (MOON, settings::Theme::Dark, "Switch to dark mode")
                };
                let toggle = ui
                    .selectable_label(false, icons::glyph(&ctx, icon, false).size(16.0))
                    .on_hover_text(hover);
                toggle.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::Role::Button, true, hover)
                });
                if toggle.clicked() {
                    self.set_theme(&ctx, theme);
                }
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center).with_main_wrap(true), |ui| {
                    if ui
                        .selectable_label(on_home, icons::rich(ui, format!("{HOUSE} Home")))
                        .on_hover_text(self.shortcuts.hint(&ctx, Action::Home, "The book you're reading, today's reading and your totals"))
                        .clicked()
                    {
                        self.go_home();
                    }
                    if ui
                        .selectable_label(
                            self.show_history,
                            icons::rich(ui, format!("{BOOKS} Library")),
                        )
                        .on_hover_text(self.shortcuts.hint(&ctx, Action::Library, "Every book analysed before, with its statistics, and a reading path through them"))
                        .clicked()
                    {
                        self.show_history = true;
                    }
                    if ui.add_enabled(self.report.is_some(), egui::Button::selectable(!on_home && !self.show_history, icons::rich(ui, format!("{BOOK_BOOKMARK} Book"))))
                        .on_hover_text(self.book.as_ref().and_then(|b| b.title.as_deref()).or_else(|| self.path.as_deref()?.file_stem()?.to_str()).unwrap_or("Current analysis")).on_disabled_hover_text("Add a book to see its analysis").clicked() {
                        self.home = false;
                        self.show_history = false;
                    }
                    let last = self.last_read(&ctx);
                    let reader_button = ui.add_enabled(last.is_some(), egui::Button::selectable(false, icons::rich(ui, format!("{BOOK_OPEN} Reader"))));
                    if let Some(b) = last {
                        if reader_button
                            .on_hover_text(format!("Go back to {} where you left it", b.title))
                            .clicked()
                        {
                            match reader::Reader::open(&b.path, Some(&b.id), b.traditional, &ctx) {
                                Ok(r) => self.reader = Some(r),
                                Err(e) => self.set_error("reader", e),
                            }
                        }
                    } else {
                        reader_button.on_disabled_hover_text("No Library book read in the reader yet");
                    }
                    ui.separator();
                    ui.menu_button(icons::rich(ui, format!("{FOLDER_OPEN} Add books {CARET_DOWN}")), |ui| {
                        if ui.button("From files…").on_hover_text(self.shortcuts.hint(&ctx, Action::Open, "Add EPUB or TXT files")).clicked() {
                            ui.close();
                            self.open_dialog(&ctx);
                        }
                        if self.settings.duchinese.enabled
                            && ui.add_enabled(self.du_ready(), egui::Button::new("DuChinese…"))
                                .on_disabled_hover_text("Waiting for the previous DuChinese work to stop")
                                .clicked()
                        {
                            ui.close();
                            self.du_open(&ctx);
                        }
                        if ui.button("Slow Chinese…").clicked() {
                            ui.close();
                            self.open_slow_chinese(&ctx);
                        }
                        if ui.add_enabled(!self.transfer.busy(), egui::Button::new("Import audio package…"))
                            .on_hover_text("Import a .hbook package with or without the book").clicked() {
                            ui.close();
                            self.choose_book_import(&ctx);
                        }
                    });
                    ui.menu_button(icons::rich(ui, format!("{LIST_CHECKS} Vocabulary {CARET_DOWN}")), |ui| {
                        for &(page, name) in Vocabulary::PAGES {
                            if ui.button(name).clicked() {
                                self.open_vocabulary(page, &ctx);
                                ui.close();
                            }
                        }
                    });
                    ui.menu_button(icons::rich(ui, format!("Help {CARET_DOWN}")), |ui| {
                        if ui.button("How analysis works").clicked() {
                            self.preferences = Preferences::Method;
                            self.settings_window = true;
                            ui.close();
                        }
                        if ui.button("Keyboard shortcuts").clicked() {
                            self.preferences = Preferences::Shortcuts;
                            self.settings_window = true;
                            ui.close();
                        }
                        if ui.button("About & updates").clicked() {
                            self.preferences = Preferences::About;
                            self.settings_window = true;
                            ui.close();
                        }
                    });
                });
            });
        });
    }

    /// Whether Home is in the central panel: chosen, or no book to show
    /// (none open and none on its way).
    fn on_home(&self) -> bool {
        let opening = self.job.is_some()
            || self.report_job.is_some()
            || self
                .batch
                .as_ref()
                .is_some_and(|b| b.mode == BatchMode::Open);
        !self.show_history && (self.home || self.report.is_none() && !opening)
    }

    /// Use this theme from now on.
    fn set_theme(&mut self, ctx: &egui::Context, theme: settings::Theme) {
        self.settings.theme = theme;
        self.settings_unsaved = true;
        if self.reader.is_none() {
            ctx.set_theme(theme_preference(theme));
        }
        ctx.request_repaint();
    }

    /// The mascot, over everything but newer windows; where he is put is
    /// saved. The seconds of a line he started.
    fn show_mascot(
        &mut self,
        ctx: &egui::Context,
        home: egui::Rect,
        reader: Option<mascot::InReader>,
    ) -> Option<f64> {
        if self.mascot_lines.show(ctx, &mut self.mascot) {
            self.mascot.set_custom(self.mascot_lines.lines().to_vec());
        }
        if !self.settings.mascot {
            return None;
        }
        if self.settings.mascot_shuffle
            && let Some(next) = self.mascot.shuffle(
                ctx,
                self.settings.mascot_design,
                self.settings.mascot_shuffle_every,
            )
        {
            self.settings.mascot_design = next;
            self.settings_unsaved = true;
        }
        let clock = reading_stats::local_secs(reading_stats::now());
        let dusk = f64::from(self.settings.night_start()) * 60.0;
        let dawn = f64::from(self.settings.night_end()) * 60.0;
        let at = self.settings.mascot_pos;
        let shown = self.mascot.show(
            ctx,
            home,
            at,
            reader,
            clock,
            dusk,
            dawn,
            self.settings.mascot_design,
        );
        if shown.moved.is_some() {
            self.settings.mascot_pos = shown.moved;
            self.settings_unsaved = true;
        }
        shown.said
    }

    fn go_home(&mut self) {
        self.home = true;
        self.show_history = false;
    }

    /// At startup, open the window at the size chosen by hand, centred, or
    /// maximised as it was closed; then remember a size or maximised state the
    /// user picks. Its place is not kept: it always opens centred.
    ///
    /// The builder already asked eframe for the saved size and maximised state
    /// ([`window_frame::saved_window`]), so a window opening at a size that
    /// fits is left alone: no size or position is sent unless it is off, lest
    /// it visibly jump just after being shown. What the builder cannot know is
    /// corrected here: a saved size too big for the screen, or one whose
    /// centring would put it over the taskbar. A maximised window that is not
    /// maximised (a saved state the builder missed) is maximised here instead.
    fn place_window(&mut self, ctx: &egui::Context, now: f64) {
        let (inner, outer, monitor, maxed, full) = ctx.input(|i| {
            let v = i.viewport();
            (
                v.inner_rect,
                v.outer_rect,
                v.monitor_size,
                v.maximized == Some(true),
                v.fullscreen == Some(true),
            )
        });
        let (Some(inner), Some(outer), Some(monitor)) = (inner, outer, monitor) else {
            return;
        };
        if !self.window_placed {
            self.window_placed = true;
            self.window_settle_until = now + 1.5;
            // Already maximised: any size or position would fight the system's
            // own maximised placement (and unmaximise it to apply it).
            if !maxed {
                let chrome = (outer.size() - inner.size()).max(egui::Vec2::ZERO);
                // Leave room for the Windows taskbar so an unmaximised window
                // does not open behind it.
                let work = egui::vec2(
                    monitor.x,
                    if cfg!(windows) {
                        (monitor.y - 48.0).max(200.0)
                    } else {
                        monitor.y
                    },
                );
                let fits = (work - chrome).max(egui::vec2(200.0, 200.0));
                let size = self.window_size.unwrap_or(work * 0.75 - chrome).min(fits);
                // Centred on the full monitor, as eframe centred the window
                // when it made it, so a size that fits needs no move (and the
                // taskbar is dealt with next rather than by shifting it up).
                let mut pos = ((monitor - size) * 0.5).max(egui::Vec2::ZERO);
                pos.y = pos.y.min((work.y - size.y - chrome.y).max(0.0));
                if (size - inner.size()).length() > 1.0 {
                    ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(size));
                }
                if (pos - outer.min.to_vec2()).length() > 1.0 {
                    ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(pos.to_pos2()));
                }
                // Restoring it later gives that size, centred.
                if self.window_maximized {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(true));
                }
            }
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(1.6));
            return;
        }
        let size = inner.size();
        if now >= self.window_settle_until {
            self.window_maximized = maxed;
            if !maxed
                && !full
                && let Some(was) = self.last_inner
                && (was - size).length() > 1.0
            {
                self.window_size = Some(size);
            }
        }
        self.last_inner = Some(size);
    }

    /// At startup: open the What's new window if this version is newer than
    /// the one started last, and record this one.
    fn whats_new_at_start(&mut self) {
        let current = update::current_version();
        let recorded = self.updater.settings.last_version.clone();
        let (sections, record) =
            whats_new::at_start(whats_new::CHANGELOG, recorded.as_deref(), current);
        if record {
            self.updater.settings.last_version = Some(update::format_version(current));
            if let Err(e) = self.updater.settings.save() {
                self.set_error("update", e);
            }
        }
        if let Some(since) = recorded.as_deref().and_then(update::parse_version)
            && !sections.is_empty()
        {
            self.whats_new = Some(whats_new::WhatsNew::new(Some(since), sections));
        }
    }

    /// Process active shortcut capture if the user is rebinding a key in Settings.
    /// Returns `true` if capture handled this frame's key events.
    fn capture_shortcut_if_active(&mut self, ctx: &egui::Context) -> bool {
        let Some(target) = self.shortcut_capture else {
            return false;
        };
        if !self.settings_window {
            self.shortcut_capture = None;
            return false;
        }
        let captured = match target {
            ShortcutTarget::App(_) => shortcuts::capture(ctx),
            ShortcutTarget::Reader(_, _) => shortcuts::capture_reader(ctx),
        };
        match captured {
            shortcuts::Captured::Waiting => return true,
            shortcuts::Captured::Cancel => self.shortcut_note = None,
            shortcuts::Captured::Refused(why) => {
                self.shortcut_note = Some(format!("{why} Choose other keys."));
                return true;
            }
            shortcuts::Captured::Keys(k) => {
                match target {
                    ShortcutTarget::App(a) => {
                        self.shortcut_note = self.shortcuts.set(a, Some(k)).map(|b| {
                            format!(
                                "{} was taken from “{}”, which now has none.",
                                shortcuts::display(ctx, k),
                                b.label()
                            )
                        });
                    }
                    ShortcutTarget::Reader(a, slot) => {
                        let taken = match slot {
                            Some(idx) => self.reader_shortcuts.replace(a, idx, k),
                            None => self.reader_shortcuts.add(a, k),
                        };
                        self.shortcut_note = taken.map(|b| {
                            format!(
                                "{} was taken from “{}”.",
                                shortcuts::display(ctx, k),
                                b.label()
                            )
                        });
                    }
                }
                self.save_shortcuts();
            }
        }
        self.shortcut_capture = None;
        true
    }

    /// Keyboard shortcuts pressed this frame, before anything is drawn; or,
    /// while new keys are being chosen in the Settings window, those keys.
    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        let open: Vec<Win> = Win::ALL.into_iter().filter(|&w| self.win_open(w)).collect();
        self.window_stack.retain(|w| open.contains(w));
        for w in open {
            if !self.window_stack.contains(&w) {
                self.window_stack.push(w);
            }
        }
        if self.capture_shortcut_if_active(ctx) {
            return;
        }
        let typing = self.typing_before || ctx.text_edit_focused();
        let plain_blocked = typing || egui::Popup::is_any_open(ctx);
        for a in self.shortcuts.pressed(ctx, plain_blocked) {
            self.run_action(a, ctx);
        }
    }

    fn save_shortcuts(&mut self) {
        self.settings.shortcuts = self.shortcuts.to_saved();
        self.settings.reader_shortcuts = self.reader_shortcuts.to_saved();
        if let Err(e) = self.settings.save() {
            self.set_error("settings", e);
        }
    }

    fn run_action(&mut self, a: Action, ctx: &egui::Context) {
        match a {
            Action::Open => self.open_dialog(ctx),
            Action::Home => self.go_home(),
            Action::Library => self.show_history = true,
            Action::Filter => {
                if self.known.window && self.vocabulary == Vocabulary::Learned {
                    self.read_words.focus_search = true;
                    return;
                }
                if self.show_history || self.on_home() || self.report.is_none() {
                    if !self.show_history || self.history_tab == HistTab::Stats {
                        self.history_tab = HistTab::Books;
                    }
                    self.show_history = true;
                } else if !matches!(self.tab, Tab::Characters | Tab::Words | Tab::ReadWords) {
                    self.switch_tab(Tab::Words, ctx);
                }
                self.focus_filter = true;
            }
            Action::NextTab | Action::PrevTab => {
                let next = a == Action::NextTab;
                if self.show_history {
                    const H: [HistTab; 3] = [HistTab::Books, HistTab::Path, HistTab::Stats];
                    let i = H.iter().position(|&t| t == self.history_tab).unwrap_or(0);
                    self.history_tab = H[(i + if next { 1 } else { H.len() - 1 }) % H.len()];
                } else if self.report.is_some() && !self.on_home() {
                    let step = if next { 1 } else { TABS.len() - 1 };
                    let i = TABS
                        .iter()
                        .position(|&(t, _)| t == self.tab.parent())
                        .unwrap_or(0);
                    self.switch_tab(TABS[(i + step) % TABS.len()].0, ctx);
                }
            }
            Action::KnownWords => self.toggle_vocabulary(Vocabulary::Overview, ctx),
            Action::Anki => self.toggle_anki(ctx),
            Action::ForcedWords => self.toggle_vocabulary(Vocabulary::Names, ctx),
            Action::Settings => self.settings_window = !self.settings_window,
            Action::CloseWindow => self.close_front_window(ctx),
            // Handled by the Words table.
            Action::MarkKnown => {}
            Action::Notes => {
                if self.report.is_some() {
                    self.show_history = false;
                    self.home = false;
                    self.switch_tab(Tab::Notes, ctx);
                } else {
                    self.settings_window = true;
                    self.preferences = Preferences::Method;
                }
            }
            Action::ReadWords => self.open_vocabulary(Vocabulary::Learned, ctx),
            Action::Overview
            | Action::Characters
            | Action::Words
            | Action::Sections
            | Action::Suggestions => {
                if let Some(&(t, _)) = TABS.iter().find(|(t, _)| t.action() == a)
                    && self.report.is_some()
                {
                    self.show_history = false;
                    self.home = false;
                    self.switch_tab(t, ctx);
                }
            }
        }
    }

    /// Show a book tab. Marking words or importing lists changes how the
    /// book is segmented; it's redone on returning to the Overview, not per click.
    fn switch_tab(&mut self, t: Tab, ctx: &egui::Context) {
        let before = std::mem::replace(&mut self.tab, t);
        if t == Tab::Overview && before != Tab::Overview && self.known_resegment_due() {
            self.rerun(ctx, false);
        }
    }

    fn win_open(&self, w: Win) -> bool {
        match w {
            Win::Package => {
                self.package_dialog
                    && !self.on_home()
                    && !self.show_history
                    && self.tab == Tab::Overview
            }
            Win::Known => self.known.window,
            Win::Settings => self.settings_window,
            Win::Read => self.read_dialog.is_some(),
            Win::WhatsNew => self.whats_new.is_some(),
            Win::DuChinese => self.du.open,
            Win::DuSignIn => self.du.signing_in(),
            Win::Replace => self
                .pending_open
                .as_ref()
                .is_some_and(|p| p.current.is_some()),
            Win::ResetStats => self.reset_stats,
            Win::Columns => {
                self.columns.window_open && self.show_history && self.history_tab == HistTab::Books
            }
            Win::RemoveReadingStats => {
                self.reading_view.remove.is_some()
                    && self.show_history
                    && self.history_tab == HistTab::Stats
            }
        }
    }

    /// Close the floating window in front: the one egui has on top, or else
    /// the one opened last.
    fn close_front_window(&mut self, ctx: &egui::Context) {
        if self.app_dict.cards_setup_open() {
            self.app_dict.close_cards_setup();
            return;
        }
        let top = ctx.top_layer_id();
        let w = Win::ALL
            .into_iter()
            .find(|&w| self.win_open(w) && Some(w.layer()) == top)
            .or_else(|| self.window_stack.last().copied());
        match w {
            Some(Win::Package) => self.package_dialog = false,
            Some(Win::Known) => self.known.window = false,
            Some(Win::Settings) => self.settings_window = false,
            Some(Win::Read) => self.read_dialog = None,
            Some(Win::WhatsNew) => self.whats_new = None,
            Some(Win::DuChinese) => self.du.open = false,
            Some(Win::DuSignIn) => self.du.close_sign_in(),
            Some(Win::Replace) => self.pending_open = None,
            Some(Win::ResetStats) => self.reset_stats = false,
            Some(Win::Columns) => {
                if !self.columns.cancel_form() {
                    self.columns.window_open = false;
                }
            }
            Some(Win::RemoveReadingStats) => self.reading_view.remove = None,
            None => {}
        }
    }

    fn toggle_anki(&mut self, ctx: &egui::Context) {
        self.toggle_vocabulary(Vocabulary::Anki, ctx);
    }

    fn open_dialog(&mut self, ctx: &egui::Context) {
        if let Some(files) = rfd::FileDialog::new()
            .add_filter("E-books and text", &["epub", "txt", "text"])
            .add_filter("All files", &["*"])
            .pick_files()
        {
            self.open_files(files, ctx);
        }
    }

    /// Focus a filter box just drawn, if asked to ([`App::focus_filter`]),
    /// with its text selected so that typing replaces it.
    fn focus_filter_box(asked: &mut bool, ui: &egui::Ui, r: &egui::Response, text: &str) {
        if std::mem::take(asked) {
            r.request_focus();
            let mut state = egui::TextEdit::load_state(ui.ctx(), r.id).unwrap_or_default();
            state
                .cursor
                .set_char_range(Some(egui::text_selection::CCursorRange::select_all_str(
                    text,
                )));
            egui::TextEdit::store_state(ui.ctx(), r.id, state);
        }
    }

    /// "Reset all reading stats": what goes, what stays, and the copy kept.
    fn reset_stats_window(&mut self, ctx: &egui::Context) {
        let (books, secs, chars) = reading_stats::with(|s| {
            s.books
                .values()
                .fold((0usize, 0.0f64, 0u64), |(n, t, c), b| {
                    let d = b.totals();
                    (
                        n + 1,
                        t + d.read_secs + d.listen_secs,
                        c + d.read_chars + d.listen_chars,
                    )
                })
        });
        let mut open = true;
        let mut close = false;
        let bounds = palette::popup_bounds(ctx);
        let max_inner = palette::popup_max_inner(ctx, bounds);
        palette::popup_window(ctx, "Reset all reading stats")
            .id(Win::ResetStats.layer().id)
            .collapsible(false)
            .open(&mut open)
            .default_width(420.0_f32.min(max_inner.x))
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(bounds.center())
            .show(ctx, |ui| {
                ui.label(format!(
                    "Remove the reading stats of all {} {}: {} and {} characters, read or listened to, \
                     with every day, session and streak, and the speed measured in the reader.",
                    fmt_int(books as u64),
                    if books == 1 { "book" } else { "books" },
                    library_stats::fmt_time(secs / 60.0),
                    fmt_int(chars),
                ));
                ui.add_space(4.0);
                ui.label(
                    RichText::new(
                        "Kept: where you left each book, your daily goals and these settings, and the books marked read. \
                         A copy of the stats as they are now is saved in the app's folder first.",
                    )
                    .weak()
                    .small(),
                );
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.button("Reset").clicked() {
                        match reading_stats::reset_all() {
                            Ok(copy) => {
                                let m = match copy {
                                    Some(p) => format!(
                                        "Reading stats reset; the old ones are in {}",
                                        p.file_name().unwrap_or_default().to_string_lossy()
                                    ),
                                    None => "Reading stats reset".to_owned(),
                                };
                                self.toast = Some((m, ui.input(|i| i.time) + 6.0));
                            }
                            Err(e) => self.set_error("reading stats", e),
                        }
                        close = true;
                    }
                    if ui.button("Cancel").clicked() {
                        close = true;
                    }
                });
            });
        if close || !open {
            self.reset_stats = false;
        }
    }

    /// The Keyboard shortcuts section of the Settings window.
    fn shortcuts_ui(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        ui.heading("Keyboard shortcuts");
        ui.scope(|ui| {
                ui.label(
                    RichText::new(
                        "Click a shortcut, then press the new keys (Esc keeps the old ones). \
                         Keys without Ctrl or Alt do nothing while you type in a text box.",
                    )
                    .weak()
                    .small(),
                );
                if let Some(n) = &self.shortcut_note {
                    ui.colored_label(palette::warn(), n);
                }
                ui.add_space(4.0);
                ui.strong("Reader");
                egui::Grid::new("reader-shortcut-grid")
                    .num_columns(3)
                    .spacing([12.0, 4.0])
                    .striped(true)
                    .show(ui, |ui| {
                        for a in ReaderAction::ALL {
                            let r = ui.label(a.label());
                            if let Some(h) = a.hover() {
                                r.on_hover_text(h);
                            }
                            let keys: Vec<_> = self.reader_shortcuts.get(a).to_vec();
                            let adding =
                                self.shortcut_capture == Some(ShortcutTarget::Reader(a, None));
                            // One row, not `horizontal_wrapped`: a Grid's middle
                            // column only offers last frame's width, so wrapping
                            // shrinks it to one chip per line and the row heights
                            // never settle (overlapping, clipped chips).
                            ui.horizontal(|ui| {
                                if keys.is_empty() && !adding {
                                    if ui
                                        .add(
                                            egui::Button::new(RichText::new("none").weak())
                                                .min_size(egui::vec2(72.0, 0.0)),
                                        )
                                        .on_hover_text("Add shortcut")
                                        .clicked()
                                    {
                                        self.shortcut_capture =
                                            Some(ShortcutTarget::Reader(a, None));
                                        self.shortcut_note = None;
                                    }
                                } else {
                                    for (idx, k) in keys.iter().enumerate() {
                                        let capturing = self.shortcut_capture
                                            == Some(ShortcutTarget::Reader(a, Some(idx)));
                                        let text = if capturing {
                                            RichText::new("Press keys…").italics()
                                        } else {
                                            RichText::new(shortcuts::display(&ctx, *k))
                                        };
                                        let btn = ui
                                            .add(egui::Button::new(text).selected(capturing))
                                            .on_hover_text(if capturing {
                                                "Press the new keys; Esc keeps the old ones"
                                            } else {
                                                "Click to change; right-click to remove"
                                            });
                                        if btn.clicked() {
                                            self.shortcut_capture = if capturing {
                                                None
                                            } else {
                                                Some(ShortcutTarget::Reader(a, Some(idx)))
                                            };
                                            self.shortcut_note = None;
                                        } else if btn.secondary_clicked() {
                                            self.reader_shortcuts.remove_at(a, idx);
                                            self.shortcut_capture = None;
                                            self.shortcut_note = None;
                                            self.save_shortcuts();
                                        }
                                    }
                                    if adding {
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    RichText::new("Press keys…").italics(),
                                                )
                                                .selected(true),
                                            )
                                            .on_hover_text("Press keys to add; Esc cancels")
                                            .clicked()
                                        {
                                            self.shortcut_capture = None;
                                        }
                                    } else if ui
                                        .small_button("+")
                                        .on_hover_text("Add another shortcut for this action")
                                        .clicked()
                                    {
                                        self.shortcut_capture =
                                            Some(ShortcutTarget::Reader(a, None));
                                        self.shortcut_note = None;
                                    }
                                }
                            });
                            ui.horizontal(|ui| {
                                if ui
                                    .add_enabled(
                                        !keys.is_empty(),
                                        egui::Button::new(icons::glyph(ui.ctx(), X, false)).small(),
                                    )
                                    .on_hover_text("Clear shortcuts")
                                    .clicked()
                                {
                                    self.reader_shortcuts.clear(a);
                                    self.shortcut_capture = None;
                                    self.shortcut_note = None;
                                    self.save_shortcuts();
                                }
                                if ui
                                    .add_enabled(
                                        !self.reader_shortcuts.is_default(a),
                                        egui::Button::new(icons::glyph(
                                            ui.ctx(),
                                            ARROW_COUNTER_CLOCKWISE,
                                            false,
                                        ))
                                        .small(),
                                    )
                                    .on_hover_text("Back to default")
                                    .clicked()
                                {
                                    let taken = self.reader_shortcuts.reset(a);
                                    self.shortcut_note = if taken.is_empty() {
                                        None
                                    } else {
                                        let names: Vec<_> =
                                            taken.into_iter().map(ReaderAction::label).collect();
                                        Some(format!(
                                            "Default keys were taken from {}.",
                                            names.join(", ")
                                        ))
                                    };
                                    self.shortcut_capture = None;
                                    self.save_shortcuts();
                                }
                            });
                            ui.end_row();
                        }
                    });
                let all_reader_default = ReaderAction::ALL
                    .into_iter()
                    .all(|a| self.reader_shortcuts.is_default(a));
                if ui
                    .add_enabled(
                        !all_reader_default,
                        egui::Button::new("Reset all reader shortcuts"),
                    )
                    .clicked()
                {
                    self.reader_shortcuts = ReaderShortcuts::default();
                    self.shortcut_capture = None;
                    self.shortcut_note = None;
                    self.save_shortcuts();
                }

                ui.add_space(8.0);
                ui.strong("App");
                egui::Grid::new("shortcut-grid")
                    .num_columns(3)
                    .spacing([12.0, 4.0])
                    .striped(true)
                    .show(ui, |ui| {
                        for a in Action::ALL {
                            let r = ui.label(a.label());
                            if let Some(h) = a.hover() {
                                r.on_hover_text(h);
                            }
                            let capturing = self.shortcut_capture == Some(ShortcutTarget::App(a));
                            let text = if capturing {
                                RichText::new("Press keys…").italics()
                            } else {
                                match self.shortcuts.text(&ctx, a) {
                                    Some(k) => RichText::new(k),
                                    None => RichText::new("none").weak(),
                                }
                            };
                            if ui
                                .add(
                                    egui::Button::new(text)
                                        .selected(capturing)
                                        .min_size(egui::vec2(110.0, 0.0)),
                                )
                                .on_hover_text(if capturing {
                                    "Press the new keys; Esc keeps the old ones"
                                } else {
                                    "Change"
                                })
                                .clicked()
                            {
                                self.shortcut_capture = if capturing {
                                    None
                                } else {
                                    Some(ShortcutTarget::App(a))
                                };
                                self.shortcut_note = None;
                            }
                            ui.horizontal(|ui| {
                                if ui
                                    .add_enabled(
                                        self.shortcuts.get(a).is_some(),
                                        egui::Button::new(icons::glyph(ui.ctx(), X, false)).small(),
                                    )
                                    .on_hover_text("No keys")
                                    .clicked()
                                {
                                    self.shortcuts.set(a, None);
                                    self.shortcut_capture = None;
                                    self.shortcut_note = None;
                                    self.save_shortcuts();
                                }
                                if ui
                                    .add_enabled(
                                        !self.shortcuts.is_default(a),
                                        egui::Button::new(icons::glyph(
                                            ui.ctx(),
                                            ARROW_COUNTER_CLOCKWISE,
                                            false,
                                        ))
                                        .small(),
                                    )
                                    .on_hover_text("Back to the default")
                                    .clicked()
                                {
                                    let d = Shortcuts::default().get(a);
                                    self.shortcut_note = self.shortcuts.set(a, d).map(|b| {
                                        format!(
                                            "Its default keys were taken from “{}”, which now has none.",
                                            b.label()
                                        )
                                    });
                                    self.shortcut_capture = None;
                                    self.save_shortcuts();
                                }
                            });
                            ui.end_row();
                        }
                    });
                let all_default = Action::ALL.into_iter().all(|a| self.shortcuts.is_default(a));
                if ui
                    .add_enabled(!all_default, egui::Button::new("Reset all app shortcuts"))
                    .clicked()
                {
                    self.shortcuts = Shortcuts::default();
                    self.shortcut_capture = None;
                    self.shortcut_note = None;
                    self.save_shortcuts();
                }
                ui.label(
                    RichText::new(
                        "Fixed: in the Words tab, ↑ ↓ Page Up/Down Home End move the selection and Ctrl+C \
                         copies the selected word; Esc in a text box leaves it (in the Library's search, clears it).",
                    )
                    .weak()
                    .small(),
                );
            });
    }
}

impl App {
    fn known_window(&mut self, ctx: &egui::Context) {
        let mut open = self.known.window;
        let mut changed = false;
        let max_inner = palette::popup_max_inner(ctx, palette::popup_bounds(ctx));
        palette::popup_window(ctx, "Vocabulary")
            .scroll(false)
            .id(egui::Id::unique("known-window"))
            .open(&mut open)
            .default_width(940.0_f32.min(max_inner.x))
            .min_width(palette::text_min_width(ctx, 440.0, max_inner.x))
            .default_height((max_inner.y * 0.85).min(680.0))
            .show(ctx, |ui| {
                ui.set_min_height(ui.available_height());
                let mut page = self.vocabulary;
                navigation::category(ui, &mut page, Vocabulary::PAGES);
                if page != self.vocabulary {
                    self.select_vocabulary(page, ctx);
                }
                if page == Vocabulary::Anki {
                    self.anki_page(ui, ctx);
                    return;
                }
                if page == Vocabulary::Learned {
                    self.read_words_tab(ui);
                    return;
                }
                if page == Vocabulary::LookedUp {
                    self.looked_up_page(ui, ctx);
                    return;
                }
                egui::ScrollArea::both()
                    .id_salt(page)
                    .auto_shrink(false)
                    .show(ui, |ui| {
                        changed = self.vocabulary_page(ui, ctx);
                        if let Some(err) = &self.known.error {
                            ui.colored_label(palette::error(), err);
                        }
                    });
            });
        self.known.window = open;
        if changed {
            self.known_changed(ctx);
        }
    }

    fn vocabulary_korean(&self) -> bool {
        self.reader
            .as_ref()
            .map(|r| r.is_korean())
            .unwrap_or_else(|| {
                if self.show_history || self.home {
                    self.settings.library_korean
                } else {
                    self.report
                        .as_ref()
                        .map_or(self.settings.library_korean, |r| r.segmenter.is_korean())
                }
            })
    }

    fn vocabulary_page(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) -> bool {
        if self.vocabulary_korean() {
            return self.korean_vocabulary_page(ui, ctx);
        }
        match self.vocabulary {
            Vocabulary::Overview => {
                self.vocabulary_overview(ui);
                ui.separator();
                self.read_books_page(ui, false)
            }
            Vocabulary::Levels => self.levels_page(ui),
            Vocabulary::Lists => self.lists_page(ui),
            Vocabulary::Manual => self.manual_page(ui),
            Vocabulary::Matching => {
                ui.heading("Matching rules");
                if ui
                    .checkbox(
                        &mut self.anki.settings.match_across_scripts,
                        "Match Traditional ↔ Simplified",
                    )
                    .changed()
                {
                    self.anki_changed(ctx);
                }
                ui.label(
                    "Applies across Anki, vocabulary lists, reading history and book analysis.",
                );
                if let Some(err) = &self.anki.error {
                    ui.colored_label(palette::error(), err);
                }
                false
            }
            Vocabulary::Names => {
                self.names_page(ui, ctx);
                false
            }
            Vocabulary::Learned | Vocabulary::Anki | Vocabulary::LookedUp => {
                unreachable!("these pages manage their own scrolling")
            }
        }
    }

    fn korean_vocabulary_page(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) -> bool {
        self.poll_korean_lists(ctx);
        ui.heading("Korean vocabulary");
        let mut changed = false;
        match self.vocabulary {
            Vocabulary::Levels => {
                ui.strong("National Institute of Korean Language curriculum");
                ui.hyperlink_to("Vocabulary and grammar levels", "https://www.korean.go.kr/front/reportData/reportDataView.do?mn_id=45&pageIndex=1&report_seq=932");
                ui.horizontal_wrapped(|ui| {
                    for level in hanstat::korean::LEVELS {
                        let levels = &mut self.known.settings.korean.levels;
                        let mut on = levels.contains(&level);
                        if ui.checkbox(&mut on, format!("Level {level}")).changed() {
                            levels.retain(|&l| l != level);
                            if on {
                                levels.push(level);
                                levels.sort_unstable();
                            }
                            changed = true;
                        }
                    }
                });
            }
            Vocabulary::Lists => {
                if ui
                    .add_enabled(
                        self.known.korean_import.is_none(),
                        egui::Button::new("Import Korean lists…"),
                    )
                    .clicked()
                    && let Some(paths) = rfd::FileDialog::new()
                        .add_filter("Word lists", &["txt", "csv", "tsv"])
                        .pick_files()
                {
                    let (tx, rx) = channel();
                    let ctx = ctx.clone();
                    std::thread::spawn(move || {
                        let _ = tx.send(
                            paths
                                .iter()
                                .map(|path| known::read_korean_list(path))
                                .collect(),
                        );
                        ctx.request_repaint();
                    });
                    self.known.korean_import = Some(rx);
                }
                if self.known.korean_import.is_some() {
                    ui.spinner();
                }
                self.known.settings.korean.lists.retain(|list| {
                    let mut remove = false;
                    ui.horizontal(|ui| {
                        ui.label(format!("{} · {} words", list.name, list.words.len()));
                        remove = ui.small_button("Remove").clicked();
                    });
                    changed |= remove;
                    !remove
                });
            }
            Vocabulary::Manual => {
                self.known.settings.korean.marked.retain(|word| {
                    let mut remove = false;
                    ui.horizontal(|ui| {
                        ui.label(word);
                        remove = ui.small_button("Remove").clicked();
                    });
                    changed |= remove;
                    !remove
                });
            }
            Vocabulary::Names => {
                self.names_page(ui, ctx);
            }
            _ => {
                let knowledge = self.known.korean_merged.as_ref();
                ui.label(format!(
                    "{} known Korean headwords",
                    knowledge.map_or(0, |k| k.words.values().filter(|s| s.is_known()).count())
                ));
                if self.vocabulary == Vocabulary::Overview {
                    changed |= self.read_books_page(ui, true);
                }
            }
        }
        changed
    }

    fn levels_page(&mut self, ui: &mut egui::Ui) -> bool {
        let k = &mut self.known;
        let mut changed = false;
        let bands = &known::BANDS;
        ui.strong("HSK 3.0 vocabulary (2025)");
        ui.label(
                    RichText::new(
                        "《HSK 考试大纲》, released November 2025 (exams from July 2026). Tick each level whose new words you know; levels 7–9 share one list.",
                    )
                    .weak(),
                );
        ui.horizontal_wrapped(|ui| {
            let mut cum = 0;
            for &b in bands {
                let n = known::hsk_count(b);
                cum += n;
                let mut v = k.settings.band_on(b);
                if ui
                    .checkbox(
                        &mut v,
                        format!("{} ({})", known::band_label(b), fmt_int(n as u64)),
                    )
                    .on_hover_text(format!(
                        "{} words introduced at this level; {} up to and including it",
                        fmt_int(n as u64),
                        fmt_int(cum as u64)
                    ))
                    .changed()
                {
                    k.settings.set_band(b, v);
                    changed = true;
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("All up to:").weak());
            for (i, &b) in bands.iter().enumerate() {
                let label = known::band_label(b);
                let short = label.trim_start_matches("HSK ");
                let first = known::band_label(bands[0]);
                if ui
                    .small_button(short)
                    .on_hover_text(format!("Tick {first} to {label} only"))
                    .clicked()
                {
                    k.settings.levels = bands[..=i].to_vec();
                    k.settings.levels.sort_unstable();
                    changed = true;
                }
            }
            if ui.small_button("None").clicked() && !k.settings.levels.is_empty() {
                k.settings.levels.clear();
                changed = true;
            }
        });
        ui.add_space(6.0);
        ui.strong("HSK 3.0 vocabulary (2021)");
        ui.label(
                    RichText::new(
                        "《国际中文教育中文水平等级标准》 (GF 0025-2021): the lists HSK 3.0 was first published with, before the 2025 syllabus revised them. \
                         Tick each level whose new words you know, alongside or instead of the 2025 lists; levels 7–9 share one list.",
                    )
                    .weak(),
                );
        ui.horizontal_wrapped(|ui| {
            let mut cum = 0;
            for &b in bands {
                let n = known::hsk2021_count(b);
                cum += n;
                let mut v = k.settings.hsk2021_on(b);
                if ui
                    .checkbox(
                        &mut v,
                        format!("{} ({})", known::band_label(b), fmt_int(n as u64)),
                    )
                    .on_hover_text(format!(
                        "2021 list: {} words introduced at this level; {} up to and including it",
                        fmt_int(n as u64),
                        fmt_int(cum as u64)
                    ))
                    .changed()
                {
                    k.settings.set_hsk2021(b, v);
                    changed = true;
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("All up to:").weak());
            for (i, &b) in bands.iter().enumerate() {
                let label = known::band_label(b);
                let short = label.trim_start_matches("HSK ");
                if ui
                    .small_button(short)
                    .on_hover_text(format!("Tick HSK 1 to {label} (2021) only"))
                    .clicked()
                {
                    k.settings.hsk2021 = bands[..=i].to_vec();
                    changed = true;
                }
            }
            if ui.small_button("None").clicked() && !k.settings.hsk2021.is_empty() {
                k.settings.hsk2021.clear();
                changed = true;
            }
        });
        ui.add_space(6.0);
        ui.strong("HSK 2.0 vocabulary");
        ui.label(
                    RichText::new(
                        "The 2012 word lists (5,000 words): what the HSK tested before the 2025 syllabus, and what the HSK Standard Course textbooks teach. \
                         Tick each level whose new words you know, alongside or instead of HSK 3.0.",
                    )
                    .weak(),
                );
        ui.horizontal_wrapped(|ui| {
                    let mut cum = 0;
                    for &b in &known::HSK2_LEVELS {
                        let n = known::hsk2_count(b);
                        cum += n;
                        let mut v = k.settings.hsk2_on(b);
                        if ui
                            .checkbox(&mut v, format!("HSK {b} ({})", fmt_int(n as u64)))
                            .on_hover_text(format!(
                                "HSK 2.0 level {b}: {} words introduced at this level; {} up to and including it",
                                fmt_int(n as u64),
                                fmt_int(cum as u64)
                            ))
                            .changed()
                        {
                            k.settings.set_hsk2(b, v);
                            changed = true;
                        }
                    }
                });
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("All up to:").weak());
            for (i, &b) in known::HSK2_LEVELS.iter().enumerate() {
                if ui
                    .small_button(b.to_string())
                    .on_hover_text(format!("Tick HSK 2.0 1 to {b} only"))
                    .clicked()
                {
                    k.settings.hsk2 = known::HSK2_LEVELS[..=i].to_vec();
                    changed = true;
                }
            }
            if ui.small_button("None").clicked() && !k.settings.hsk2.is_empty() {
                k.settings.hsk2.clear();
                changed = true;
            }
        });
        ui.add_space(6.0);
        ui.strong("TOCFL vocabulary (華語八千詞表)");
        ui.label(
                    RichText::new(
                        "SC-TOP's official list for the TOCFL (2024 edition, Traditional characters): Novice 1–2, then Level 1–2 (band A), Level 3–4 (band B) and Level 5 (band C). Level 6 has no list of its own; it is tested on Level 5's. \
                         Tick each level whose new words you know, alongside or instead of HSK. Variants count as listed (你/妳, 台灣/臺灣, 車/車子); with Match Traditional ↔ Simplified on, they match Simplified books too.",
                    )
                    .weak(),
                );
        ui.horizontal_wrapped(|ui| {
            let mut cum = 0;
            for &b in &known::TOCFL_LEVELS {
                let n = known::tocfl_count(b);
                cum += n;
                let mut v = k.settings.tocfl_on(b);
                if ui
                    .checkbox(
                        &mut v,
                        format!("{} ({})", known::tocfl_level_name(b), fmt_int(n as u64)),
                    )
                    .on_hover_text(format!(
                        "Band {}. {} words introduced at this level; {} up to and including it",
                        known::tocfl_band(b),
                        fmt_int(n as u64),
                        fmt_int(cum as u64)
                    ))
                    .changed()
                {
                    k.settings.set_tocfl(b, v);
                    changed = true;
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("All up to:").weak());
            for (i, &b) in known::TOCFL_LEVELS.iter().enumerate() {
                let label = known::tocfl_level_name(b);
                if ui
                    .small_button(label)
                    .on_hover_text(format!("Tick Novice 1 to {label} only"))
                    .clicked()
                {
                    k.settings.tocfl = known::TOCFL_LEVELS[..=i].to_vec();
                    changed = true;
                }
            }
            if ui.small_button("None").clicked() && !k.settings.tocfl.is_empty() {
                k.settings.tocfl.clear();
                changed = true;
            }
        });
        changed
    }

    fn lists_page(&mut self, ui: &mut egui::Ui) -> bool {
        let k = &mut self.known;
        let mut changed = false;
        ui.horizontal(|ui| {
            ui.strong("Word lists");
            if ui
                .button(icons::rich(ui, format!("{FOLDER_OPEN} Import lists…")))
                .on_hover_text("Import word lists from TXT, CSV or TSV files")
                .clicked()
                && let Some(paths) = rfd::FileDialog::new()
                    .add_filter("Word lists", &["txt", "csv", "tsv"])
                    .add_filter("All files", &["*"])
                    .pick_files()
            {
                let mut errors = Vec::new();
                for p in paths {
                    match known::read_word_list(&p) {
                        Ok(l) => {
                            k.settings.add_list(l);
                            changed = true;
                        }
                        Err(e) => errors.push(e),
                    }
                }
                k.error = (!errors.is_empty()).then(|| errors.join("\n"));
            }
        });
        let mut remove = None;
        if k.settings.lists.is_empty() {
            ui.label(RichText::new("No lists imported.").weak());
        } else {
            egui::ScrollArea::vertical()
                .id_salt("known-lists")
                .max_height(180.0)
                .show(ui, |ui| {
                    egui::Grid::new("known-lists-grid")
                        .striped(true)
                        .spacing([16.0, 4.0])
                        .show(ui, |ui| {
                            for (i, l) in k.settings.lists.iter().enumerate() {
                                ui.label(&l.name)
                                    .on_hover_text(l.path.display().to_string());
                                ui.label(plural(l.words.len() as u64, "word"));
                                let button = ui
                                    .small_button(icons::glyph(ui.ctx(), X, false))
                                    .on_hover_text("Remove this list");
                                if palette::confirm_action(
                                    &button,
                                    format!("Remove “{}” from Known words?", l.name),
                                    "Remove list",
                                ) {
                                    remove = Some(i);
                                }
                                ui.end_row();
                            }
                        });
                });
        }
        if let Some(i) = remove {
            k.settings.lists.remove(i);
            changed = true;
        }
        ui.label(
                    RichText::new(
                        "One word per line. The first item on a line that contains Chinese is used, so exports with pinyin or definitions after a tab, comma or space work; # starts a comment. \
                         Lists are copied in: import a file again to update it.",
                    )
                    .weak()
                    .small(),
                );

        changed
    }

    fn manual_page(&mut self, ui: &mut egui::Ui) -> bool {
        let k = &mut self.known;
        let mut changed = false;
        ui.horizontal(|ui| {
            ui.strong(format!(
                "Manually marked words ({})",
                fmt_int(k.settings.marked.len() as u64)
            ));
            if !k.settings.marked.is_empty() {
                let button = ui.small_button("Clear all").on_hover_text(
                    "Remove all manual marks, including those added in the dictionary popup",
                );
                if palette::confirm_action(
                    &button,
                    "Unmark all manually marked words?",
                    "Clear all",
                ) {
                    k.settings.marked.clear();
                    changed = true;
                }
            }
        });
        if k.settings.marked.is_empty() {
            ui.label(RichText::new("Use + next to a word to mark it known.").weak());
        } else {
            let mut unmark = None;
            egui::ScrollArea::vertical()
                .id_salt("known-marked")
                .max_height(140.0)
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        // Newest first.
                        for w in k.settings.marked.iter().rev() {
                            if ui
                                .small_button(icons::rich(ui, format!("{w} {X}")))
                                .on_hover_text("Unmark")
                                .clicked()
                            {
                                unmark = Some(w.clone());
                            }
                        }
                    });
                });
            if let Some(w) = unmark {
                changed |= k.settings.set_marked(&w, false);
            }
        }
        if !k.settings.unknown.is_empty() {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                        ui.strong(format!("Marked unknown ({})", fmt_int(k.settings.unknown.len() as u64)));
                        let button = ui
                            .small_button("Clear all")
                            .on_hover_text("Remove these overrides and use your word lists, levels and books marked as read again");
                        if palette::confirm_action(&button, "Remove all unknown marks? Words from selected lists, levels and books marked as read will count as known again.", "Clear all") {
                            k.settings.unknown.clear();
                            changed = true;
                        }
                    });
            ui.label(
                        RichText::new("You marked these words as unknown in the dictionary popup. This overrides word lists, levels and books marked as read.")
                            .weak()
                            .small(),
                    );
            let mut restore = None;
            egui::ScrollArea::vertical()
                .id_salt("known-unknown")
                .max_height(140.0)
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        for (i, w) in k.settings.unknown.iter().enumerate().rev() {
                            if ui
                                .small_button(icons::rich(ui, format!("{w} {X}")))
                                .on_hover_text("Count it as known again")
                                .clicked()
                            {
                                restore = Some(i);
                            }
                        }
                    });
                });
            if let Some(i) = restore {
                k.settings.unknown.remove(i);
                changed = true;
            }
        }

        changed
    }

    fn read_books_page(&mut self, ui: &mut egui::Ui, korean: bool) -> bool {
        let k = &mut self.known;
        let mut changed = false;
        let count = k
            .settings
            .read
            .iter()
            .filter(|b| b.korean == korean)
            .count();
        ui.strong(format!("Books read ({})", fmt_int(count as u64)));
        if count > 0 {
            ui.label(
                RichText::new(
                    "Review or exclude individual words under Words learned from reading.",
                )
                .weak()
                .small(),
            );
        }
        if count == 0 {
            ui.label(icons::rich(
                        ui,
                        RichText::new(format!("Mark a book read with {CHECK} in the Library to count its most frequent words as known."))
                            .weak(),
                    ));
        } else {
            let mut unread = None;
            egui::ScrollArea::vertical()
                        .id_salt("known-read")
                        .max_height(100.0)
                        .show(ui, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                for b in k.settings.read.iter().rev().filter(|b| b.korean == korean) {
                                    let hover = if b.no_words {
                                        format!("None of its words counted as known, marked read {}. Click to unmark the book.", history::date(b.read))
                                    } else {
                                        format!(
                                            "{} ({}% of those read {}+ times), marked read {}. Click to unmark the book and take back its words.",
                                            plural(b.words.len() as u64, "word"),
                                            b.percent,
                                            b.min_count,
                                            history::date(b.read)
                                        )
                                    };
                                    let button = ui
                                        .small_button(icons::rich(ui, format!("{} {X}", b.title)))
                                        .on_hover_text(hover);
                                    if palette::confirm_action(&button, format!("Unmark “{}” as read and take back the words it taught?", b.title), "Unmark book") {
                                        unread = Some(b.id.clone());
                                    }
                                }
                            });
                        });
            if let Some(id) = unread {
                changed |= k.settings.unset_read(&id);
            }
        }
        changed
    }

    /// Levels, lists or marked words changed: save them and recompute coverage.
    fn known_changed(&mut self, ctx: &egui::Context) {
        self.known.breakdown = None;
        if let Err(e) = self.known.settings.save() {
            self.known.error = Some(e);
        }
        self.refresh_anki_coverage(ctx);
    }

    /// True if the open book was segmented with other imported word lists
    /// than the current ones.
    fn known_resegment_due(&self) -> bool {
        self.job.is_none()
            && self.prep.as_ref().is_some_and(|p| {
                !p.segmenter_kind.is_korean()
                    && p.known_words != self.known.settings.segmenter_words()
            })
    }
}

fn anki_filter_combo(ui: &mut egui::Ui, f: &mut AnkiFilter, anki_on: Option<bool>) {
    let Some(anki_on) = anki_on else {
        return;
    };
    let available = |f| anki_on || !matches!(f, AnkiFilter::Is(s) if s != Status::Listed);
    if !available(*f) {
        *f = AnkiFilter::All;
    }
    ui.label("Known:");
    egui::ComboBox::from_id_salt("anki-filter")
        .selected_text(f.label())
        .show_ui(ui, |ui| {
            for o in AnkiFilter::OPTIONS.into_iter().filter(|&f| available(f)) {
                ui.selectable_value(f, o, o.label());
            }
        });
}

fn file_name(p: &Path) -> String {
    p.file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}
/// Open `path` in the program the system uses for it (a text editor for a log).
fn open_with_system(path: &Path) -> Result<(), String> {
    let mut cmd = if cfg!(windows) {
        // Explorer opens a file with its default program (no cmd quoting pitfalls).
        let mut c = std::process::Command::new("explorer");
        c.arg(path);
        c
    } else if cfg!(target_os = "macos") {
        let mut c = std::process::Command::new("open");
        c.arg(path);
        c
    } else {
        let mut c = std::process::Command::new("xdg-open");
        c.arg(path);
        c
    };
    cmd.spawn()
        .map(|_| ())
        .map_err(|e| format!("Cannot open {}: {e}", path.display()))
}

/// A Library book matches the search by its title or its file name.
/// Whether a book matches the search: by its title, its file name or any
/// of `more` (the user's own Text columns, on the Books tab).
fn book_matches<'a>(
    q: &search::Query,
    title: &'a str,
    path: &Path,
    more: impl Iterator<Item = &'a str>,
) -> bool {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned());
    let more: Vec<&str> = more.collect();
    q.matches(
        std::iter::once(title)
            .chain(name.as_deref())
            .chain(more.iter().copied()),
    )
}

fn file_stem(p: &Path) -> String {
    p.file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Normalised key for comparing book titles (trimmed, NFC, case-folded).
fn title_key(title: &str) -> String {
    use unicode_normalization::UnicodeNormalization;
    title.trim().nfc().collect::<String>().to_lowercase()
}

/// Inspect `files` against the Library's existing entries. A file conflicts
/// when it exists on disk, its title matches an entry already in the Library,
/// and its SHA-256 is not already in the Library (i.e. it is a different file
/// with the same title).
fn check_open_files(
    files: Vec<PathBuf>,
    library: &[ExistingBook],
    settings: &Settings,
) -> Vec<CheckedFile> {
    let mut by_title: HashMap<String, Vec<usize>> = HashMap::new();
    let mut known_ids: HashSet<&str> = HashSet::with_capacity(library.len());
    for (i, e) in library.iter().enumerate() {
        known_ids.insert(e.id.as_str());
        let k = title_key(&e.title);
        if !k.is_empty() {
            by_title.entry(k).or_default().push(i);
        }
    }
    files
        .into_iter()
        .map(|path| {
            if !path.is_file() {
                return CheckedFile::Ready(path);
            }
            let title = books::title(&path).unwrap_or_else(|| file_stem(&path));
            let key = title_key(&title);
            let Some(matches) = (!key.is_empty()).then(|| by_title.get(&key)).flatten() else {
                return CheckedFile::Ready(path);
            };
            let id = history::file_id(&path).ok();
            if id.as_deref().is_some_and(|id| known_ids.contains(id)) {
                return CheckedFile::Ready(path);
            }
            let input = settings.inputs_for(&path, id.as_deref());
            let korean = input
                .load(&path, None)
                .map(|book| book.korean)
                .unwrap_or_else(|_| {
                    let from_package = std::fs::read(&path)
                        .ok()
                        .and_then(|bytes| hanstat::extract::epub::package(bytes).ok())
                        .is_some_and(|pkg| pkg.korean);
                    input.language.korean(from_package)
                });
            let existing: Vec<_> = matches
                .iter()
                .map(|&i| &library[i])
                .filter(|entry| entry.korean == korean)
                .cloned()
                .collect();
            if existing.is_empty() {
                return CheckedFile::Ready(path);
            }
            CheckedFile::Conflict(TitleConflict {
                path,
                title,
                existing,
            })
        })
        .collect()
}

fn save(name: &str, ext: &str, content: String) -> Option<String> {
    let p = rfd::FileDialog::new()
        .set_file_name(name)
        .add_filter(ext.to_uppercase(), &[ext])
        .save_file()?;
    Some(match std::fs::write(&p, content) {
        Ok(()) => format!("Saved {}", file_name(&p)),
        Err(e) => format!("Save failed: {e}"),
    })
}

fn fmt_int(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn plural(n: u64, noun: &str) -> String {
    format!("{} {noun}{}", fmt_int(n), if n == 1 { "" } else { "s" })
}

fn progress_percent(fraction: f32) -> String {
    let percent = (fraction * 100.0).floor();
    if fraction > 0.0 && percent < 1.0 {
        "<1%".to_owned()
    } else {
        format!("{percent:.0}%")
    }
}

fn reading_progress_badge(ui: &mut egui::Ui, fraction: f32) -> egui::Response {
    ui.label(icons::rich(
        ui,
        RichText::new(format!("{BOOK_OPEN} {}", progress_percent(fraction))).strong(),
    ))
}

/// Counts by Anki status (the Anki window's summary of the selection).
fn status_grid(ui: &mut egui::Ui, id: &str, rows: &[(&str, &ByStatus)]) {
    let cols = [Status::Mature, Status::Young, Status::Learning, Status::New];
    egui::Grid::new(id)
        .striped(true)
        .num_columns(cols.len() + 2)
        .spacing([24.0, 4.0])
        .show(ui, |ui| {
            ui.label("");
            ui.strong("Known").on_hover_text("Young + mature");
            for s in cols {
                ui.label(status_text(s, true).strong());
            }
            ui.end_row();
            for (label, b) in rows {
                ui.label(*label);
                ui.strong(fmt_int(b.known()));
                for s in cols {
                    ui.label(fmt_int(b.get(s)));
                }
                ui.end_row();
            }
        });
}

/// A card with a title over `body`, filling the width it is given.
fn section_card(ui: &mut egui::Ui, title: &str, body: impl FnOnce(&mut egui::Ui)) {
    palette::card().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(palette::bold_text(title, 16.0).color(palette::strong()));
        ui.add_space(4.0);
        body(ui);
    });
    ui.add_space(12.0);
}

/// A label, a rounded bar filled to `f` (0–1) and the percentage after it.
fn share_bar(ui: &mut egui::Ui, label: &str, f: f32) {
    ui.horizontal(|ui| {
        let h = ui.spacing().interact_size.y;
        let (r, _) =
            ui.allocate_exact_size(egui::vec2(palette::fit(ui, 64.0), h), egui::Sense::hover());
        let font = egui::TextStyle::Body.resolve(ui.style());
        let color = ui.visuals().text_color();
        ui.painter().text(
            r.left_center(),
            egui::Align2::LEFT_CENTER,
            label,
            font,
            color,
        );
        let w = (ui.available_width() - palette::fit(ui, 64.0)).clamp(80.0, 320.0);
        let (bar, _) = ui.allocate_exact_size(egui::vec2(w, 10.0), egui::Sense::hover());
        let c = palette::cat();
        ui.painter().rect_filled(bar, 5, c.surface0);
        if f > 0.0 {
            let mut fill = bar;
            fill.set_width((bar.width() * f.clamp(0.0, 1.0)).max(bar.height()));
            ui.painter().rect_filled(fill, 5, c.mauve);
        }
        ui.label(RichText::new(format!("{:.1}%", f * 100.0)).color(palette::weak()));
    });
}

/// The Overview's explanation of the writing-style rating.
const STYLE_HOVER: &str = "How hard the prose is to read when you know its words: sentence structure, written and classical register, rhetoric and description, what you must infer. Rated by a local AI model (Qwen3.5-4B) from four samples of 3,000 characters. The percentage compares it with the rated books in your Library: 50% is their median, and 9 in 10 of them fall between 5% and 95%. The word after it (plain, typical, literary, very literary) is the model's own judgment, the same for everyone. It counts toward the difficulty with the weight set in Settings (\u{e270}), where it can be turned off.";

impl App {
    /// The writing-style scale fitted to the rated books of the Library
    /// ([`style_scale`]).
    fn style_scale(&self) -> StyleScale {
        self.style_scale_for(self.settings.library_korean)
    }

    fn style_scale_for(&self, korean: bool) -> StyleScale {
        if korean {
            return StyleScale::fit(
                self.history
                    .korean
                    .iter()
                    .filter_map(|e| self.style.store.get_for(&e.id, true).map(|r| r.score)),
            );
        }
        let key = (self.style.version, self.history.entries.len());
        if let Some((v, n, s)) = *self.style.scale_cache.borrow()
            && (v, n) == key
        {
            return s;
        }
        let rated = self.style.store.current_for(false);
        let scale = StyleScale::fit(
            self.history
                .entries
                .iter()
                .filter_map(|e| rated.get(e.id.as_str()).copied()),
        );
        *self.style.scale_cache.borrow_mut() = Some((key.0, key.1, scale));
        scale
    }
}

fn difficulty_color(d: Difficulty) -> Color32 {
    use palette::{MOCHA as M, ink};
    match d {
        Difficulty::Easy => palette::pick(M.green, ink::GREEN),
        Difficulty::Moderate => palette::pick(M.teal, ink::TEAL),
        Difficulty::Challenging => palette::pick(M.yellow, ink::YELLOW),
        Difficulty::Hard => palette::pick(M.peach, ink::PEACH),
        Difficulty::VeryHard => palette::pick(M.red, ink::RED),
    }
}

/// Difficulty as a fill (bars, points, bands): on the light theme Latte's
/// own accents, brighter than the text colours of [`difficulty_color`].
pub(crate) fn difficulty_fill(d: Difficulty) -> Color32 {
    let f = palette::cat();
    match d {
        Difficulty::Easy => f.green,
        Difficulty::Moderate => f.teal,
        Difficulty::Challenging => f.yellow,
        Difficulty::Hard => f.peach,
        Difficulty::VeryHard => f.red,
    }
}

impl App {
    fn overview(&mut self, ui: &mut egui::Ui) {
        let rec = self
            .suggestions
            .as_ref()
            .map(|v| v.iter().filter(|c| c.recommended).count())
            .unwrap_or(0);
        if rec > 0 {
            let msg = format!(
                "{LIGHTBULB} {} cut wrongly in this book. Review them in Name suggestions.",
                if rec == 1 {
                    "1 likely name is".to_owned()
                } else {
                    format!("{} likely names are", fmt_int(rec as u64))
                }
            );
            if ui
                .link(icons::rich(ui, RichText::new(msg).color(palette::warn())))
                .clicked()
            {
                self.tab = Tab::Suggestions;
            }
            ui.add_space(4.0);
        }
        let r = self.report.as_ref().unwrap();
        let korean = r.segmenter.is_korean();
        let default_cpm = if korean { self.ko_cpm() } else { self.cpm() };
        // Writing style, while ratings are on: (rating, hover). Shown in the
        // difficulty tile, which it counts toward; a tile of its own when
        // nothing is marked known.
        let style_info: Option<(String, String)> = self.style_on().then(|| {
            let id = self.report_id.as_deref().unwrap_or("");
            let scale = self.style_scale_for(korean);
            match self.style.store.get_for(id, korean) {
                Some(s) if korean => (
                    format!("{} · Korean prose", scale.pct(s.score)),
                    format!("Prose rating {:.2}/9, compared with {} rated Korean books. Korean prose ratings are shown for comparison while calibration is pending.", s.score, scale.books),
                ),
                Some(s) => (
                    format!("{} · {}", scale.pct(s.score), s.label()),
                    format!(
                        "Writing style {} against {} in your Library (50% is the median). \
                         The model's own rating: {:.2} on its scale of 1–9 (typical {:.2}); \
                         samples at 30, 45, 60 and 75% of the text: {}",
                        scale.pct(s.score),
                        plural(scale.books as u64, "rated book"),
                        s.score,
                        style::TYPICAL,
                        s.samples
                            .iter()
                            .map(|x| format!("{x:.2}"))
                            .collect::<Vec<_>>()
                            .join(", ")
                    ),
                ),
                None => match self.style.skipped.get(id) {
                    Some(why) => ("not rated".into(), why.clone()),
                    None => (
                        "being rated…".into(),
                        "The local model rates this book in the background.".into(),
                    ),
                },
            }
        });
        let style_off = self
            .report_id
            .as_deref()
            .map_or(0.0, |id| self.style_offset(id));
        let skip_hapax = self.settings.skip_hapax;
        let image_busy = self.image_busy();
        let traditional_variant = r.variant == Variant::Traditional;
        let progress = self
            .report_id
            .as_deref()
            .zip(self.path.as_deref())
            .and_then(|(id, path)| {
                if self.known.settings.read_book(id).is_some()
                    || reading_stats::with(|s| {
                        s.books.get(id).is_some_and(|b| b.finished.is_some())
                    })
                {
                    Some(1.0)
                } else {
                    chapter_lengths::saved_progress(id, path, ui.ctx())
                }
            });
        let ctx = ui.ctx().clone();
        let mut analysis = (self.segmenter, self.book_input);
        let title = r
            .title
            .as_deref()
            .filter(|t| !t.trim().is_empty())
            .or_else(|| self.path.as_deref()?.file_stem()?.to_str())
            .unwrap_or("Current book");
        let mut save_image = false;
        let mut read_book = false;
        let mut export_audiobook = false;
        let mut export_hbook = false;
        egui::ScrollArea::both()
            .id_salt("overview-scroll")
            .auto_shrink(false)
            .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                        ui.heading(title);
                        if let Some(p) = progress {
                            reading_progress_badge(ui, p).on_hover_text("Reading progress");
                        }
                        if reader::opens(r.format) && self.path.is_some() {
                            read_book = home::primary_compact(ui, &format!("{BOOK_OPEN} Read"))
                                .on_hover_text("Read the book in the reader")
                                .clicked();
                        }
                        ui.menu_button(icons::rich(ui, format!("{EXPORT} Export {CARET_DOWN}")), |ui| {
                            if ui.add_enabled(!image_busy, egui::Button::new("Overview image (PNG)…")).clicked() {
                                save_image = true;
                                ui.close();
                            }
                            if reader::opens(r.format) && self.path.is_some() {
                                if ui.button("Audiobook…").clicked() {
                                    export_audiobook = true;
                                    ui.close();
                                }

                                ui.add_enabled_ui(!self.transfer.busy(), |ui| {
                                    if ui.button("Book audio package (.hbook)…")
                                        .on_hover_text("Transfer this book’s saved audio to another 夜读 library")
                                        .clicked()
                                    {
                                        self.package_dialog = true;
                                        ui.close();
                                    }
                                });
                            }
                            ui.separator();
                        let stem = self.path.as_deref().map(file_stem).unwrap_or_else(|| "夜读".into());
                        let mut msg = None;
                        if ui.button("Character frequencies (CSV)…").clicked() {
                            msg = save(&format!("{stem}-characters.csv"), "csv", analyze::freq_csv(&r.char_freq, "character"));
                        }
                        if ui.button("Word frequencies (CSV)…").clicked() {
                            msg = save(&format!("{stem}-words.csv"), "csv", analyze::freq_csv(&r.word_freq, "word"));
                        }
                        if ui.button("Full report (JSON)…").clicked() {
                            msg = save(&format!("{stem}-report.json"), "json", serde_json::to_string_pretty(r).unwrap());
                        }
                        if let Some(c) = &r.anki
                            && ui.button("Unknown words (TXT)…").clicked()
                        {
                            let list: Vec<&str> = r
                                .word_freq
                                .iter()
                                .zip(&c.word_status)
                                .filter(|(_, s)| !s.is_known())
                                .map(|((w, _), _)| w.as_str())
                                .collect();
                            msg = save(&format!("{stem}-unknown-words.txt"), "txt", list.join("\n") + "\n");
                        }
                        ui.separator();
                        if ui.button("Copy unique characters").clicked() {
                            ctx.copy_text(r.char_freq.iter().map(|x| x.0).collect());
                            msg = Some(format!("Copied {}", plural(r.char_freq.len() as u64, "character")));
                        }
                        if ui.button("Copy unique words").clicked() {
                            ctx.copy_text(r.word_freq.iter().map(|x| x.0.as_str()).collect::<Vec<_>>().join("\n"));
                            msg = Some(format!("Copied {}", plural(r.word_freq.len() as u64, "word")));
                        }
                        if let Some(m) = msg {
                            self.toast = Some((m, ui.input(|i| i.time) + 3.0));
                            ui.close();
                        }
                    });
                        Self::analysis_options(ui, &mut analysis, r.format == "TXT", &mut self.tab, &mut self.preferences, &mut self.settings_window);
            });
            let (included, sections) = (self.included.iter().filter(|x| **x).count(), self.included.len());
            if korean {
                ui.label(format!("{} · Korean · {} of {} included", r.format, fmt_int(included as u64), plural(sections as u64, "section")));
            } else { ui.label(format!(
                "{} · {:?} Chinese (traditional-only chars: {}, simplified-only: {}) · {} of {} included",
                r.format,
                r.variant,
                fmt_int(r.trad_marks),
                fmt_int(r.simp_marks),
                fmt_int(included as u64),
                plural(sections as u64, "section")
            )); }
            if let Some(edition) = self.report_id.as_deref().and_then(duru::by_hash) {
                ui.horizontal_wrapped(|ui| {
                    ui.hyperlink_to(format!("두루책방 · Level {}", edition.tier), edition.source());
                    ui.weak(edition.credits);
                });
            }
            ui.add_space(8.0);
            use library_stats::{Tile, tile_grid};
            let once = |n| format!("{} occur{} only once", fmt_int(n), if n == 1 { "s" } else { "" });
            let word_counts = if korean {
                "Inflected forms count under their dictionary headwords. Particles and endings are tracked as grammar."
            } else {
                "In 我喜欢你，你喜欢我, there are 6 words in total but only 3 unique words (我, 喜欢, 你). Repeated words count each time towards the total."
            };
            let mut overview_tiles = vec![
                Tile::new(if korean { "Hangul syllables" } else { "Chinese characters (total)" }, RichText::new(fmt_int(r.han_total)), once(r.han_hapax as u64)),
                Tile::new("Unique characters", RichText::new(fmt_int(r.han_unique as u64)), format!("{} needed for 99% coverage", fmt_int(r.char_coverage.iter().find(|c| c.percent == 99.0).map_or(0, |c| c.items as u64)))),
                Tile::new("Total words", RichText::new(fmt_int(r.words_total)), format!("Segmenter: {}", r.segmenter.label())).hover(word_counts),
                Tile::new("Unique words", RichText::new(fmt_int(r.words_unique as u64)), once(r.words_hapax as u64)).hover(word_counts),
            ];
            if korean {
                overview_tiles.push(Tile::new("Spacing units", RichText::new(fmt_int(r.eojeol.unwrap_or(0))), format!("{} Hanja", fmt_int(r.hanja.unwrap_or(0)))));
            }
            let style_explain = |ui: &mut egui::Ui| {
                if let Some((_, hover)) = &style_info {
                    ui.label(hover);
                    ui.add_space(4.0);
                    ui.label(icons::rich(ui, RichText::new(STYLE_HOVER).weak()));
                }
            };
            if let Some((value, _)) = &style_info && r.anki.is_none() {
                overview_tiles.push(Tile::new("Writing style", RichText::new(value), "Against your Library: 50% is its median".to_owned()).info(&style_explain));
            }
            tile_grid(ui, overview_tiles);
            if korean && !r.grammar.is_empty() {
                ui.collapsing("Korean particles and endings", |ui| {
                    for (form, count) in &r.grammar {
                        let level = form.split_once(" / ").and_then(|(form, tag)| hanstat::korean::grammar_level(form, tag));
                        ui.label(format!("{form}  ·  {}{}", fmt_int(*count as u64), level.map(|l| format!("  ·  Curriculum {l}")).unwrap_or_default()));
                    }
                });
            }
            ui.add_space(10.0);

            if let Some(c) = &r.anki {
                let lists = &c.listed.source;
                ui.heading(match (c.from_anki, lists.is_empty()) {
                    (true, true) => "Known from Anki".to_owned(),
                    (true, false) => format!("Known from Anki + {lists}"),
                    (false, _) => format!("Known from {lists}"),
                });
                    let counts = [
                        ("Unique characters you know", &c.unique_chars),
                        ("Unique words you know", &c.unique_words),
                    ];
                    let mut tiles = Vec::new();
                    for (index, (title, k)) in counts.into_iter().enumerate() {
                        let mut tile = Tile::new(title, RichText::new(fmt_int(k.known)),
                            format!(
                                "{:.1}% of {} · {} unknown",
                                k.percent(),
                                fmt_int(k.total),
                                fmt_int(k.not_known())
                            ),
                        );
                        if index == 1 && skip_hapax {
                            tile = tile.hover("Single-occurrence words are left out.");
                        }
                        tiles.push(tile);
                    }
                    let rw = &c.running_words;
                    let unknown = rw.not_known();
                    let hapax_note = if c.hapax_left_out > 0 {
                        format!(
                            "Single-occurrence words left out (Settings, {GEAR}): {}.\n\n",
                            fmt_int(c.hapax_left_out),
                        )
                    } else {
                        String::new()
                    };
                    let running_text = hapax_note + &format!(
                        "{word_counts}\n\nYou know {} of {}. The calculation excludes {} occurrences of names (your saved names and the most likely suggestions). \
                         You know {:.1}% of the characters, counting repeats.",
                        fmt_int(rw.known),
                        plural(rw.total, "word occurrence"),
                        fmt_int(c.name_tokens),
                        c.running_chars.percent()
                    );
                    let explain_running = |ui: &mut egui::Ui| {
                        ui.label(icons::rich(ui, &running_text));
                    };
                    tiles.push(Tile::new(
                        "Words known (with repeats)",
                        RichText::new(format!("{:.1}%", rw.percent())),
                        if unknown > 0 {
                            format!("1 unknown word in every {:.1}", rw.total as f64 / unknown as f64)
                        } else {
                            "no unknown words".to_owned()
                        },
                    ).info(&explain_running));
                    // Writing style counts as a share of words known (Settings).
                    let counted = rw.percent() - style_off;
                    let d = Difficulty::from_percent(counted);
                    let styled = style_off.abs() >= 0.05;
                    let mut sub = d.description().to_owned();
                    if let Some((value, _)) = &style_info {
                        sub.push_str(&format!("\nWriting style {value}"));
                        if styled {
                            sub.push_str(&format!(" · counts as {counted:.1}% known"));
                        }
                    }
                    let explain = |ui: &mut egui::Ui| {
                        if let Some((_, hover)) = &style_info {
                            ui.label(hover);
                            if styled {
                                ui.label(icons::rich(ui, format!(
                                    "You know {:.1}% of the words. Writing style adjusts this by {}{:.1} percentage points for a difficulty estimate of {counted:.1}% (weight in Settings, {GEAR}).",
                                    rw.percent(),
                                    if style_off > 0.0 { "−" } else { "+" },
                                    style_off.abs()
                                )));
                            }
                            ui.label(icons::rich(ui, RichText::new(STYLE_HOVER).weak().small()));
                            ui.separator();
                        }
                        ui.label("Estimated from the share of words you know, counting repeats and adjusting for writing style when enabled.");
                        egui::Grid::new("difficulty-bands").spacing([16.0, 2.0]).show(ui, |ui| {
                            let mut upper = None;
                            for (min, band) in Difficulty::BANDS
                                .iter()
                                .copied()
                                .chain([(0.0, Difficulty::VeryHard)])
                            {
                                let text = RichText::new(band.label()).color(difficulty_color(band));
                                ui.label(if band == d { text.strong() } else { text });
                                ui.label(match upper {
                                    None => format!("{min:.0}% or more"),
                                    Some(u) if min == 0.0 => format!("under {u:.0}%"),
                                    Some(u) => format!("{min:.0} – {u:.0}%"),
                                });
                                ui.end_row();
                                upper = Some(min);
                            }
                        });
                        ui.label(
                            RichText::new(
                                "These are estimates. Words you know but haven't recorded in the app can make a book look harder than it is. \
                                 The app uses 95% as a guide for basic comprehension and 98% for comfortable reading (Laufer 1989, Hu & Nation 2000).",
                            )
                            .weak()
                            .small(),
                        );
                    };
                    tiles.push(Tile::new(
                        if korean { "Difficulty for you (provisional)" } else { "Difficulty for you" },
                        RichText::new(d.label()).color(difficulty_color(d)),
                        sub.replace('\n', " · "),
                    ).info(&explain));
                    tile_grid(ui, tiles);
                let anki_part = format!(
                    "on a young or mature card in your selected decks ({}, {})",
                    plural(c.anki.words.known(), "word"),
                    plural(c.anki.chars.known(), "character"),
                );
                let list_part = format!(
                    "in {} ({}{})",
                    lists,
                    plural(c.listed.words, "word"),
                    if c.from_anki {
                        format!(", {} not already known from Anki", fmt_int(c.listed.new_words))
                    } else {
                        String::new()
                    }
                );
                let known_def = match (c.from_anki, lists.is_empty()) {
                    (true, true) => anki_part,
                    (true, false) => format!("{anki_part}, or {list_part}"),
                    (false, _) => list_part,
                };
                ui.label(icons::rich(
                    ui,
                    RichText::new(format!(
                        "Known = {known_def}. A character is known if it appears in a known word. Click {INFO} on the last two tiles for details."
                    ))
                    .weak(),
                ));
                ui.add_space(10.0);
            }

            let cols_w = ui.available_width();
            ui.allocate_ui(egui::vec2(cols_w, 0.0), |ui| {
            ui.columns(2, |cols| {
                let ui = &mut cols[0];
                section_card(ui, "Composition", |ui| {
                egui::Grid::new("comp").striped(true).num_columns(2).spacing([24.0, 4.0]).show(ui, |ui| {
                    let rows: [(&str, u64); 10] = [
                        ("All non-whitespace characters", r.nonspace_total),
                        ("  Chinese characters", r.han_total),
                        ("  Punctuation", r.punctuation),
                        ("  Other letters (Latin, kana…)", r.letters),
                        ("  Digits", r.digits),
                        ("  Symbols / emoji", r.symbols),
                        ("  Private-use (unreadable)", r.private_use),
                        ("  Decode errors (U+FFFD)", r.replacement),
                        ("Non-Chinese words (total)", r.foreign_words_total),
                        ("Numbers", r.numbers),
                    ];
                    for (k, v) in rows {
                        ui.label(k);
                        ui.label(fmt_int(v));
                        ui.end_row();
                    }
                    ui.label("Non-Chinese words (unique)");
                    ui.label(fmt_int(r.foreign_words_unique as u64));
                    ui.end_row();
                });
                });
                section_card(ui, "Structure", |ui| {
                egui::Grid::new("struct").striped(true).num_columns(2).spacing([24.0, 4.0]).show(ui, |ui| {
                    ui.label("Paragraphs");
                    ui.label(fmt_int(r.paragraphs));
                    ui.end_row();
                    ui.label("Sentences");
                    ui.label(fmt_int(r.sentences));
                    ui.end_row();
                    ui.label("Avg. sentence length");
                    ui.label(format!("{:.1} characters", r.avg_sentence_han));
                    ui.end_row();
                    ui.label("Avg. paragraph length");
                    ui.label(format!("{:.1} characters", r.avg_paragraph_han));
                    ui.end_row();
                    ui.label("Avg. word length");
                    ui.label(format!("{:.2} characters", r.avg_word_len));
                    ui.end_row();
                    ui.label("Reading time");
                    ui.horizontal(|ui| {
                        let default = default_cpm;
                        let mins = r.han_total as f64 / self.cpm.unwrap_or(default) as f64;
                        ui.label(format!("{}h {:02}m at", (mins / 60.0) as u64, (mins % 60.0) as u64));
                        speed_input(ui, &mut self.cpm, default, 1.0..=2000.0, 5.0, " chars/min");
                    });
                    ui.end_row();
                    if let Some(id) = self.report_id.as_deref() {
                        let cpm = self.cpm.unwrap_or(default_cpm);
                        let by_hand = self.settings.cpm_by_hand || self.cpm.is_some();
                        library_reading::book_rows(ui, id, r.han_total, cpm, by_hand);
                    }
                });
                });

                let ui = &mut cols[1];
                section_card(ui, "Coverage", |ui| {
                ui.label(RichText::new("How many unique characters or words account for each percentage of the text, starting with the most frequent.").weak());
                egui::Grid::new("cov").striped(true).num_columns(3).spacing([32.0, 4.0]).show(ui, |ui| {
                    ui.strong("Coverage");
                    ui.strong("Characters");
                    ui.strong("Words");
                    ui.end_row();
                    for (c, w) in r.char_coverage.iter().zip(&r.word_coverage) {
                        ui.label(format!("{}%", c.percent));
                        ui.label(fmt_int(c.items as u64));
                        ui.label(fmt_int(w.items as u64));
                        ui.end_row();
                    }
                });
                });
                section_card(ui, "Word length (including repeats)", |ui| {
                let total = r.words_total.max(1) as f32;
                for (i, n) in r.word_length_tokens.iter().enumerate() {
                    let label = if i == 4 { "5+ chars".to_owned() } else { format!("{} char{}", i + 1, if i == 0 { "" } else { "s" }) };
                    share_bar(ui, &label, *n as f32 / total);
                }
                });
            });
            });
        });
        if self.package_dialog {
            let mut open = true;
            palette::popup_window(&ctx, "Book audio package")
                .id(egui::Id::unique("package-dialog"))
                .collapsible(false)
                .default_size([420.0, 236.0])
                .min_height(220.0_f32.min(palette::popup_max_inner(&ctx, palette::popup_bounds(&ctx)).y))
                .pivot(egui::Align2::CENTER_CENTER)
                .default_pos(palette::popup_bounds(&ctx).center())
                .open(&mut open).show(&ctx, |ui| {
                    ui.add(egui::Label::new(RichText::new(title).strong()).truncate()).on_hover_text(title);
                    ui.checkbox(&mut self.transfer.include_book, format!("Include the {} in the package", r.format));
                    ui.weak("An audio-only package needs a matching copy of the book on the destination device.");
                    ui.horizontal(|ui| {
                        if ui.add_enabled(!self.transfer.busy(), egui::Button::new("Save package…")).clicked() {
                            export_hbook = true;
                            self.package_dialog = false;
                        }
                        if ui.button("Cancel").clicked() { self.package_dialog = false; }
                    });
                });
            self.package_dialog &= open;
        }
        if analysis != (self.segmenter, self.book_input) {
            let extract = analysis.1 != self.book_input;
            (self.segmenter, self.book_input) = analysis;
            if extract && let Some(id) = &self.book_id {
                self.settings.set_inputs_for(id, self.book_input);
                if let Err(e) = self.settings.save() {
                    self.set_error("settings", e);
                }
            }
            self.rerun(&ctx, extract);
        }
        if export_hbook && let Some(path) = self.path.clone() {
            self.choose_book_export(path, traditional_variant, &ctx);
        }
        if save_image {
            self.export_image(&ctx, png_report::ImageExport::Book);
        }
        if export_audiobook && let Some(path) = self.path.clone() {
            let cover = self.book.as_ref().and_then(|book| book.cover.clone());
            self.audiobook = Some(reader::Audiobook::new(
                path,
                self.report_id.as_deref(),
                traditional_variant,
                cover,
                &ctx,
            ));
        }
        if read_book && let Some(path) = self.path.clone() {
            let traditional = self
                .report
                .as_ref()
                .is_some_and(|r| r.variant == Variant::Traditional);
            match reader::Reader::open(&path, self.report_id.as_deref(), traditional, &ctx) {
                Ok(r) => self.reader = Some(r),
                Err(e) => self.set_error("reader", e),
            }
        }
    }

    /// The Characters table's rows (indexes into `char_freq`), filtered and
    /// sorted; made again only when the report, the filters or the sort change.
    fn char_rows(&mut self) -> Arc<Vec<usize>> {
        let key = RowsKey {
            generation: self.report_gen,
            filter: self.char_filter.clone(),
            known: self.anki_filter,
            sort: self.char_sort,
        };
        if let Some((k, rows)) = &self.char_rows
            && *k == key
        {
            return rows.clone();
        }
        let r = self.report.as_ref().unwrap();
        let status = r.anki.as_ref().map(|c| &c.char_status);
        // Folded counts list a character once, as the book writes it: 说
        // finds 說 there.
        let fold = |c: char| anki::fold_char(c, r.chars_folded);
        let f: Vec<char> = key
            .filter
            .chars()
            .filter(|c| !c.is_whitespace())
            .map(fold)
            .collect();
        let mut rows: Vec<usize> = (0..r.char_freq.len())
            .filter(|&i| f.is_empty() || f.contains(&fold(r.char_freq[i].0)))
            .filter(|&i| status.is_none_or(|s| key.known.matches(s[i])))
            .collect();
        sort_char_rows(
            &mut rows,
            &r.char_freq,
            &self.char_cum,
            status.map(Vec::as_slice),
            key.sort,
        );
        let rows = Arc::new(rows);
        self.char_rows = Some((key, rows.clone()));
        rows
    }

    fn char_table(&mut self, ui: &mut egui::Ui) {
        {
            let r = self.report.as_ref().unwrap();
            ui.horizontal_wrapped(|ui| {
                ui.label("Filter:");
                let f = ui.add(
                    egui::TextEdit::singleline(&mut self.char_filter)
                        .hint_text("characters to find")
                        .desired_width(200.0),
                );
                let f = match self.shortcuts.text(ui.ctx(), Action::Filter) {
                    Some(k) => f.on_hover_text(k),
                    None => f,
                };
                Self::focus_filter_box(&mut self.focus_filter, ui, &f, &self.char_filter);
                anki_filter_combo(
                    ui,
                    &mut self.anki_filter,
                    r.anki.as_ref().map(|c| c.from_anki),
                );
            });
        }
        let rows = self.char_rows();
        let r = self.report.as_ref().unwrap();
        ui.label(format!(
            "{} of {}",
            fmt_int(rows.len() as u64),
            plural(r.char_freq.len() as u64, "unique character")
        ));
        if rows.is_empty() {
            ui.weak("No characters match the filters.");
        }
        let status = r.anki.as_ref().map(|c| &c.char_status);
        let total = r.han_total.max(1) as f64;
        let sort_now = self.char_sort;
        let mut sort = None;
        egui::ScrollArea::horizontal()
            .id_salt("char-table-hscroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let fit = palette::fitter(ui);
                TableBuilder::new(ui)
                    // Cells otherwise inherit the top-down layout: text sits at the row top.
                    .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
                    .striped(true)
                    .column(Column::exact(fit(70.0)))
                    .column(Column::exact(fit(70.0)))
                    .column(Column::exact(fit(100.0)))
                    .column(Column::exact(fit(90.0)))
                    .column(Column::exact(fit(130.0)))
                    .column(Column::exact(if status.is_some() {
                        fit(100.0)
                    } else {
                        0.0
                    }))
                    .column(Column::remainder().at_least(100.0))
                    .header(fit(24.0), |mut h| {
                        let heads: [SortHead<'_, CharCol>; 7] = [
                            (
                                "Rank",
                                Some((CharCol::Rank, false)),
                                "By frequency, most frequent first",
                            ),
                            ("Char", Some((CharCol::Char, false)), "By code point"),
                            (
                                "Count",
                                Some((CharCol::Count, true)),
                                "By occurrences, most frequent first",
                            ),
                            (
                                "%",
                                Some((CharCol::Percent, true)),
                                "Share of all Chinese characters",
                            ),
                            (
                                "Cumulative %",
                                Some((CharCol::Cumulative, true)),
                                "Cumulative share of Chinese characters",
                            ),
                            (
                                if status.is_some() { "Status" } else { "" },
                                status.map(|_| (CharCol::Status, false)),
                                "Least known first, then by frequency",
                            ),
                            (
                                "Code point",
                                Some((CharCol::CodePoint, false)),
                                "By Unicode code point",
                            ),
                        ];
                        for (t, c, hover) in heads {
                            h.col(|ui| match c {
                                Some((c, first_desc)) => {
                                    if let Some(s) =
                                        sort_header(ui, t, hover, c, sort_now, first_desc)
                                    {
                                        sort = Some(s);
                                    }
                                }
                                None => {
                                    ui.strong(t);
                                }
                            });
                        }
                    })
                    .body(|body| {
                        body.rows(fit(26.0), rows.len(), |mut row| {
                            let i = rows[row.index()];
                            let (c, n) = r.char_freq[i];
                            row.col(|ui| {
                                ui.label((i + 1).to_string());
                            });
                            row.col(|ui| {
                                ui.label(RichText::new(c.to_string()).size(20.0));
                            });
                            row.col(|ui| {
                                ui.label(fmt_int(n as u64));
                            });
                            row.col(|ui| {
                                ui.label(format!("{:.3}", n as f64 * 100.0 / total));
                            });
                            row.col(|ui| {
                                ui.label(format!("{:.2}", self.char_cum[i]));
                            });
                            row.col(|ui| {
                                if let Some(s) = status {
                                    ui.label(status_text(
                                        s[i],
                                        r.anki.as_ref().is_some_and(|c| c.from_anki),
                                    ));
                                }
                            });
                            row.col(|ui| {
                                ui.monospace(format!("U+{:04X}", c as u32));
                            });
                        });
                    });
            });
        if let Some(s) = sort {
            self.char_sort = s;
        }
    }

    /// The Words table's rows (indexes into `word_freq`), as [`Self::char_rows`].
    fn word_rows(&mut self) -> Arc<Vec<usize>> {
        let key = RowsKey {
            generation: self.report_gen,
            filter: self.word_filter.trim().to_owned(),
            known: self.anki_filter,
            sort: self.word_sort,
        };
        let learned_only = self.tab == Tab::ReadWords;
        if let Some((k, learned, rows)) = &self.word_rows
            && *k == key
            && *learned == learned_only
        {
            return rows.clone();
        }
        let r = self.report.as_ref().unwrap();
        let status = r.anki.as_ref().map(|c| &c.word_status);
        let f = key.filter.as_str();
        let fold = self.anki.settings.match_across_scripts;
        let learned = learned_only.then(|| {
            self.known
                .settings
                .sourced_words(fold)
                .filter(|(source, _)| *source == known::WordSource::Reading)
                .map(|(_, w)| anki::fold(w, fold))
                .collect::<HashSet<_>>()
        });
        let folded = self
            .anki
            .settings
            .match_across_scripts
            .then(|| anki::fold(f, true));
        let mut rows: Vec<usize> = (0..r.word_freq.len())
            .filter(|&i| {
                let w = &r.word_freq[i].0;
                f.is_empty()
                    || w.contains(f)
                    || folded
                        .as_ref()
                        .is_some_and(|f| anki::fold(w, true).contains(f))
            })
            .filter(|&i| status.is_none_or(|s| key.known.matches(s[i])))
            .collect();
        if let Some(learned) = learned {
            rows.retain(|&i| learned.contains(&anki::fold(&r.word_freq[i].0, fold)));
        }
        sort_word_rows(
            &mut rows,
            &r.word_freq,
            &self.word_cum,
            status.map(Vec::as_slice),
            key.sort,
        );
        let rows = Arc::new(rows);
        self.word_rows = Some((key, learned_only, rows.clone()));
        rows
    }

    fn word_table(&mut self, ui: &mut egui::Ui) {
        /// Row height of the Words table.
        const ROW_H: f32 = 26.0;
        {
            let r = self.report.as_ref().unwrap();
            ui.horizontal_wrapped(|ui| {
                ui.label("Filter:");
                let f = ui.add(
                    egui::TextEdit::singleline(&mut self.word_filter)
                        .hint_text("substring")
                        .desired_width(200.0),
                );
                let f = match self.shortcuts.text(ui.ctx(), Action::Filter) {
                    Some(k) => f.on_hover_text(k),
                    None => f,
                };
                Self::focus_filter_box(&mut self.focus_filter, ui, &f, &self.word_filter);
                anki_filter_combo(ui, &mut self.anki_filter, r.anki.as_ref().map(|c| c.from_anki));
                let mut learned = self.tab == Tab::ReadWords;
                if ui.checkbox(&mut learned, "Learned from reading")
                    .on_hover_text("Only show words counted as known through reading. Manage them under Vocabulary.")
                    .changed() {
                    self.tab = if learned { Tab::ReadWords } else { Tab::Words };
                }
                let mark = self.shortcuts.text(ui.ctx(), Action::MarkKnown);
                let copy = shortcuts::display(
                    ui.ctx(),
                    egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::C),
                );
                ui.label(
                    RichText::new(match mark {
                        Some(m) => format!("↑ ↓ select a word · {m} marks it known or unmarks it · {copy} copies it"),
                        None => format!("↑ ↓ select a word · {copy} copies it"),
                    })
                    .weak(),
                );
            });
        }
        let rows = self.word_rows();
        let r = self.report.as_ref().unwrap();
        ui.label(format!(
            "{} of {}",
            fmt_int(rows.len() as u64),
            plural(r.word_freq.len() as u64, "unique word")
        ));
        if rows.is_empty() {
            ui.weak("No words match the filters.");
        }
        let status = r.anki.as_ref().map(|c| &c.word_status);
        let total = r.words_total.max(1) as f64;
        let korean = r.segmenter.is_korean();
        let marked = if korean {
            &self.known.korean_marked
        } else {
            &self.known.marked_set
        };
        let sort_now = self.word_sort;
        let mut sort = None;
        // (word, mark) from a +/− click or A, applied after the table.
        let mut toggle: Option<(String, bool)> = None;
        // A on a word known from Anki or a list: why nothing happened.
        let mut note: Option<String> = None;

        // The selection's row in the filtered list (O(1) fast path via last position).
        let word_of = |p: usize| &r.word_freq[rows[p]].0;
        let mut pos = self.word_sel.as_ref().and_then(|sel| {
            if self.word_sel_pos < rows.len() && word_of(self.word_sel_pos) == sel {
                Some(self.word_sel_pos)
            } else {
                (0..rows.len()).find(|&p| word_of(p) == sel)
            }
        });
        let refill = std::mem::take(&mut self.word_sel_refill);
        if pos.is_none() && refill && !rows.is_empty() {
            pos = Some(self.word_sel_pos.min(rows.len() - 1));
        }
        // Keys, unless the filter box is being typed in.
        let mut moved = false;
        if !ui.ctx().egui_wants_keyboard_input()
            && !Win::ALL.into_iter().any(|w| self.win_open(w))
            && !rows.is_empty()
        {
            let last = rows.len() - 1;
            let page = ((ui.available_height() / palette::fit(ui, ROW_H)) as isize - 2).max(1);
            let (home, end, steps, copy) = ui.input_mut(|i| {
                use egui::{Key, Modifiers};
                let mut n = |key| i.count_and_consume_key(Modifiers::NONE, key) as isize;
                let steps = n(Key::ArrowDown) - n(Key::ArrowUp)
                    + page * (n(Key::PageDown) - n(Key::PageUp));
                let (home, end) = (n(Key::Home) > 0, n(Key::End) > 0);
                // Ctrl+C arrives as a copy event, not a key.
                let before = i.events.len();
                i.events.retain(|e| !matches!(e, egui::Event::Copy));
                (home, end, steps, i.events.len() < before)
            });
            let mark = self.shortcuts.consume(ui.ctx(), Action::MarkKnown);
            let mut target = pos;
            if home {
                target = Some(0);
            }
            if end {
                target = Some(last);
            }
            // With nothing selected, the first step selects the top row.
            if steps != 0 {
                target = Some(match target {
                    None => 0,
                    Some(p) => (p as isize + steps).clamp(0, last as isize) as usize,
                });
            }
            if home || end || steps != 0 {
                pos = target;
                moved = true;
                // The scroll to the row happens next frame; egui only draws on input.
                ui.ctx().request_repaint();
                // egui also moves keyboard focus between widgets with the
                // arrows (after a click on a tab or +/−); the list has them.
                ui.memory_mut(|m| {
                    if let Some(id) = m.focused() {
                        m.surrender_focus(id);
                    }
                });
            }
            if mark && let Some(p) = pos {
                let (i, w) = (rows[p], word_of(p));
                if marked.contains(w.as_str()) {
                    toggle = Some((w.clone(), false));
                } else if let Some(st) = status.map(|s| s[i]).filter(|s| s.is_known()) {
                    let from = if st == Status::Listed {
                        "a ticked level, a word list or a book read"
                    } else {
                        "Anki"
                    };
                    note = Some(format!(
                        "{} is known from {from}; {} only unmarks words you marked",
                        w,
                        self.shortcuts
                            .text(ui.ctx(), Action::MarkKnown)
                            .unwrap_or_default()
                    ));
                } else {
                    toggle = Some((w.clone(), true));
                }
            }
            if copy && let Some(p) = pos {
                let w = word_of(p);
                ui.ctx().copy_text(w.to_owned());
                note = Some(format!("Copied {w}"));
            }
        }
        // Clicking a row also selects it (below).
        let mut clicked: Option<usize> = None;

        egui::ScrollArea::horizontal()
            .id_salt("word-table-hscroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let fit = palette::fitter(ui);
                let mut table = TableBuilder::new(ui)
                    // Cells otherwise inherit the top-down layout: text sits at the row top.
                    .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
                    .striped(true)
                    .sense(egui::Sense::click())
                    .column(Column::exact(fit(70.0)))
                    .column(Column::exact(fit(30.0)))
                    // Long words are cut off at its edge; drag it wider to see them.
                    .column(
                        Column::initial(fit(200.0))
                            .at_least(100.0)
                            .resizable(true)
                            .clip(true),
                    )
                    .column(Column::exact(fit(100.0)))
                    .column(Column::exact(fit(90.0)))
                    .column(Column::exact(fit(130.0)))
                    .column(Column::exact(if status.is_some() {
                        fit(100.0)
                    } else {
                        0.0
                    }))
                    .column(Column::remainder().at_least(80.0));
                if korean {
                    table = table.column(Column::exact(fit(100.0)));
                }
                if moved && let Some(p) = pos {
                    table = table.scroll_to_row(p, None);
                }
                table
                    .header(fit(24.0), |mut h| {
                        let heads: [SortHead<'_, WordCol>; 8] = [
                            (
                                "Rank",
                                Some((WordCol::Rank, false)),
                                "By frequency, most frequent first",
                            ),
                            ("", None, ""),
                            (
                                "Word",
                                Some((WordCol::Word, false)),
                                "Alphabetically, by code point",
                            ),
                            (
                                "Count",
                                Some((WordCol::Count, true)),
                                "By occurrences, most frequent first",
                            ),
                            (
                                "%",
                                Some((WordCol::Percent, true)),
                                "Share of all words, counting repeats",
                            ),
                            (
                                "Cumulative %",
                                Some((WordCol::Cumulative, true)),
                                "Share of all words up to and including this row, counting repeats",
                            ),
                            (
                                if status.is_some() { "Status" } else { "" },
                                status.map(|_| (WordCol::Status, false)),
                                "Least known first, then by frequency",
                            ),
                            (
                                "Length",
                                Some((WordCol::Length, true)),
                                "Longest first, then by frequency",
                            ),
                        ];
                        for (t, c, hover) in heads {
                            h.col(|ui| match c {
                                Some((c, first_desc)) => {
                                    if let Some(s) =
                                        sort_header(ui, t, hover, c, sort_now, first_desc)
                                    {
                                        sort = Some(s);
                                    }
                                }
                                None => {
                                    ui.strong(t);
                                }
                            });
                        }
                        if korean {
                            h.col(|ui| {
                                ui.strong("Curriculum").on_hover_text(
                                    "National Institute of Korean Language vocabulary levels",
                                );
                            });
                        }
                    })
                    .body(|body| {
                        body.rows(fit(ROW_H), rows.len(), |mut row| {
                            let i = rows[row.index()];
                            let (w, n) = &r.word_freq[i];
                            row.set_selected(pos == Some(row.index()));
                            row.col(|ui| {
                                ui.label((i + 1).to_string());
                            });
                            row.col(|ui| {
                                let is_known = status.is_some_and(|s| s[i].is_known());
                                if marked.contains(w.as_str()) {
                            if ui
                                .small_button("−")
                                .on_hover_text("You marked this word known. Click to unmark it.")
                                .clicked()
                            {
                                toggle = Some((w.clone(), false));
                            }
                        } else if !is_known
                            && ui
                                .small_button("+")
                                .on_hover_text(
                                    "Mark as known (added to your known words, kept between runs)",
                                )
                                .clicked()
                        {
                            toggle = Some((w.clone(), true));
                        }
                            });
                            row.col(|ui| {
                                ui.label(RichText::new(w).size(18.0));
                            });
                            row.col(|ui| {
                                ui.label(fmt_int(*n as u64));
                            });
                            row.col(|ui| {
                                ui.label(format!("{:.3}", *n as f64 * 100.0 / total));
                            });
                            row.col(|ui| {
                                ui.label(format!("{:.2}", self.word_cum[i]));
                            });
                            row.col(|ui| {
                                if let Some(s) = status {
                                    ui.label(status_text(
                                        s[i],
                                        r.anki.as_ref().is_some_and(|c| c.from_anki),
                                    ));
                                }
                            });
                            row.col(|ui| {
                                ui.label(w.chars().count().to_string());
                            });
                            if korean {
                                row.col(|ui| {
                                    if let Some(level) = hanstat::korean::curriculum_level(w) {
                                        ui.label(format!("Level {level}"));
                                    } else {
                                        ui.weak("Ungraded");
                                    }
                                });
                            }
                            if row.response().clicked() {
                                clicked = Some(row.index());
                            }
                        });
                    });
            });
        if clicked.is_some() {
            pos = clicked;
        }
        if let Some(p) = pos {
            self.word_sel = Some(word_of(p).clone());
            self.word_sel_pos = p;
        }
        if let Some(s) = sort {
            self.word_sort = s;
        }
        if toggle.is_some() {
            // If the word leaves the list ("Unknown"), the next one takes its place.
            self.word_sel_refill = true;
        }
        if let Some(m) = note {
            self.toast = Some((m, ui.input(|i| i.time) + 4.0));
        }
        if let Some((w, on)) = toggle {
            self.mark_known(&w, on, ui);
        }
    }

    /// Mark `w` known (or unmark it) from the Words or Suggested words tab.
    fn mark_known(&mut self, w: &str, on: bool, ui: &egui::Ui) {
        if self
            .report
            .as_ref()
            .is_some_and(|r| r.segmenter.is_korean())
        {
            if self.known.settings.mark_korean(w, on) {
                self.known_changed(ui.ctx());
            }
            return;
        }
        if !self.known.settings.set_marked(w, on) {
            return;
        }
        // Fast path when marking a word known: add the single word in place to
        // `known.merged` instead of cloning and re-applying all Anki/HSK/read
        // books from scratch on every `A` press.
        if on
            && let Some(m) = &mut self.known.merged
            && self.known.merged_from.as_ref().is_some_and(|f| {
                f.match_across_scripts == self.anki.settings.match_across_scripts
                    && f.anki.as_ref().map(Arc::as_ptr)
                        == self
                            .anki
                            .knowledge
                            .as_ref()
                            .filter(|_| self.anki.settings.enabled)
                            .map(Arc::as_ptr)
            })
        {
            let k = Arc::make_mut(m);
            k.add_listed(std::iter::once(w), self.known.settings.label());
            if let Some(f) = &mut self.known.merged_from {
                f.known = self.known.settings.clone();
            }
            Arc::make_mut(&mut self.known.marked_set).insert(w.to_owned());
        }
        let shown = w;
        let msg = if on {
            format!("Marked {shown} as known")
        } else {
            format!("Unmarked {shown}")
        };
        self.toast = Some((msg, ui.input(|i| i.time) + 3.0));
        self.known_changed(ui.ctx());
    }

    fn sections(&mut self, ui: &mut egui::Ui) {
        let mut changed = false;
        ui.horizontal_wrapped(|ui| {
            ui.label("Untick sections to exclude them (cover, copyright, TOC, ads…).");
            if ui.button("Include all").clicked() {
                self.included.iter_mut().for_each(|x| *x = true);
                changed = true;
            }
            if ui.button("Defaults").clicked()
                && let Some(b) = &self.book
            {
                self.included = b.sections.iter().map(|s| s.default_included()).collect();
                changed = true;
            }
        });
        let r = self.report.as_ref().unwrap();
        let n = r.sections.len();
        let sort_now = self.section_sort;
        let rows: Arc<Vec<usize>> = {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            self.report_gen.hash(&mut h);
            self.report_revision.hash(&mut h);
            self.included.hash(&mut h);
            (sort_now.0 as u8, sort_now.1).hash(&mut h);
            let key = h.finish();
            let id = egui::Id::unique("section_sorted_rows");
            if let Some((k, cached)) = ui.ctx().data(|d| d.get_temp::<(u64, Arc<Vec<usize>>)>(id))
                && k == key
            {
                cached
            } else {
                let mut rows: Vec<usize> = (0..n).collect();
                sort_section_rows(&mut rows, &r.sections, &self.included, sort_now);
                let arc = Arc::new(rows);
                ui.ctx().data_mut(|d| d.insert_temp(id, (key, arc.clone())));
                arc
            }
        };
        let mut sort = None;
        let mut toggles: Vec<usize> = Vec::new();
        let check = CHECK.to_string();
        egui::ScrollArea::horizontal()
            .id_salt("sections-table-hscroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let fit = palette::fitter(ui);
                TableBuilder::new(ui)
                    // Cells otherwise inherit the top-down layout: text sits at the row top.
                    .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
                    .striped(true)
                    .column(Column::exact(fit(42.0)))
                    .column(Column::exact(fit(48.0)))
                    .column(
                        Column::initial(fit(300.0))
                            .at_least(120.0)
                            .resizable(true)
                            .clip(true),
                    )
                    .column(Column::exact(fit(84.0)))
                    .column(Column::exact(fit(84.0)))
                    .column(Column::exact(fit(88.0)))
                    .column(Column::exact(fit(80.0)))
                    .column(Column::exact(fit(84.0)))
                    .column(Column::exact(fit(104.0)))
                    .column(Column::exact(fit(92.0)))
                    .header(fit(24.0), |mut h| {
                        let heads: [SortHead<'_, SectionCol>; 10] = [
                            (
                                &check,
                                Some((SectionCol::Included, true)),
                                "Whether the section is included",
                            ),
                            (
                                "#",
                                Some((SectionCol::Index, false)),
                                "Reading order in the book",
                            ),
                            (
                                "Section",
                                Some((SectionCol::Label, false)),
                                "Alphabetically by section title",
                            ),
                            ("Kind", Some((SectionCol::Kind, false)), "By section kind"),
                            (
                                "Chars",
                                Some((SectionCol::Chars, true)),
                                "Chinese characters in the section",
                            ),
                            (
                                "Unique",
                                Some((SectionCol::UniqueChars, true)),
                                "Unique Chinese characters in the section",
                            ),
                            (
                                "New",
                                Some((SectionCol::NewChars, true)),
                                "Chinese characters first met in this section",
                            ),
                            (
                                "Words",
                                Some((SectionCol::Words, true)),
                                "Chinese words in the section",
                            ),
                            (
                                "Unique w.",
                                Some((SectionCol::UniqueWords, true)),
                                "Unique Chinese words in the section",
                            ),
                            (
                                "New w.",
                                Some((SectionCol::NewWords, true)),
                                "Chinese words first met in this section",
                            ),
                        ];
                        for (t, c, hover) in heads {
                            h.col(|ui| match c {
                                Some((c, first_desc)) => {
                                    if let Some(s) =
                                        sort_header(ui, t, hover, c, sort_now, first_desc)
                                    {
                                        sort = Some(s);
                                    }
                                }
                                None => {
                                    ui.strong(t);
                                }
                            });
                        }
                    })
                    .body(|body| {
                        body.rows(fit(24.0), rows.len(), |mut row| {
                            let i = rows[row.index()];
                            let s = &r.sections[i];
                            row.col(|ui| {
                                let mut v = self.included[i];
                                if ui.checkbox(&mut v, "").changed() {
                                    toggles.push(i);
                                }
                            });
                            row.col(|ui| {
                                ui.label(fmt_int((i + 1) as u64));
                            });
                            row.col(|ui| {
                                let t = RichText::new(&s.label);
                                ui.label(if self.included[i] {
                                    t
                                } else {
                                    t.weak().strikethrough()
                                });
                            });
                            row.col(|ui| {
                                ui.label(match s.kind {
                                    SectionKind::Body => "",
                                    SectionKind::Nav => "TOC",
                                    SectionKind::NonLinear => "non-linear",
                                    SectionKind::FrontMatter => "front",
                                });
                            });
                            let dash = |o: Option<usize>| {
                                o.map(|v| fmt_int(v as u64)).unwrap_or_else(|| "–".into())
                            };
                            let values = [
                                fmt_int(s.han),
                                fmt_int(s.unique_han as u64),
                                dash(s.new_han),
                                fmt_int(s.words),
                                fmt_int(s.unique_words as u64),
                                dash(s.new_words),
                            ];
                            for v in values {
                                row.col(|ui| {
                                    ui.label(v);
                                });
                            }
                        });
                    });
            });
        if let Some(s) = sort {
            self.section_sort = s;
        }
        for i in toggles {
            self.included[i] = !self.included[i];
            changed = true;
        }
        if changed {
            self.rebuild_report(ui.ctx());
        }
    }

    fn suggestions_tab(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let korean = self
            .report
            .as_ref()
            .is_some_and(|r| r.segmenter.is_korean());
        let saved_names = self.names_for(korean).len() as u64;
        ui.horizontal_wrapped(|ui| {
            ui.label("Review suggested names. Saved terms count as one word and are excluded from difficulty in every book.")
                .on_hover_text("Preselected suggestions are already excluded from this book’s difficulty. Saving them also tells the analyser to count each name as one word.");
            if ui.button("Manage names & terms…").clicked() {
                self.open_vocabulary(Vocabulary::Names, ctx);
            }
        });
        let Some(cands) = &self.suggestions else {
            ui.horizontal(|ui| {
                palette::spinner(ui);
                ui.label("Looking for names in this book…");
            });
            return;
        };
        let n_sel = self.selected.len();
        let mut apply = false;
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(
                    n_sel > 0 && self.job.is_none(),
                    egui::Button::new(icons::rich(
                        ui,
                        format!("{CHECK} Add to names & terms ({n_sel})"),
                    )),
                )
                .on_hover_text("Add the ticked words to your names and analyse the book again")
                .on_disabled_hover_text(
                    "Tick some words, and wait for any running analysis to finish",
                )
                .clicked()
            {
                apply = true;
            }
            if ui.button("Tick best guesses").clicked() {
                self.selected = cands
                    .iter()
                    .filter(|c| c.recommended)
                    .map(|c| c.word.clone())
                    .collect();
            }
            if ui.button("Untick all").clicked() {
                self.selected.clear();
            }
            let guesses = cands.iter().filter(|c| c.recommended).count() as u64;
            ui.label(format!(
                "{} best {}{}",
                fmt_int(guesses),
                if guesses == 1 { "guess" } else { "guesses" },
                if saved_names == 0 {
                    String::new()
                } else {
                    format!(" · {} added", plural(saved_names, "name"))
                }
            ));
            ui.checkbox(&mut self.suggest_details, "Show details")
                .on_hover_text(
                    "Show how closely the parts of each suggested name go together and how varied its surroundings are.",
                );
            info_button(ui, |ui| {
                egui::Grid::new("suggest-columns")
                    .num_columns(2)
                    .spacing([12.0, 4.0])
                    .show(ui, |ui| {
                        for (t, d) in SUGGEST_COLUMNS {
                            ui.strong(t);
                            ui.label(d);
                            ui.end_row();
                        }
                    });
                ui.collapsing("How the scores are calculated", |ui| {
                    ui.label("Dependency divides the number of times the full name appears by the number of times its rarer part appears. The lowest score across all possible splits is shown.");
                    ui.label("Boundary freedom measures the variety of neighbouring characters on each side using entropy (in nats). The lower of the two values is shown.");
                });
            });
        });
        ui.add(
            egui::TextEdit::singleline(&mut self.suggest_filter)
                .hint_text("Filter")
                .desired_width(180.0),
        );
        let query = search::Query::new(&self.suggest_filter);
        let mut toggles: Vec<String> = Vec::new();
        // (word, mark) from a +/− click, applied after the table.
        let mut mark: Option<(String, bool)> = None;
        let marked = if korean {
            &self.known.korean_marked
        } else {
            &self.known.marked_set
        };
        let merged = if korean {
            self.known.korean_merged.as_deref()
        } else {
            self.known.merged.as_deref()
        };
        let sort_now = self.suggest_sort;
        let rows: Arc<Vec<usize>> = {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            cands.as_ptr().hash(&mut h);
            cands.len().hash(&mut h);
            self.selected.len().hash(&mut h);
            // Only matters when sorting by Selected.
            if sort_now.0 == SuggestCol::Selected {
                for w in &self.selected {
                    w.hash(&mut h);
                }
            }
            merged
                .map_or(0usize, |m| m as *const _ as usize)
                .hash(&mut h);
            (sort_now.0 as u8, sort_now.1).hash(&mut h);
            self.suggest_filter.hash(&mut h);
            let key = h.finish();
            let id = egui::Id::unique("suggest_sorted_rows");
            if let Some((k, cached)) = ui.ctx().data(|d| d.get_temp::<(u64, Arc<Vec<usize>>)>(id))
                && k == key
            {
                cached
            } else {
                let mut rows: Vec<usize> = (0..cands.len())
                    .filter(|&i| query.matches([cands[i].word.as_str()]))
                    .collect();
                sort_suggest_rows(&mut rows, cands, &self.selected, merged, sort_now);
                let arc = Arc::new(rows);
                ui.ctx().data_mut(|d| d.insert_temp(id, (key, arc.clone())));
                arc
            }
        };
        ui.label(format!(
            "{} of {}",
            fmt_int(rows.len() as u64),
            plural(cands.len() as u64, "suggestion")
        ));
        if rows.is_empty() {
            ui.weak(if cands.is_empty() {
                "No names found in these sections."
            } else {
                "Nothing matches the filter."
            });
        }
        let mut sort = None;
        let check = CHECK.to_string();
        let details = self.suggest_details;
        egui::ScrollArea::horizontal()
            .id_salt("suggest-table-hscroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
        let fit = palette::fitter(ui);
        TableBuilder::new(ui)
            // Cells otherwise inherit the top-down layout: text sits at the row top.
            .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
            .striped(true)
            .column(Column::exact(42.0))
            .column(Column::exact(30.0))
            .column(Column::exact(fit(150.0)))
            .column(Column::exact(if merged.is_some() { fit(100.0) } else { 0.0 }))
            .column(Column::exact(fit(115.0)))
            .column(Column::exact(fit(110.0)))
            .column(Column::exact(if details { fit(115.0) } else { 0.0 }))
            .column(Column::exact(if details { fit(155.0) } else { 0.0 }))
            .column(Column::remainder().at_least(120.0))
            .header(fit(24.0), |mut h| {
                let heads: [SortHead<'_, SuggestCol>; 9] = [
                    (
                        &check,
                        Some((SuggestCol::Selected, true)),
                        "Ticked: added by Add to names & terms",
                    ),
                    ("", None, ""),
                    (
                        "Word",
                        Some((SuggestCol::Word, false)),
                        "Alphabetically, by code point",
                    ),
                    (
                        if merged.is_some() { "Status" } else { "" },
                        merged.map(|_| (SuggestCol::Status, false)),
                        "Whether you know the word (Anki, the levels and word lists ticked, or marked with +). Least known first.",
                    ),
                    (
                        SUGGEST_COLUMNS[0].0,
                        Some((SuggestCol::Occurrences, true)),
                        SUGGEST_COLUMNS[0].1,
                    ),
                    (
                        SUGGEST_COLUMNS[1].0,
                        Some((SuggestCol::Wrong, true)),
                        SUGGEST_COLUMNS[1].1,
                    ),
                    (
                        if details { SUGGEST_COLUMNS[2].0 } else { "" },
                        details.then_some((SuggestCol::Dependency, true)),
                        SUGGEST_COLUMNS[2].1,
                    ),
                    (
                        if details { SUGGEST_COLUMNS[3].0 } else { "" },
                        details.then_some((SuggestCol::BoundaryFreedom, true)),
                        SUGGEST_COLUMNS[3].1,
                    ),
                    (
                        "Note",
                        Some((SuggestCol::Note, false)),
                        "Best guesses first, then other suggestions, always cut apart, and common words",
                    ),
                ];
                for (t, c, tip) in heads {
                    h.col(|ui| match c {
                        Some((c, first_desc)) => {
                            if let Some(s) = sort_header(ui, t, tip, c, sort_now, first_desc) {
                                sort = Some(s);
                            }
                        }
                        None => {
                            let r = ui.strong(t);
                            if !tip.is_empty() {
                                r.on_hover_text(tip);
                            }
                        }
                    });
                }
            })
            .body(|body| {
                body.rows(fit(26.0), rows.len(), |mut row| {
                    let c = &cands[rows[row.index()]];
                    row.col(|ui| {
                        let mut v = self.selected.contains(&c.word);
                        if ui.checkbox(&mut v, "").changed() {
                            toggles.push(c.word.clone());
                        }
                    });
                    let st = merged.map(|k| k.word(&c.word));
                    row.col(|ui| {
                        if marked.contains(c.word.as_str()) {
                            if ui
                                .small_button("−")
                                .on_hover_text("You marked this word known. Click to unmark it.")
                                .clicked()
                            {
                                mark = Some((c.word.clone(), false));
                            }
                        } else if !st.is_some_and(Status::is_known)
                            && ui
                                .small_button("+")
                                .on_hover_text(
                                    "Mark as known (added to your known words, kept between runs). For a name, tick it and click Add to names & terms instead.",
                                )
                                .clicked()
                        {
                            mark = Some((c.word.clone(), true));
                        }
                    });
                    row.col(|ui| {
                        ui.label(RichText::new(&c.word).size(18.0));
                    });
                    row.col(|ui| {
                        if let Some(s) = st {
                            ui.label(status_text(s, merged.is_some_and(|m| m.from_anki)));
                        }
                    });
                    row.col(|ui| {
                        ui.label(fmt_int(c.occurrences as u64));
                    });
                    row.col(|ui| {
                        ui.label(format!(
                            "{} ({:.0}%)",
                            fmt_int(c.split_occurrences() as u64),
                            c.split_occurrences() as f64 * 100.0 / c.occurrences as f64
                        ));
                    });
                    row.col(|ui| {
                        if details {
                            ui.label(format!("{:.2}", c.dependency));
                        }
                    });
                    row.col(|ui| {
                        if details {
                            ui.label(format!("{:.1}", c.left_entropy.min(c.right_entropy)));
                        }
                    });
                    row.col(|ui| {
                        if c.recommended {
                            ui.label(RichText::new("best guess").color(palette::good()));
                        } else if c.in_dictionary {
                            ui.label(RichText::new("common word").weak())
                                .on_hover_text("This appears in a dictionary (jieba or CC-CEDICT). It may make sense to count it as one word or several.");
                        } else if c.split_occurrences() == c.occurrences {
                            ui.label(RichText::new("always cut apart").weak())
                                .on_hover_text("The analyser always splits this expression. It may be a set phrase or a compound word.");
                        }
                    });
                });
            });
            });
        if let Some(s) = sort {
            self.suggest_sort = s;
        }
        for w in toggles {
            if !self.selected.remove(&w) {
                self.selected.insert(w);
            }
        }
        if let Some((w, on)) = mark {
            self.mark_known(&w, on, ui);
        }
        if apply {
            self.apply_selected(ctx);
        }
    }

    fn notes(&mut self, ui: &mut egui::Ui) {
        let r = self.report.as_ref().unwrap();
        let from_cache = self.prep.as_ref().is_some_and(|p| p.cached);
        egui::ScrollArea::both()
            .id_salt("notes-scroll")
            .auto_shrink(false)
            .show(ui, |ui| {
                if ui.button("‹ Overview").clicked() { self.tab = Tab::Overview; }
                ui.heading("Book information");
                if let Some(path) = &self.path { ui.label(path.display().to_string()); }
                ui.label(format!("{} · {}", r.format, r.segmenter.label()));
                for n in &r.notes {
                    ui.label(format!("• {n}"));
                }
                if r.user_words > 0 {
                    ui.label(format!(
                        "• Your names: {} applied.",
                        plural(r.user_words as u64, "name")
                    ));
                }
                if r.known_words > 0 {
                    ui.label(format!(
                        "• Imported word lists: {} used to join words the segmenter split. Changes apply on returning to the Overview.",
                        plural(r.known_words as u64, "word")
                    ));
                }
                        ui.label(if from_cache {
                            "• This book's counts were read from an earlier analysis of the same text with the same segmenter, model and words."
                        } else {
                            "• This book was analysed just now; its counts are saved for the next time it is opened."
                        });
                if ui.button("How analysis works").clicked() {
                    self.preferences = Preferences::Method;
                    self.settings_window = true;
                }
            });
    }

    fn storage_page(&mut self, ui: &mut egui::Ui) {
        let mut clear_cache = false;
        let data_dir = hanstat::models::app_dir();
        if ui
            .button("Open data folder")
            .on_hover_text(data_dir.display().to_string())
            .clicked()
            && let Err(e) = open_with_system(&data_dir)
        {
            self.set_error("system", e);
        }
        ui.heading("Models");
        let now_t = ui.input(|i| i.time);
        for (mi, m) in [&hanstat::models::LTP, &hanstat::models::CKIP]
            .into_iter()
            .enumerate()
        {
            let cid = egui::Id::unique(("notes_model_cached", mi));
            let cached = match ui.ctx().data(|d| d.get_temp::<(f64, bool)>(cid)) {
                Some((t, v)) if now_t - t < 2.0 => v,
                _ => {
                    let v = m.is_cached();
                    ui.ctx().data_mut(|d| d.insert_temp(cid, (now_t, v)));
                    v
                }
            };
            ui.horizontal_wrapped(|ui| {
                ui.label(format!(
                    "• {} — {}",
                    m.title,
                    if cached {
                        "downloaded"
                    } else {
                        "not downloaded yet"
                    }
                ));
                ui.hyperlink_to("source", m.homepage);
            });
            ui.label(RichText::new(format!("   Licence: {}", m.licence)).weak());
        }
        ui.label(
            RichText::new(format!(
                "   Cache: {}",
                hanstat::models::cache_root().display()
            ))
            .weak(),
        );
        ui.add_space(12.0);
        ui.heading("Saved analyses");
        match &self.cache {
            Some(cache) => {
                ui.label("• A saved analysis is used only if the text, the segmenter and its model, your names and known words and 夜读's analysis code are all unchanged. Including or excluding sections, Anki and vocabulary levels never need a new analysis.");
                // Read on view (every 2 s while shown), not kept: analyses are
                // saved after a book loads and by the CLI or other windows too.
                let uid = egui::Id::unique("storage_cache_usage");
                let ((n, bytes), (text_n, text_bytes)) = match ui
                    .ctx()
                    .data(|d| d.get_temp::<(f64, (usize, u64), (usize, u64))>(uid))
                {
                    Some((t, a, b)) if now_t - t < 2.0 => (a, b),
                    _ => {
                        let v = (cache.usage(), hanstat::book_cache::usage(cache));
                        ui.ctx().data_mut(|d| d.insert_temp(uid, (now_t, v.0, v.1)));
                        v
                    }
                };
                ui.horizontal_wrapped(|ui| {
                            ui.label(format!(
                                "• {} saved ({:.1} MB of at most {:.0} MB; the ones unused the longest are deleted first)",
                                fmt_int(n as u64),
                                bytes as f64 / 1e6,
                                hanstat::cache::MAX_BYTES as f64 / 1e6
                            ));
                            let button = ui
                                .add_enabled(
                                    n > 0 || text_n > 0,
                                    egui::Button::new("Clear analysis cache…").small(),
                                )
                                .on_hover_text("Books are analysed again the next time they are opened.");
                            if palette::confirm_action(&button, "Delete all saved analyses?", "Delete all") {
                                clear_cache = true;
                            }
                        });
                ui.label(format!(
                    "• Text taken out of {} EPUB files for quicker opening: {:.1} MB of at most {:.0} MB (cleared with the analyses)",
                    fmt_int(text_n as u64),
                    text_bytes as f64 / 1e6,
                    hanstat::book_cache::MAX_BYTES as f64 / 1e6
                ));
                ui.label(RichText::new(format!("   Folder: {}", cache.dir().display())).weak());
            }
            None => {
                ui.label("• Off (HANSTAT_NO_CACHE is set): every book is analysed afresh.");
            }
        }
        if clear_cache && let Some(cache) = self.cache.clone() {
            if let Err(e) = cache.clear().and(hanstat::book_cache::clear(&cache)) {
                self.set_error("cache", e);
            }
            ui.ctx().data_mut(|d| {
                d.remove_temp::<(f64, (usize, u64), (usize, u64))>(egui::Id::unique(
                    "storage_cache_usage",
                ))
            });
        }
    }
}

/// The Suggested words table's numeric columns and what they mean.
const SUGGEST_COLUMNS: [(&str, &str); 4] = [
    (
        "Occurrences",
        "How often this possible name appears in the selected sections.",
    ),
    (
        "Split or joined",
        "How often the analyser split this possible name or joined it to nearby text, such as 蒋舸 in 蒋舸没. Some errors may already be corrected in the word counts.",
    ),
    (
        "Dependency",
        "How closely the parts of a possible name go together. A high score means the less common part rarely appears on its own.",
    ),
    (
        "Boundary freedom",
        "How varied the characters before and after a possible name are. A high score suggests the name can stand on its own.",
    ),
];

const METHOD: &[&str] = &[
    "Chinese character = a code point with Unicode Script=Han that is a letter (all CJK Unified Ideograph blocks incl. Extensions A–J and supplementary planes, compatibility ideographs, 〇, 々). Punctuation, radicals, Latin, digits, whitespace are never counted as Chinese characters.",
    "Text is NFC-normalised first: compatibility ideographs become their unified form, Kangxi radicals used as characters are folded, variation selectors are dropped (葛󠄀 and 葛 are one character), invisible characters (zero-width space, soft hyphen, BOM) are removed.",
    "EPUB: only documents in the spine are read, in reading order, each once. <head>, scripts, styles, ruby annotations (<rt>/<rp>), hidden elements and image alt text are excluded. Block elements and <br> end paragraphs; inline tags never split words. Line breaks in the HTML source between Chinese characters are removed, as browsers do.",
    "TXT: encoding from BOM, strict UTF-8 validation, UTF-16 statistics, then chardetng (GBK is read as GB18030). Each line is a paragraph unless the file is detected as hard-wrapped.",
    "Words: there is no single correct segmentation of Chinese; different standards (PKU, CTB, MSR, AS) disagree on 5–15% of boundaries, and unique-word counts can differ by 20–40% between segmenters. Only tokens containing Chinese characters are counted as Chinese words. Character counts, by contrast, are exact.",
    "Segmenters (SIGHAN 2005 F1): LTP perceptron is best on Simplified text (MSR 87.7, PKU 95.2) and takes seconds; CKIP BERT is best on Traditional text (CityU 90.1, AS 97.9) and keeps character names together more consistently, but takes minutes per novel; jieba is fastest and least accurate (81–84). Auto picks LTP for Simplified and CKIP for Traditional.",
    "Proper names are the main source of segmentation errors. Add them from the Name suggestions tab (or the popup's person button) to count each as one word; your names apply to every segmenter and every book.",
    "Script folding for the segmenter only: Traditional text is folded to Simplified for LTP/jieba (character-level), and Simplified text to Traditional for CKIP (OpenCC phrase-level, e.g. 以后→以後), matching each model's training script. The conversion is length-preserving and all counts and lists keep the original characters.",
    "Sentences end at 。！？!?… (runs count once) or the end of a paragraph; a sentence must contain a letter or digit.",
    "The Coverage table shows how many unique characters or words account for each percentage of the text. It starts with the most frequent and counts every repetition.",
    "Anki analysis reads a temporary copy of the collection, even when Anki is open. Analysis leaves the original unchanged. Adding notes from the popup uses AnkiConnect. A review card is mature at an interval of 21+ days and young below that, or, with \"Mature by FSRS stability\" on, at the chosen stability (cards without FSRS data keep the interval rule); learning and relearning cards are 'learning'. A note takes its best card's status in the selected decks, a word its best note's, and a character the best status of any known word containing it. A ticked field value with sentence punctuation is split into words with the book's segmenter and forced words, so its boundaries agree with the book's. Otherwise each run of Chinese characters is a word; runs longer than 4 characters (idioms, sayings) also count their segmented parts. Book words must match exactly (after optional Traditional→Simplified folding), so the segmenter's word boundaries matter.",
];

/// The Library search box's hover text.
const LIBRARY_SEARCH_HOVER: &str = "Filters by title and file name. Letters need only appear in order (hp finds Harry Potter); \
     several words must all match. With * (any characters) or ? (one character) a word must match the whole title or \
     file name: 三体* starts with 三体, *.txt ends with .txt. Case is ignored and 三體 finds 三体. On Books, your own \
     Text columns (\u{e546} Columns…) are searched too, each word in any of them. Esc clears it.";

impl App {
    /// Every book analysed before, as recorded when its analysis (or what
    /// counts as known) last changed. A click on a title opens the book.
    fn history_view(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.horizontal_wrapped(|ui| {
            ui.heading("Library");
            ui.add_space(8.0);
            let items = [
                (HistTab::Books, "Books"),
                (HistTab::Path, "Reading path"),
                (HistTab::Stats, "Statistics"),
            ];
            for (t, name) in items {
                let r = palette::tab(ui, self.history_tab == t, name, 14.0);
                if r.clicked() {
                    self.history_tab = t;
                }
                r.on_hover_text(match t {
                    HistTab::Books => "Every book analysed, with its statistics",
                    HistTab::Path => "An order to read the books in, where the words you study for one book make the next ones easier",
                    HistTab::Stats => "The library as a whole: its size, its vocabulary and how much of it you know",
                });
            }
            ui.add_space(8.0);
            let before = self.settings.library_korean;
            ui.selectable_value(&mut self.settings.library_korean, false, "Chinese");
            ui.selectable_value(&mut self.settings.library_korean, true, "Korean");
            if before != self.settings.library_korean
                && let Err(e) = self.settings.save()
            {
                self.set_error("settings", e);
            }
            if self.settings.library_korean && self.history_tab == HistTab::Books
                && ui.button("Graded books…").clicked()
            {
                self.duru.open = true;
            }
            let rows = self.history.rows(self.settings.library_korean);
            if rows.is_empty() { return; }
            if self.history_tab != HistTab::Stats {
                let r = ui.add(
                    egui::TextEdit::singleline(&mut self.library_filter)
                        .hint_text(icons::rich(ui, format!("{MAGNIFYING_GLASS} {}", if self.history_tab == HistTab::Path { "Filter path" } else { "Search" })))
                        .desired_width(180.0),
                )
                .on_hover_text(icons::rich(ui, self.shortcuts.hint(ctx, Action::Filter, &format!("Search the Library ({INFO}: how)"))));
                Self::focus_filter_box(&mut self.focus_filter, ui, &r, &self.library_filter);
                if (r.has_focus() || r.lost_focus()) && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    self.library_filter.clear();
                }
                info_button(ui, |ui| {
                    ui.label(icons::rich(ui, LIBRARY_SEARCH_HOVER));
                });
                if !self.library_filter.is_empty()
                    && ui.small_button(icons::glyph(ui.ctx(), X, false)).on_hover_text("Clear the search").clicked()
                {
                    self.library_filter.clear();
                }
                if self.history_tab == HistTab::Books {
                    self.columns_button(ui);
                }
            }
            if self.history_tab == HistTab::Books {
                ui.menu_button(icons::rich(ui, format!("More {CARET_DOWN}")), |ui| {
                    if ui.add_enabled(!self.image_busy(), egui::Button::new("Export library image (PNG)…")).clicked() {
                        self.export_image(ctx, png_report::ImageExport::Library);
                        ui.close();
                    }
                let can = self
                    .history
                    .rows(self.settings.library_korean)
                    .iter()
                    .filter(|e| self.exists.get(&e.path))
                    .count();
                let missing = self.history.rows(self.settings.library_korean).len() - can;
                let mut hover = String::from(
                    "Analyse every book in the Library again in the background, with the current known words, user dictionary and settings, \
                     each with the sections and segmenter it was last analysed with. \
                     Rows are also updated on their own when any of these change; this redoes them all.",
                );
                if missing > 0 {
                    hover.push_str(&format!(
                        " {missing} {} no longer where {} were and keep their rows.",
                        if missing == 1 { "book is" } else { "books are" },
                        if missing == 1 { "it" } else { "they" },
                    ));
                }
                let busy = self.batch.as_ref().is_some_and(|b| b.mode != BatchMode::Auto);
                let r = ui
                    .add_enabled(!busy && can > 0, egui::Button::new(icons::rich(ui, format!("{ARROW_CLOCKWISE} Reanalyse all books"))))
                    .on_hover_text(hover)
                    .on_disabled_hover_text(if busy {
                        "Books are being analysed: wait for them, or stop them in the status bar"
                    } else {
                        "No book in the Library is where it was analysed"
                    });
                if r.clicked() {
                    self.recalculate_library(None, ctx);
                    ui.close();
                }
                });
            }
        });
        if let Some(e) = &self.history_error {
            let mut dismiss = false;
            ui.horizontal(|ui| {
                dismiss = ui
                    .small_button(icons::glyph(ui.ctx(), X, false))
                    .on_hover_text("Dismiss")
                    .clicked();
                ui.label(icons::rich(
                    ui,
                    RichText::new(format!("{WARNING} {e}")).color(palette::warn()),
                ));
            });
            if dismiss {
                self.history_error = None;
            }
        }
        ui.separator();
        if self.history.rows(self.settings.library_korean).is_empty() {
            ui.vertical_centered(|ui| {
                ui.add_space(ui.available_height() * 0.32);
                ui.heading(if self.settings.library_korean {
                    "No Korean books"
                } else {
                    "No Chinese books"
                });
                ui.add_space(10.0);
                if home::primary(ui, &format!("{FOLDER_OPEN}  Add books…")).clicked() {
                    self.open_dialog(ctx);
                }
                if drop_works() {
                    ui.weak("Or drop EPUB or TXT files here.");
                }
            });
            return;
        }
        match self.history_tab {
            HistTab::Path => return self.plan_view(ui, ctx),
            HistTab::Stats => return self.stats_view(ui),
            HistTab::Books => {}
        }

        self.books_view(ui, ctx);
    }

    /// Copy the Library's books still read from elsewhere (added before it
    /// kept copies) into its folder, in the background, one at a time.
    fn move_books(&mut self, ctx: &egui::Context) {
        let books_dir = self.history.books();
        let todo = self.history.outside();
        if todo.is_empty() {
            std::thread::spawn(move || books::clean_incoming(&books_dir));
            return;
        }
        let (tx, rx) = channel();
        let done = Arc::new(AtomicUsize::new(0));
        let total = todo.len();
        let (d2, ctx) = (done.clone(), ctx.clone());
        std::thread::spawn(move || {
            books::clean_incoming(&books_dir);
            for (id, path) in todo {
                // Gone: nothing to copy. Changed since it was analysed: not
                // this book any more (opened again, it is a new one).
                if path.is_file() {
                    match books::import(&books_dir, &path, None) {
                        Ok(i) if i.id == id => {
                            let _ = tx.send(Ok((id, i.path)));
                        }
                        Ok(i) => {
                            if i.copied {
                                books::delete(&books_dir, &i.id);
                            }
                        }
                        Err(e) => {
                            let _ = tx.send(Err(e));
                        }
                    }
                }
                d2.fetch_add(1, Ordering::Relaxed);
                ctx.request_repaint();
            }
        });
        self.moves = Some(BookMoves {
            rx,
            done,
            total,
            failed: Vec::new(),
        });
    }

    /// Point the Library's entries at the copies [`Self::move_books`] made.
    fn poll_moves(&mut self, ctx: &egui::Context) {
        let Some(m) = &mut self.moves else { return };
        let mut moved = Vec::new();
        let finished = loop {
            match m.rx.try_recv() {
                Ok(Ok(x)) => moved.push(x),
                Ok(Err(e)) => m.failed.push(e),
                Err(TryRecvError::Empty) => break false,
                Err(TryRecvError::Disconnected) => break true,
            }
        };
        if !moved.is_empty() {
            // A book removed meanwhile (and not to be put back) keeps no copy.
            let books_dir = self.history.books();
            for (id, path) in &moved {
                let pending = self
                    .removed
                    .as_mut()
                    .and_then(|r| r.entries.iter_mut().find(|(_, e)| e.id == *id));
                let kept = self.history.find(id).is_some() || pending.is_some();
                if let Some((_, entry)) = pending {
                    entry.path.clone_from(path);
                }
                if !kept {
                    books::delete(&books_dir, id);
                }
            }
            if let Err(e) = self.history.relocate(&moved) {
                self.history_error = Some(e);
            }
        }
        if !finished {
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
            return;
        }
        let Some(m) = self.moves.take() else { return };
        if let Some(first) = m.failed.first() {
            self.set_error(
                "copy",
                format!(
                    "Could not copy {} into the Library folder. Opening from the original location still works. 夜读 retries at startup. {first}",
                    plural(m.failed.len() as u64, "book")
                ),
            );
        }
    }

    /// The Library book last read in the reader (its place moved last), for
    /// the toolbar's 📕 Reader.
    fn last_read(&self, ctx: &egui::Context) -> Option<LastRead> {
        let entries: Vec<&history::Entry> = self.history.all().collect();
        let key = {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            reading_stats::revision().hash(&mut h);
            entries.len().hash(&mut h);
            for e in &entries {
                e.id.hash(&mut h);
            }
            h.finish()
        };
        let id = egui::Id::unique("toolbar_last_read_cache");
        if let Some((k, cached)) = ctx.data(|d| d.get_temp::<(u64, Option<LastRead>)>(id))
            && k == key
        {
            return cached;
        }
        let found = reading_stats::last_read(|id| {
            entries
                .iter()
                .any(|e| e.id == id && reader::opens(&e.stats.format))
        })
        .and_then(|id| {
            let e = entries.iter().find(|e| e.id == id)?;
            Some(LastRead {
                id,
                path: e.path.clone(),
                title: e.title.clone(),
                traditional: e.stats.variant == "Traditional",
            })
        });
        ctx.data_mut(|d| d.insert_temp(id, (key, found.clone())));
        found
    }

    /// Take books out of the Library together, with a single undo.
    fn remove_books(&mut self, ids: &BTreeSet<String>, now: f64) {
        self.finish_removal();
        match self.history.take_matching(|e| ids.contains(&e.id)) {
            Ok(entries) if !entries.is_empty() => {
                for (_, entry) in &entries {
                    self.columns.unselect(&entry.id);
                    self.close_if_open(entry);
                }
                self.removed = Some(Removed {
                    entries,
                    until: now + UNDO_SECS,
                });
                self.profiles_version += 1;
            }
            Ok(_) => {}
            Err(e) => self.history_error = Some(e),
        }
    }

    fn remove_book(&mut self, id: &str, now: f64) {
        self.remove_books(&BTreeSet::from([id.to_owned()]), now);
    }

    /// Put back the books just removed.
    fn undo_removal(&mut self) {
        let Some(r) = &self.removed else { return };
        match self.history.restore_taken(&r.entries) {
            Ok(()) => {
                self.removed = None;
                self.profiles_version += 1;
            }
            Err(e) => self.history_error = Some(e),
        }
    }

    /// Finish removing books whose undo period has ended.
    fn finish_removal(&mut self) {
        let Some(r) = self.removed.take() else { return };
        let mut columns_changed = false;
        for (_, entry) in r.entries {
            let id = &entry.id;
            if self.history.find(id).is_some() {
                continue;
            }
            self.finish_profile_for(id);
            self.history.forget(id);
            self.covers.remove(id);
            self.home_view.forget(id);
            chapter_lengths::forget(id);
            book_series::forget(id);
            columns_changed |= self.columns.cols.forget(id);
            self.exists.set(self.history.profile(id), false);
        }
        if columns_changed {
            self.columns.save();
        }
    }
}

/// A column header that sorts its table: underlined under the pointer, with
/// a hand. A click sorts by it (`first_desc`: largest first), again reverses.
fn sort_header<C: Copy + PartialEq>(
    ui: &mut egui::Ui,
    title: &str,
    hover: &str,
    c: C,
    (col, desc): (C, bool),
    first_desc: bool,
) -> Option<(C, bool)> {
    let arrow = match (col == c, desc) {
        (false, _) => String::new(),
        (true, true) => format!(" {CARET_DOWN}"),
        (true, false) => format!(" {CARET_UP}"),
    };
    let r = ui
        .add(
            egui::Label::new(icons::rich(
                ui,
                RichText::new(format!("{title}{arrow}")).strong(),
            ))
            .sense(egui::Sense::click()),
        )
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    if r.hovered() {
        let y = r.rect.bottom() - 1.0;
        let stroke = egui::Stroke::new(1.0, ui.visuals().strong_text_color());
        ui.painter().hline(r.rect.x_range(), y, stroke);
    }
    let hover = if hover.is_empty() {
        "Click to sort; again to reverse.".to_owned()
    } else {
        format!("{hover}\n\nClick to sort; again to reverse.")
    };
    r.on_hover_text(hover)
        .clicked()
        .then(|| (c, if col == c { !desc } else { first_desc }))
}

/// A small ⓘ button that shows an explanation while clicked open, for what
/// would otherwise only be in a tooltip (which needs a mouse, and hovering
/// at the right place).
fn info_button(ui: &mut egui::Ui, content: impl FnOnce(&mut egui::Ui)) -> egui::Response {
    let r = ui
        .add(
            egui::Button::new(icons::glyph(ui.ctx(), INFO, false).weak())
                .frame(false)
                .small(),
        )
        .on_hover_text("Click for an explanation");
    egui::Popup::from_toggle_button_response(&r)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            let max = palette::dropdown_max_size(ui.ctx(), 60.0);
            palette::resizable_scroll_popup(
                ui,
                r.id,
                egui::vec2(440.0, max.y * 0.55),
                egui::vec2(220.0, 80.0),
                max,
                |ui| {
                    content(ui);
                },
            );
        });
    r
}

impl App {
    /// The library of the books `have` (with a profile), folded as the
    /// known words need.
    fn library_knowledge(&self) -> Option<&Arc<anki::Knowledge>> {
        if self.settings.library_korean {
            self.known.korean_merged.as_ref()
        } else {
            self.known.merged.as_ref()
        }
    }

    fn lib_key(&self, have: Vec<String>) -> LibKey {
        LibKey {
            korean: self.settings.library_korean,
            fold: !self.settings.library_korean
                && plan::Library::fold_for(
                    self.known.merged.as_deref(),
                    self.anki.settings.match_across_scripts,
                ),
            skip_hapax: self.settings.skip_hapax,
            ids: have,
            version: self.profiles_version,
        }
    }

    /// History ids of the books that have a profile.
    fn plan_have(&mut self) -> Vec<String> {
        let rows = self.history.rows(self.settings.library_korean);
        let key = (
            self.settings.library_korean,
            self.profiles_version,
            rows.len(),
        );
        if let Some((k, ids)) = &self.plan.have
            && *k == key
        {
            return ids.clone();
        }
        let ids: Vec<String> = rows
            .iter()
            .filter(|e| {
                let path = self.history.profile(&e.id);
                hanstat::saver::is_pending(&path) || path.is_file()
            })
            .map(|e| e.id.clone())
            .collect();
        self.plan.have = Some((key, ids.clone()));
        ids
    }

    /// History ids of the DuChinese imports the reading path leaves out
    /// ([`plan::Settings::duchinese_out`]).
    fn plan_du_out(&mut self) -> HashSet<String> {
        if self.settings.library_korean || !self.du_ready() {
            return HashSet::new();
        }
        let out = self.plan.settings.duchinese_out;
        let key = (
            self.du.records_gen(),
            self.profiles_version,
            self.history.entries.len(),
            out,
        );
        if let Some((k, ids)) = &self.plan.du_out
            && *k == key
        {
            return ids.clone();
        }
        let ids: HashSet<String> = if out == plan::DuChineseOut::Nothing {
            HashSet::new()
        } else {
            self.history
                .entries
                .iter()
                .filter(|e| self.du.off_path(&e.path, out))
                .map(|e| e.id.clone())
                .collect()
        };
        self.plan.du_out = Some((key, ids.clone()));
        ids
    }

    /// History ids of the books with a profile but no [`profile::Positions`]
    /// file beside it (analysed before they were kept).
    fn plan_no_positions(&mut self) -> HashSet<String> {
        let key = (
            self.settings.library_korean,
            self.profiles_version,
            self.history.rows(self.settings.library_korean).len(),
        );
        if let Some((k, ids)) = &self.plan.no_positions
            && *k == key
        {
            return ids.clone();
        }
        let ids: HashSet<String> = self
            .plan_have()
            .into_iter()
            .filter(|id| {
                let path = self.history.positions(id);
                !hanstat::saver::is_pending(&path) && !path.is_file()
            })
            .collect();
        self.plan.no_positions = Some((key, ids.clone()));
        ids
    }

    /// Plan in the background; a running plan is cancelled, and this one
    /// waits until it has stopped.
    fn start_plan(&mut self, inputs: PlanInputs, ctx: &egui::Context) {
        let prev = self.plan.job.take().map(|j| {
            j.cancel.store(true, Ordering::Relaxed);
            j.thread
        });
        self.plan.inputs = Some(inputs.clone());
        self.plan.started = ctx.input(|i| i.time);
        if inputs.books.is_empty() {
            self.plan.result = None;
            return;
        }
        let old = self.plan.lib.clone();
        let titles: HashMap<&str, &str> = self
            .history
            .rows(inputs.lib.korean)
            .iter()
            .map(|e| (e.id.as_str(), e.title.as_str()))
            .collect();
        let books: Vec<(String, String)> = inputs
            .lib
            .ids
            .iter()
            .map(|id| {
                (
                    id.clone(),
                    titles.get(id.as_str()).unwrap_or(&"?").to_string(),
                )
            })
            .collect();
        let k = self.library_knowledge().cloned();
        let read_counts = self.across.counts.clone();
        let history_path = History::path();
        let cancel = Arc::new(AtomicBool::new(false));
        let c2 = cancel.clone();
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        let thread = std::thread::spawn(move || {
            // One plan at a time: the one replaced stops at its next check.
            if let Some(h) = prev {
                let _ = h.join();
            }
            let t = std::time::Instant::now();
            let key = inputs.lib.clone();
            let Some(built) = plan_library(&key, books, &history_path, old, &c2) else {
                return;
            };
            let files = built.files;
            // Writing style: a copy only when the offsets changed (the
            // books' word data is shared, not copied).
            let mut lib = built.lib;
            let off: HashMap<&str, f64> = inputs
                .offsets
                .iter()
                .map(|(id, o)| (id.as_str(), *o))
                .collect();
            let want = |id: &str| off.get(id).copied().unwrap_or(0.0);
            if lib.books.iter().any(|b| b.offset != want(&b.id)) {
                Arc::make_mut(&mut lib).set_offsets(want);
            }
            // Series from the books' metadata, where they name one.
            let meta: HashMap<&str, &hanstat::series::Meta> = inputs
                .series
                .iter()
                .map(|(id, m)| (id.as_str(), m))
                .collect();
            let series = lib.series_with(|id| meta.get(id).map(|m| (*m).clone()));
            if lib.series_differ(&series) {
                Arc::make_mut(&mut lib).set_series(series);
            }
            // Map each saved reader position to the planner's running words.
            let at: HashMap<&str, (u64, u64)> = inputs
                .reading
                .iter()
                .filter_map(|place| {
                    if c2.load(Ordering::Relaxed) {
                        return None;
                    }
                    let b = lib.books.iter().find(|b| b.id == place.id)?;
                    Some((place.id.as_str(), (place.running_word(b)?, place.at.saved)))
                })
                .collect();
            if c2.load(Ordering::Relaxed) {
                return;
            }
            let at = |b: &plan::LibBook| at.get(b.id.as_str()).copied();
            if lib.reading_differs(at) {
                Arc::make_mut(&mut lib).set_reading(at);
            }
            let index: HashMap<&str, usize> = lib
                .books
                .iter()
                .enumerate()
                .map(|(i, b)| (b.id.as_str(), i))
                .collect();
            let books: Vec<usize> = inputs
                .books
                .iter()
                .filter_map(|id| index.get(id.as_str()).copied())
                .collect();
            let mut k0 = lib.known(k.as_deref());
            let params = inputs.params;
            // Learning while reading, a word's meetings in the books read count.
            if matches!(params.study, plan::Study::Read { .. }) {
                lib.add_read_meetings(&mut k0, read_counts.values().map(|c| &c[..]));
            }
            let width = plan::width_for(&lib, &books, plan::SEARCH_BUDGET);
            let Some(best) = lib.optimise(&k0, &params, &books, width, &c2) else {
                return;
            };
            let naive = lib.evaluate(
                &k0,
                &params,
                &lib.started_first(&params, &lib.easiest_now(&k0, &books)),
            );
            let (path, optimised) = match &inputs.manual {
                Some(order) => {
                    // The hand-set order, then books added since, as the planner placed them.
                    let mut o: Vec<usize> = order
                        .iter()
                        .filter_map(|id| index.get(id.as_str()).copied())
                        .filter(|b| books.contains(b))
                        .collect();
                    for s in &best.steps {
                        if !o.contains(&s.book) {
                            // Keeping series together, a volume goes after its series.
                            match params
                                .keep_series
                                .then(|| o.iter().rposition(|&x| lib.same_series(x, s.book)))
                                .flatten()
                            {
                                Some(i) => o.insert(i + 1, s.book),
                                None => o.push(s.book),
                            }
                        }
                    }
                    // A volume added since, or an order saved before series
                    // were recognised, may be out of series order.
                    let o = lib.in_series_order(&o);
                    (lib.evaluate(&k0, &params, &o), Some(best))
                }
                None => (best, None),
            };
            let (path_words, known_words) = lib.vocabulary_counts(&path.order(), &k0);
            let _ = tx.send(PlanDone {
                key,
                known_words,
                path_words,
                lib: lib.clone(),
                files,
                path,
                naive,
                optimised,
                secs: t.elapsed().as_secs_f64(),
            });
            ctx.request_repaint();
        });
        self.plan.job = Some(PlanJob { rx, cancel, thread });
    }

    fn poll_plan(&mut self, ctx: &egui::Context) {
        let Some(job) = &self.plan.job else {
            return;
        };
        match job.rx.try_recv() {
            Ok(d) => {
                self.plan.lib = Some(PlanLib {
                    key: d.key.clone(),
                    lib: d.lib.clone(),
                    files: d.files.clone(),
                });
                self.plan.result = Some(d);
                self.plan.job = None;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(100))
            }
            Err(_) => self.plan.job = None,
        }
    }

    /// Open `files`: check first whether any file shares a title with a
    /// different book already in the Library, prompting to replace it if so.
    /// Once confirmed, one file is opened as usual; of several, all but the
    /// last are analysed in the background and recorded in the History, then
    /// the last is opened, so the book shown is the last one analysed.
    fn open_files(&mut self, files: Vec<PathBuf>, ctx: &egui::Context) {
        if files.is_empty() {
            return;
        }
        if self.pending_open.is_some() {
            self.toast = Some((
                "Finish answering the replace prompt first.".into(),
                ctx.input(|i| i.time) + 4.0,
            ));
            return;
        }
        if files.len() > 1
            && self
                .batch
                .as_ref()
                .is_some_and(|b| b.mode != BatchMode::Auto)
        {
            self.toast = Some((
                "Still analysing the books opened before: open these once it has finished.".into(),
                ctx.input(|i| i.time) + 4.0,
            ));
            return;
        }
        if self.history.all().next().is_none() {
            let ready = files
                .into_iter()
                .map(|path| OpenFile {
                    path,
                    replace: Vec::new(),
                })
                .collect();
            self.open_confirmed(ready, ctx);
            return;
        }
        let library: Vec<ExistingBook> = self
            .history
            .all()
            .map(|e| ExistingBook {
                id: e.id.clone(),
                title: e.title.clone(),
                korean: e.stats.language.is_korean(),
                format: e.stats.format.clone(),
                han_total: e.stats.han_total,
                analysed: e.analysed,
                file_name: file_name(&e.path),
            })
            .collect();
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        let settings = self.settings.clone();
        std::thread::spawn(move || {
            let checked = check_open_files(files, &library, &settings);
            let _ = tx.send(checked);
            ctx.request_repaint();
        });
        self.pending_open = Some(PendingOpen::checking(rx));
    }

    fn poll_pending_open(&mut self, ctx: &egui::Context) {
        let checked = {
            let Some(p) = &mut self.pending_open else {
                return;
            };
            let Some(rx) = &p.checking else { return };
            match rx.try_recv() {
                Ok(checked) => Some(checked),
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => {
                    self.pending_open = None;
                    return;
                }
            }
        };
        let Some(checked) = checked else { return };
        let pending = PendingOpen::from_checked(checked);
        if pending.current.is_none() {
            let ready = pending
                .items
                .into_iter()
                .filter_map(|slot| match slot {
                    Some(QueuedFile::Ready(f)) => Some(f),
                    _ => None,
                })
                .collect();
            self.pending_open = None;
            self.open_confirmed(ready, ctx);
        } else {
            self.pending_open = Some(pending);
        }
    }

    /// Ask whether a file with the same title as a Library book should replace it.
    fn replace_window(&mut self, ctx: &egui::Context) {
        let Some(p) = &mut self.pending_open else {
            return;
        };
        let Some(idx) = p.current else { return };
        let Some(QueuedFile::Conflict(conflict)) = p.items.get(idx).and_then(|s| s.as_ref()) else {
            return;
        };
        let conflict = conflict.clone();
        let total_conflicts = p.total_conflicts;
        let decided = p.decided_conflicts;
        let remaining = total_conflicts.saturating_sub(decided);
        let has_other_files = p
            .items
            .iter()
            .enumerate()
            .any(|(i, slot)| i != idx && slot.is_some());
        let mut open = true;
        let mut choice: Option<ReplaceChoice> = None;
        let bounds = palette::popup_bounds(ctx);
        let max_inner = palette::popup_max_inner(ctx, bounds);
        palette::popup_window(ctx, "Already in the Library")
            .id(egui::Id::unique("replace-book-dialog"))
            .collapsible(false)
            .open(&mut open)
            .default_width(440.0_f32.min(max_inner.x))
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(bounds.center())
            .show(ctx, |ui| {
                if total_conflicts > 1 {
                    ui.weak(format!("Conflict {} of {}", fmt_int((decided + 1) as u64), fmt_int(total_conflicts as u64)));
                }
                let heading = if conflict.existing.len() > 1 {
                    format!("There are {} copies of “{}” in the Library. Replace them with this file?",
                        fmt_int(conflict.existing.len() as u64), conflict.title)
                } else {
                    format!(
                        "“{}” is already in the Library. Replace it with this file?",
                        conflict.title
                    )
                };
                ui.label(heading);
                ui.add_space(4.0);
                let now = history::now();
                for e in conflict.existing.iter().take(2) {
                    ui.label(
                        RichText::new(format!(
                            "In Library: {}, {}, added {}",
                            e.format,
                            plural(e.han_total, "character"),
                            history::age(e.analysed, now),
                        ))
                        .weak(),
                    )
                    .on_hover_text(&e.file_name);
                }
                if conflict.existing.len() > 2 {
                    ui.label(
                        RichText::new(format!(
                            "…and {} more in the Library",
                            conflict.existing.len() - 2
                        ))
                        .weak(),
                    );
                }
                ui.label(
                    RichText::new(format!("New file: {}", file_name(&conflict.path))).weak(),
                )
                .on_hover_text(conflict.path.display().to_string());
                ui.add_space(4.0);
                ui.label(
                    RichText::new(
                        "Replacing updates the Library copy and statistics, while keeping your reading stats, \
                         where you left off, read status and custom columns.",
                    )
                    .weak()
                    .small(),
                );
                if remaining > 1 {
                    ui.add_space(4.0);
                    let others = remaining - 1;
                    ui.checkbox(
                        &mut p.apply_all,
                        format!(
                            "Do the same for the other {} matching {}",
                            others,
                            if others == 1 { "book" } else { "books" }
                        ),
                    );
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.button("Replace").clicked() {
                        choice = Some(ReplaceChoice::Replace);
                    }
                    if ui.button("Keep both").clicked() {
                        choice = Some(ReplaceChoice::KeepBoth);
                    }
                    let (skip_label, tip) = if has_other_files {
                        ("Skip", "Skip this file and continue the batch. Close the dialog or press Esc to cancel the batch.")
                    } else {
                        ("Cancel", "Cancel opening this file")
                    };
                    if ui.button(skip_label).on_hover_text(tip).clicked() {
                        choice = Some(ReplaceChoice::Skip);
                    }
                });
            });
        if !open {
            self.pending_open = None;
            return;
        }
        if let Some(choice) = choice
            && let Some(ready) = p.apply_choice(choice)
        {
            self.pending_open = None;
            self.open_confirmed(ready, ctx);
        }
    }

    fn open_confirmed(&mut self, mut files: Vec<OpenFile>, ctx: &egui::Context) {
        let Some(last) = files.pop() else { return };
        if files.is_empty() {
            self.open_replacing(last.path, last.replace, ctx);
            return;
        }
        if self
            .batch
            .as_ref()
            .is_some_and(|b| b.mode != BatchMode::Auto)
        {
            self.toast = Some((
                "Still analysing the books opened before: open these once it has finished.".into(),
                ctx.input(|i| i.time) + 4.0,
            ));
            return;
        }
        let todo = files
            .into_iter()
            .map(|f| {
                let mut item = self.batch_item(file_name(&f.path), f.path, self.default_segmenter);
                item.replace = f.replace;
                item
            })
            .collect();
        self.home = false;
        self.start_batch(todo, Some(last), BatchMode::Open, ctx);
    }

    /// Replace Library book(s) `old_ids` with `new_id` (a newly analysed file of
    /// the same title): carry over the user's custom columns, reading stats,
    /// reader place, read mark and reading-path placement, and remove the old
    /// Library row(s) and their stored copies, covers and word data.
    fn replace_library_books(&mut self, old_ids: &[String], new_id: &str, ctx: &egui::Context) {
        let old_ids: Vec<String> = old_ids
            .iter()
            .filter(|id| id.as_str() != new_id && self.history.find(id).is_some())
            .cloned()
            .collect();
        if old_ids.is_empty() {
            return;
        }
        let mut moved_cols = false;
        let mut cols_changed = false;
        for old in &old_ids {
            if !moved_cols && self.columns.cols.rekey(old, new_id) {
                moved_cols = true;
                cols_changed = true;
            } else if self.columns.cols.forget(old) {
                cols_changed = true;
            }
        }
        if cols_changed {
            self.columns.save();
        }
        if let Some(old) = old_ids.iter().find(|old| {
            reading_stats::with(|s| {
                s.books.contains_key(old.as_str()) || s.places.contains_key(old.as_str())
            })
        }) {
            reading_stats::rekey(old, new_id, |s| s);
            if let Err(e) = reading_stats::save() {
                self.set_error("reading stats", e);
            }
        }
        let old_set: HashSet<String> = old_ids.iter().cloned().collect();
        let new_s = new_id.to_owned();
        self.edit_known(ctx, move |k| {
            let mut moved = k.read.iter().any(|b| b.id == new_s);
            let mut changed = false;
            k.read.retain_mut(|b| {
                if !old_set.contains(&b.id) {
                    return true;
                }
                changed = true;
                if !moved {
                    b.id.clone_from(&new_s);
                    moved = true;
                    true
                } else {
                    false
                }
            });
            changed
        });
        let st = &mut self.plan.settings;
        let mut plan_changed = false;
        let rekey_vec = |ids: &mut Vec<String>, changed: &mut bool| {
            let mut seen_new = ids.iter().any(|id| id == new_id);
            ids.retain_mut(|id| {
                if !old_ids.iter().any(|o| o == id) {
                    return true;
                }
                *changed = true;
                if !seen_new {
                    *id = new_id.to_owned();
                    seen_new = true;
                    true
                } else {
                    false
                }
            });
        };
        rekey_vec(&mut st.left_out, &mut plan_changed);
        for manual in st.manual.values_mut() {
            rekey_vec(manual, &mut plan_changed);
        }
        if plan_changed && let Err(e) = st.save() {
            self.history_error = Some(e);
        }
        for old in &old_ids {
            self.finish_profile_for(old);
            if let Err(e) = self.history.remove(old) {
                self.history_error = Some(e);
            }
            self.covers.remove(old);
            self.home_view.forget(old);
            chapter_lengths::forget(old);
            book_series::forget(old);
            self.exists.set(self.history.profile(old), false);
        }
        self.home_view.forget(new_id);
        self.profiles_version += 1;
    }

    /// A book for a batch, with the sections saved for it in the Library.
    fn batch_item(&self, label: String, path: PathBuf, kind: SegmenterKind) -> BatchItem {
        let abs = std::path::absolute(&path).unwrap_or_else(|_| path.clone());
        let sections = self
            .history
            .all()
            .find(|e| e.path == abs)
            .and_then(|e| e.sections.clone());
        BatchItem {
            label,
            path,
            kind,
            sections,
            refresh: None,
            replace: Vec::new(),
        }
    }

    /// A Library book for a batch, with the segmenter and sections it was
    /// last analysed with.
    fn library_item(e: &history::Entry) -> BatchItem {
        BatchItem {
            label: e.title.clone(),
            path: e.path.clone(),
            kind: segmenter_by_label(&e.stats.segmenter),
            sections: e.sections.clone(),
            refresh: None,
            replace: Vec::new(),
        }
    }

    /// A Library book whose counts are current, for its known words alone.
    fn coverage_item(e: &history::Entry) -> BatchItem {
        BatchItem {
            refresh: Some(Box::new(e.clone())),
            ..Self::library_item(e)
        }
    }

    /// Reanalyse Library books whose files are still there.
    fn recalculate_library(&mut self, selected: Option<&BTreeSet<String>>, ctx: &egui::Context) {
        let todo: Vec<BatchItem> = self
            .history
            .all()
            .filter(|e| {
                selected.is_some() || e.stats.language.is_korean() == self.settings.library_korean
            })
            .filter(|e| selected.is_none_or(|ids| ids.contains(&e.id)))
            .filter(|e| e.path.is_file())
            .map(Self::library_item)
            .collect();
        if todo.is_empty() {
            if selected.is_some() {
                self.history_error = Some("The selected books' files are missing.".to_owned());
            }
            return;
        }
        self.history_error = None;
        self.start_batch(todo, None, BatchMode::Refresh, ctx);
    }

    /// What a Library row is computed from besides its book, its sections
    /// and its segmenter: the build, the user dictionary, the known words
    /// (for the segmenter and for coverage) and the settings, as a digest.
    /// `None` while the Anki cards are still being read, when a row could not
    /// be computed right.
    fn lang_inputs(&mut self, korean: bool) -> Option<Inputs> {
        use sha2::{Digest, Sha256};
        let anki = &self.anki;
        let known = &self.known;
        let (user_words, merged) = if korean {
            (&known.settings.korean.names, &known.korean_merged)
        } else {
            (&self.user_words, &known.merged)
        };
        let slot = usize::from(korean);
        let anki_pending = anki.rx.is_some()
            || anki.dirty
            || (anki.settings.enabled
                && anki.settings.collection.is_some()
                && anki.knowledge.is_none());
        if anki_pending {
            return None;
        }
        // Character folding changes a book's character counts.
        let fold = !korean && anki.settings.match_across_scripts;
        let llm = !korean && self.settings.llm_segmentation;
        // Asked every second: made again only when what it is made from changed.
        let quick = {
            use std::hash::{Hash, Hasher};
            let mut h = std::hash::DefaultHasher::new();
            user_words.hash(&mut h);
            if !korean {
                for l in &known.settings.lists {
                    l.words.hash(&mut h);
                }
            }
            (self.settings.skip_hapax, llm, fold).hash(&mut h);
            h.finish()
        };
        if let Some(memo) = &self.inputs_memo[slot]
            && memo.quick == quick
            && match (&memo.knowledge, merged) {
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            }
        {
            return Some(memo.inputs.clone());
        }
        let knowledge = match merged {
            None => String::new(),
            Some(k) => match self.auto.knowledge.iter().find(|(a, _)| Arc::ptr_eq(a, k)) {
                Some((_, d)) => d.clone(),
                None => {
                    let d = knowledge_digest(k);
                    self.auto.knowledge.push((k.clone(), d.clone()));
                    // Only the recent ones: the others are no longer in use.
                    if self.auto.knowledge.len() > 8 {
                        self.auto.knowledge.remove(0);
                    }
                    d
                }
            },
        };
        let text = |h: &mut Sha256, s: &str| {
            h.update((s.len() as u64).to_le_bytes());
            h.update(s.as_bytes());
        };
        let hex = |h: Sha256| -> String {
            h.finalize()[..12]
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect()
        };
        let mut h = Sha256::new();
        text(&mut h, env!("HANSTAT_LIBRARY_FINGERPRINT"));
        if korean {
            text(
                &mut h,
                &hanstat::segment::model_identity(SegmenterKind::Kiwi),
            );
        }
        h.update([u8::from(fold)]);
        text(&mut h, if llm { hanstat::seg_llm::method() } else { "" });
        h.update((user_words.len() as u64).to_le_bytes());
        for w in user_words {
            text(&mut h, w);
        }
        // Word lists join the segmenter's tokens.
        let seg = if korean {
            Vec::new()
        } else {
            known.settings.segmenter_words()
        };
        h.update((seg.len() as u64).to_le_bytes());
        for w in &seg {
            text(&mut h, w);
        }
        let analysis = hex(h);
        let mut h = Sha256::new();
        text(&mut h, env!("HANSTAT_COVERAGE_FINGERPRINT"));
        h.update([u8::from(self.settings.skip_hapax)]);
        text(&mut h, &knowledge);
        let inputs = Inputs {
            analysis,
            coverage: hex(h),
        };
        self.inputs_memo[slot] = Some(InputsMemo {
            quick,
            knowledge: merged.clone(),
            inputs: inputs.clone(),
        });
        Some(inputs)
    }

    fn all_inputs(&mut self) -> Option<[Inputs; 2]> {
        Some([self.lang_inputs(false)?, self.lang_inputs(true)?])
    }

    /// Analyse again, in the background, the Library books whose rows were
    /// computed from other inputs ([`Self::lang_inputs`]) than the current
    /// ones, once these have not changed for [`AUTO_REFRESH_DELAY`]. A change
    /// while it runs stops it, and it starts afresh after the delay. The open
    /// book's row is kept up to date by the Overview itself.
    fn auto_refresh(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time);
        if now < self.auto.next_scan {
            return;
        }
        self.auto.next_scan = now + 1.0;
        // As start_batch takes them, so the two compare.
        let inputs = self.all_inputs();
        if inputs != self.auto.seen {
            self.auto.seen = inputs.clone();
            self.auto.changed_at = now;
            self.auto.failed.clear();
        }
        if self
            .batch
            .as_ref()
            .is_some_and(|b| b.mode == BatchMode::Auto && b.inputs != inputs)
        {
            // Outdated: what it has finished stays, the rest waits for the delay.
            let b = self.batch.take().unwrap();
            b.cancel.store(true, Ordering::Relaxed);
        }
        if self.batch.is_some() || self.job.is_some() {
            return;
        }
        let Some(inputs) = inputs else {
            return;
        };
        let wait = self.auto.changed_at + AUTO_REFRESH_DELAY - now;
        if wait > 0.0 {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(wait.min(1.0)));
            return;
        }
        if self.auto.paused.as_ref() == Some(&inputs) {
            return;
        }
        self.auto.paused = None;
        let open = self.book_id.as_deref();
        // Rows of which only the known words changed first: they take
        // milliseconds each, the others an analysis.
        let (mut todo, mut full) = (Vec::new(), Vec::new());
        for e in self.history.all() {
            let d = &inputs[usize::from(e.stats.language.is_korean())];
            if Some(e.id.as_str()) == open || self.auto.failed.get(&e.path) == Some(d) {
                continue;
            }
            if e.inputs == d.joined() {
                // Analysed before word positions were kept: again, which
                // mostly reads the analysis cache.
                let path = self.history.positions(&e.id);
                if !hanstat::saver::is_pending(&path) && !path.is_file() && e.path.is_file() {
                    full.push(Self::library_item(e));
                }
                continue;
            }
            if Inputs::analysis_of(&e.inputs) == Some(d.analysis.as_str()) {
                todo.push(Self::coverage_item(e));
            } else if e.path.is_file() {
                full.push(Self::library_item(e));
            } else {
                self.auto.failed.insert(e.path.clone(), d.clone());
            }
        }
        todo.append(&mut full);
        if !todo.is_empty() {
            self.start_batch(todo, None, BatchMode::Auto, ctx);
        }
    }

    /// Analyse `todo` one after another in the background, the way opening
    /// each does, and record each in the History with its word data and
    /// cover. Then open `then_open`, if given and not stopped. A batch
    /// already running is stopped after its current book.
    fn start_batch(
        &mut self,
        todo: Vec<BatchItem>,
        then_open: Option<OpenFile>,
        mode: BatchMode,
        ctx: &egui::Context,
    ) {
        if let Some(b) = self.batch.take() {
            b.cancel.store(true, Ordering::Relaxed);
        }
        // The dictionary, known words for the segmenter, and knowledge for
        // the History's "Known".
        let words = self.user_words.clone();
        let known_words = self.known.settings.segmenter_words();
        let knowledge = self.known.merged.clone();
        let korean_knowledge = self.known.korean_merged.clone();
        let korean_names = self.known.settings.korean.names.clone();
        let inputs = self.all_inputs();
        let thread_inputs = inputs.clone();
        let cache = self.cache.clone();
        let skip_hapax = self.settings.skip_hapax;
        let llm_review = self.settings.llm_segmentation;
        let fold_chars = self.fold_chars();
        let history_path = History::path();
        let books_dir = self.history.books();
        let settings = self.settings.clone();
        let profile_writes = self.profile_writes.clone();
        // Books opened again keep the sections chosen for them, found by id
        // (the entry's path is the Library's copy, not the file opened).
        let saved_sections: HashMap<String, Vec<bool>> = if mode == BatchMode::Open {
            self.history
                .all()
                .filter_map(|e| e.sections.clone().map(|s| (e.id.clone(), s)))
                .collect()
        } else {
            HashMap::new()
        };
        let (tx, rx) = channel();
        let done = Arc::new(AtomicUsize::new(0));
        let current = Arc::new(Mutex::new(String::new()));
        let cancel = Arc::new(AtomicBool::new(false));
        let (d2, cur2, c2) = (done.clone(), current.clone(), cancel.clone());
        let total = todo.len() + usize::from(then_open.is_some());
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            for item in todo {
                if c2.load(Ordering::Relaxed) {
                    break;
                }
                let BatchItem {
                    label,
                    path,
                    kind,
                    sections,
                    refresh,
                    replace,
                } = item;
                *cur2.lock().unwrap() = label.clone();
                ctx.request_repaint();
                let sections = sections.or_else(|| {
                    if saved_sections.is_empty() {
                        return None;
                    }
                    let id = history::file_id(&path).ok()?;
                    saved_sections.get(&id).cloned()
                });
                if let Some(e) = refresh.and_then(|e| {
                    let korean = e.stats.language.is_korean();
                    coverage_only(
                        &e,
                        if korean {
                            korean_knowledge.as_deref()
                        } else {
                            knowledge.as_deref()
                        },
                        skip_hapax,
                        &history_path,
                        thread_inputs
                            .as_ref()
                            .map(|inputs| &inputs[usize::from(korean)]),
                    )
                }) {
                    let _ = tx.send(BatchMsg::Book(Box::new(e), false, Vec::new()));
                    d2.fetch_add(1, Ordering::Relaxed);
                    continue;
                }
                let res = profile::analyse_file_ext(
                    &path,
                    settings.inputs_for(&path, None),
                    kind,
                    sections.as_deref(),
                    &words,
                    &korean_names,
                    &known_words,
                    analyze::AnalysisOptions { llm_review },
                    cache.as_ref(),
                    fold_chars,
                    &c2,
                )
                .and_then(|a| {
                    let id = a
                        .file_id
                        .ok_or_else(|| format!("cannot read {}", path.display()))?;
                    let mut r = a.report;
                    let names: HashSet<String> = a.names.into_iter().collect();
                    if let Some(k) = if r.segmenter.is_korean() {
                        &korean_knowledge
                    } else {
                        &knowledge
                    } {
                        r.anki = Some(BookCoverage::compute(
                            k,
                            &r.char_freq,
                            &r.word_freq,
                            &names,
                            skip_hapax,
                        ));
                    }
                    if let Some(cover) = &a.book.cover {
                        let dest = history::cover_path(&id);
                        if !dest.is_file() {
                            let _ = history::save_cover(cover, &dest);
                        }
                    }
                    // Written only when it changed, so the reading path is
                    // not rebuilt for nothing.
                    let p = Profile::from_report(&id, &r, &names);
                    let write = profile_writes.lock().unwrap_or_else(|e| e.into_inner());
                    let p_path = profile::path_in(&history_path, &id);
                    let mut changed =
                        Profile::load(&p_path).map(|o| o.digest()) != Some(p.digest());
                    if changed {
                        p.save(&p_path)?;
                    }
                    // Where its words occur, for the reading path; read only
                    // with the profile they were made with.
                    let pos_path = profile::positions_path_in(&history_path, &id);
                    if changed
                        || profile::Positions::load(&pos_path, p.digest(), p.words.len()).is_none()
                    {
                        a.positions.save(&pos_path, p.digest())?;
                        // The reading path reads them.
                        changed = true;
                    }
                    drop(write);
                    // A book opened is copied into the Library's folder; the
                    // Library's own books are copied there at start
                    // (`App::move_books`).
                    let mut stored = std::path::absolute(&path).unwrap_or_else(|_| path.clone());
                    if mode == BatchMode::Open {
                        match books::import(&books_dir, &path, Some(&id)) {
                            Ok(i) => stored = i.path,
                            Err(e) => {
                                let _ = tx.send(BatchMsg::CopyFailed(e));
                            }
                        }
                    }
                    Ok((
                        history::Entry {
                            id,
                            path: stored,
                            title: r
                                .title
                                .clone()
                                .filter(|t| !t.trim().is_empty())
                                .unwrap_or_else(|| file_stem(&path)),
                            analysed: history::now(),
                            sections: Some(r.sections.iter().map(|s| s.included).collect()),
                            inputs: thread_inputs
                                .as_ref()
                                .map(|inputs| inputs[usize::from(r.segmenter.is_korean())].joined())
                                .unwrap_or_default(),
                            stats: history::Stats::from_report(&r),
                        },
                        changed,
                    ))
                });
                match res {
                    Ok((e, changed)) => {
                        let _ = tx.send(BatchMsg::Book(Box::new(e), changed, replace));
                    }
                    Err(e) if e == analyze::CANCELLED && c2.load(Ordering::Relaxed) => break,
                    Err(e) => {
                        let _ = tx.send(BatchMsg::Failed(label, path, e));
                    }
                }
                d2.fetch_add(1, Ordering::Relaxed);
                ctx.request_repaint();
            }
            let _ = tx.send(BatchMsg::Finished);
            ctx.request_repaint();
        });
        self.batch = Some(Batch {
            mode,
            inputs,
            rx,
            done,
            total,
            current,
            cancel,
            failed: Vec::new(),
            then_open,
        });
    }

    fn poll_batch(&mut self, ctx: &egui::Context) {
        let Some(b) = &mut self.batch else {
            return;
        };
        let mode = b.mode;
        let mut finished = false;
        let mut copy_failed = None;
        let mut books_done: Vec<(Box<history::Entry>, bool, Vec<String>)> = Vec::new();
        while let Ok(m) = b.rx.try_recv() {
            match m {
                BatchMsg::Book(e, changed, replace) => books_done.push((e, changed, replace)),
                BatchMsg::Failed(label, path, e) => {
                    if mode == BatchMode::Auto
                        && let Some(entry) = self.history.all().find(|x| x.path == path)
                        && let Some(inputs) = &b.inputs
                    {
                        self.auto.failed.insert(
                            path,
                            inputs[usize::from(entry.stats.language.is_korean())].clone(),
                        );
                    }
                    b.failed.push(format!("{label}: {e}"));
                }
                BatchMsg::CopyFailed(e) => copy_failed = Some(e),
                BatchMsg::Finished => finished = true,
            }
        }
        for (e, changed, replace) in books_done {
            self.exists.set(self.history.profile(&e.id), true);
            if mode == BatchMode::Open && !replace.is_empty() {
                self.replace_library_books(&replace, &e.id, ctx);
            }
            let res = match mode {
                BatchMode::Open => self.history.record(*e, true),
                BatchMode::Refresh | BatchMode::Auto => self.history.refresh(*e),
            };
            if let Err(e) = res {
                self.history_error = Some(e);
            }
            if changed {
                self.profiles_version += 1;
            }
        }
        if let Some(e) = copy_failed {
            self.set_error("copy", e);
        }
        if !finished {
            ctx.request_repaint_after(std::time::Duration::from_millis(200));
            return;
        }
        let b = self.batch.take().unwrap();
        let stopped = b.cancel.load(Ordering::Relaxed);
        if b.mode == BatchMode::Auto && stopped {
            // Stopped by the user: not again until something changes.
            self.auto.paused = b.inputs.clone();
        }
        if let Some(f) = b.then_open
            && !stopped
        {
            self.open_replacing(f.path, f.replace, ctx);
        }
        // After opening, which clears the error line.
        if !b.failed.is_empty() {
            let what = b.failed.join("; ");
            match b.mode {
                BatchMode::Open => self.set_error("batch", format!("Could not analyse {what}")),
                BatchMode::Refresh | BatchMode::Auto => {
                    self.history_error = Some(format!("Could not update {what}"))
                }
            }
        }
    }

    /// The batch's progress, with a button to stop it.
    fn batch_status(&self, ui: &mut egui::Ui) {
        let Some(b) = &self.batch else { return };
        palette::spinner(ui);
        let done = b.done.load(Ordering::Relaxed);
        let doing = match b.mode {
            BatchMode::Open => "Analysing",
            BatchMode::Refresh => "Recalculating the Library:",
            BatchMode::Auto => "Updating the Library:",
        };
        let r = ui.label(format!(
            "{doing} {} of {}: {}",
            (done + 1).min(b.total),
            b.total,
            b.current.lock().unwrap()
        ));
        if b.mode == BatchMode::Auto {
            r.on_hover_text(
                "Known words, the user dictionary, a setting or the analysis itself changed since these books were analysed: \
                 their rows are being updated",
            );
        }
        if ui
            .small_button("Stop")
            .on_hover_text(match b.mode {
                BatchMode::Auto => {
                    "Stop after the current book; the rows updated so far stay. \
                     It starts again only when something changes"
                }
                _ => "Stop after the current book; the books analysed so far stay in the Library",
            })
            .clicked()
        {
            b.cancel.store(true, Ordering::Relaxed);
        }
    }

    fn learning_rule(ui: &mut egui::Ui, st: &mut plan::Settings) -> bool {
        ui.strong("Learning defaults");
        ui.label(
            "Shared by the reading path and Mark as read. The minimum also applies across books.",
        );
        let before = (st.read_percent, st.read_min_count);
        ui.horizontal_wrapped(|ui| {
            ui.label("Most frequent");
            ui.add(
                egui::DragValue::new(&mut st.read_percent)
                    .range(1..=100)
                    .suffix("%"),
            );
            ui.label("of words seen at least");
            ui.add(
                egui::DragValue::new(&mut st.read_min_count)
                    .range(1..=10_000)
                    .suffix(" times"),
            );
        });
        before != (st.read_percent, st.read_min_count)
    }

    fn learning_defaults(&mut self, ui: &mut egui::Ui) {
        if Self::learning_rule(ui, &mut self.plan.settings) {
            self.plan.settings_dragged = true;
            ui.ctx().request_repaint();
        }
        if let Some(err) = &self.plan.error {
            ui.colored_label(palette::error(), err);
        }
    }

    /// The reading path of the History's books.
    fn plan_view(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let mut changed = false;
        let style_on = self.style_on();
        let st = &mut self.plan.settings;
        ui.horizontal_wrapped(|ui| {
            ui.label("Learning strategy");
            egui::ComboBox::from_id_salt("strategy").selected_text(if st.mode == plan::Mode::Read { "Learn while reading" } else { "Study before each book" }).show_ui(ui, |ui| {
            changed |= ui
                .radio_value(&mut st.mode, plan::Mode::Read, "Learn while reading")
                .on_hover_text(
                    "Study nothing before a book: each book teaches the words it uses often, \
                     and the books are ordered so that each starts as easy as it can",
                )
                .changed();
            changed |= ui
                .radio_value(&mut st.mode, plan::Mode::Study, "Study before each book")
                .on_hover_text("Study unfamiliar words before each book. Choose a target percentage or a fixed number of words.")
                .changed();
            });
            ui.label("Optimise for");
            let (peak, total, peak_hover, total_hover) = match (st.mode, st.fixed) {
                (plan::Mode::Read, _) => (
                    "Easiest beginning",
                    "Fewest unknown-word encounters",
                    "Make the hardest opening as easy as possible. Each opening covers up to 20,000 words from your current position.",
                    "The order with the fewest encounters with unknown words across all books. \
                     It can put a long book early, even if it is harder to get into, \
                     because the words it teaches make the books after it easier",
                ),
                (plan::Mode::Study, false) => (
                    "Minimise peak study load",
                    "Minimise total study",
                    "Reduce the largest number of words you need to study before any single book.",
                    "Study as few new words as possible across the entire reading path. A long book may come early if its vocabulary helps with later books.",
                ),
                (plan::Mode::Study, true) => (
                    "Maximise lowest coverage",
                    "Easiest on average",
                    "Make the book with the lowest vocabulary coverage as easy as possible.",
                    "Maximise the average percentage of words you know across all books.",
                ),
            };
            egui::ComboBox::from_id_salt("objective").selected_text(if st.objective == plan::Objective::Peak { peak } else { total }).show_ui(ui, |ui| {
            changed |= ui
                .radio_value(&mut st.objective, plan::Objective::Peak, peak)
                .on_hover_text(peak_hover)
                .changed();
            changed |= ui
                .radio_value(&mut st.objective, plan::Objective::Total, total)
                .on_hover_text(total_hover)
                .changed();
            });
        });
        let read_mode = st.mode == plan::Mode::Read;
        ui.collapsing("Planning options", |ui| {
            changed |= ui
                .checkbox(&mut st.keep_series, "Keep series together")
                .on_hover_text(
                    "Read all the books of a series one after another, in order (volume 1, 2, 3…), \
                     with no other book between them. The whole series goes where it is best on the path, \
                     counting what the earlier volumes teach for the later ones. \
                     An order you set by hand is kept until you click Use the planner's order. \
                     Off: other books can come between volumes, though volumes are still read in order",
                )
                .changed();
        if read_mode {
            changed |= Self::learning_rule(ui, st);
        } else {
            ui.horizontal_wrapped(|ui| {
            changed |= ui.radio_value(&mut st.fixed, false, "Study to").changed();
            changed |= ui
                .add_enabled(
                    !st.fixed,
                    egui::DragValue::new(&mut st.target)
                        .range(50.0..=100.0)
                        .speed(0.1)
                        .max_decimals(1)
                        .suffix("%"),
                )
                .on_hover_text("As a guide, try 95% for basic comprehension or 98% for more comfortable reading. See Overview for details.")
                .changed();
            ui.label("known");
            changed |= ui.radio_value(&mut st.fixed, true, "Study").changed();
            changed |= ui
                .add_enabled(
                    st.fixed,
                    egui::DragValue::new(&mut st.learn).range(0..=20_000).speed(5.0),
                )
                .changed();
            ui.label("words per book");
            changed |= ui
                .checkbox(&mut st.incidental_on, "Words read")
                .on_hover_text(
                    "Count an unknown word read this many times in a book as learned from reading it. \
                     Off by default: how many encounters it takes varies widely, and words learned this way are often forgotten.",
                )
                .changed();
            changed |= ui
                .add_enabled(
                    st.incidental_on,
                    egui::DragValue::new(&mut st.incidental).range(2..=1000).suffix("+ times"),
                )
                .changed();
            ui.label("are learned");
            ui.label("Look ahead").on_hover_text(
                "How much the books still to come count when choosing which words to study: \
                 0 studies each book's most frequent unknown words (the fewest for that book); \
                 higher prefers words the rest of the path needs too.",
            );
            changed |= ui
                .add(
                    egui::DragValue::new(&mut st.lookahead)
                        .range(0.0..=5.0)
                        .speed(0.01)
                        .max_decimals(2),
                )
                .changed();
        });
        }
        });
        if changed {
            if ctx.input(|i| i.pointer.any_down()) {
                self.plan.settings_dragged = true;
            } else if let Err(e) = st.save() {
                self.plan.error = Some(e);
            }
        }
        if let Some(e) = &self.plan.error {
            ui.label(icons::rich(
                ui,
                RichText::new(format!("{WARNING} {e}")).color(palette::warn()),
            ));
        }

        // DuChinese imports kept off the path are not in it at all: not
        // planned, not listed as left out or as missing word data.
        let du_out = self.plan_du_out();
        let mut have = self.plan_have();
        have.retain(|id| !du_out.contains(id));
        let have_set: HashSet<&str> = have.iter().map(String::as_str).collect();
        let missing: Vec<(String, PathBuf)> = self
            .history
            .rows(self.settings.library_korean)
            .iter()
            .filter(|e| !have_set.contains(e.id.as_str()) && !du_out.contains(&e.id))
            .map(|e| (e.title.clone(), e.path.clone()))
            .collect();
        let lib = self.lib_key(have.clone());
        let st = &self.plan.settings;
        let offsets: Vec<(String, f64)> = if style_on {
            have.iter()
                .map(|id| (id.clone(), self.style_offset(id)))
                .filter(|(_, o)| *o != 0.0)
                .collect()
        } else {
            Vec::new()
        };
        let by_id_map: HashMap<&str, &history::Entry> = self
            .history
            .rows(self.settings.library_korean)
            .iter()
            .map(|e| (e.id.as_str(), e))
            .collect();
        let k = self.library_knowledge().cloned();
        let all_series: Arc<std::collections::BTreeMap<String, hanstat::series::Meta>> = {
            let rev = book_series::revision();
            let id = egui::Id::unique("plan_book_series_all");
            if let Some((r, cached)) = ctx.data(|d| {
                d.get_temp::<(
                    u64,
                    Arc<std::collections::BTreeMap<String, hanstat::series::Meta>>,
                )>(id)
            }) && r == rev
            {
                cached
            } else {
                let arc = Arc::new(book_series::all());
                ctx.data_mut(|d| d.insert_temp(id, (rev, arc.clone())));
                arc
            }
        };
        let inputs = PlanInputs {
            lib,
            knowledge: k.as_ref().map_or(0, |k| Arc::as_ptr(k) as usize),
            params: st.params(),
            // Books marked read are done with.
            books: have
                .iter()
                .filter(|id| {
                    !st.left_out.contains(id) && self.known.settings.read_book(id).is_none()
                })
                .cloned()
                .collect(),
            manual: st.manual_order(self.settings.library_korean).cloned(),
            offsets,
            // Not in the other mode, where places don't count: no replanning
            // after each page read.
            reading: if read_mode {
                have.iter()
                    .filter(|id| self.known.settings.read_book(id).is_none())
                    .filter_map(|id| {
                        let at = reading_stats::left_at(id)?;
                        let e = by_id_map.get(id.as_str())?;
                        Some(PlanPlace {
                            id: id.clone(),
                            path: e.path.clone(),
                            plain_text: e.stats.format == "TXT",
                            at,
                        })
                    })
                    .collect()
            } else {
                Vec::new()
            },
            read_counts: if read_mode {
                Arc::as_ptr(&self.across.counts) as *const () as usize
            } else {
                0
            },
            series: have
                .iter()
                .filter_map(|id| Some((id.clone(), all_series.get(id)?.clone())))
                .collect(),
        };
        if !self.plan.settings_dragged && self.plan.inputs.as_ref() != Some(&inputs) {
            // While books are being analysed, only their word data changing:
            // the plan running finishes, and the next waits a little.
            let now = ctx.input(|i| i.time);
            let wait = self.plan.started + REPLAN_SECS - now;
            let hold = self.batch.is_some()
                && self
                    .plan
                    .inputs
                    .as_ref()
                    .is_some_and(|i| i.same_but_word_data(&inputs))
                && (self.plan.job.is_some() || wait > 0.0);
            if hold {
                if wait > 0.0 {
                    ctx.request_repaint_after(std::time::Duration::from_secs_f64(wait));
                }
            } else {
                self.start_plan(inputs, ctx);
            }
        }
        let entries: Vec<&history::Entry> = self
            .history
            .rows(self.settings.library_korean)
            .iter()
            .collect();

        let mut act: Option<PlanAction> = None;
        // Books without word data.
        if self.batch.is_some() {
            ui.horizontal(|ui| self.batch_status(ui));
        } else if !missing.is_empty() {
            let can = missing.iter().filter(|(_, p)| self.exists.get(p)).count();
            ui.horizontal_wrapped(|ui| {
                ui.label(format!(
                    "Books without word data: {} of {}. Reanalyse them to add them to the path.",
                    fmt_int(missing.len() as u64),
                    fmt_int(entries.len() as u64)
                ));
                if can > 0
                    && ui
                        .button(format!("Analyse {can}"))
                        .on_hover_text("Analyse them again in the background, with their default sections and the current segmenter")
                        .clicked()
                {
                    act = Some(PlanAction::Backfill);
                }
                if can < missing.len() {
                    ui.label(
                        RichText::new(format!("Missing book files: {}.", fmt_int((missing.len() - can) as u64)))
                            .weak(),
                    );
                }
            });
        }

        let by_id: HashMap<&str, &history::Entry> =
            entries.iter().map(|e| (e.id.as_str(), *e)).collect();
        let left_out: Vec<_> = self
            .plan
            .settings
            .left_out
            .iter()
            .filter_map(|id| {
                by_id
                    .get(id.as_str())
                    .map(|e| (id.clone(), e.title.clone()))
            })
            .collect();
        let Some(res) = self
            .plan
            .result
            .as_ref()
            .filter(|r| r.key.korean == self.settings.library_korean)
        else {
            ui.add_space(20.0);
            ui.vertical_centered(|ui| {
                ui.label(
                    RichText::new(if self.plan.job.is_some() {
                        "Planning…"
                    } else if entries.is_empty() {
                        if drop_works() {
                            "No books yet. Open or drop an .epub or .txt file."
                        } else {
                            "No books yet. Open an .epub or .txt file."
                        }
                    } else if left_out.is_empty() {
                        "No books are on your reading path."
                    } else {
                        "Your reading path is empty. Add a book back from the list below."
                    })
                    .size(20.0)
                    .weak(),
                );
            });
            plan_left_out(ui, &left_out, &mut act);
            self.apply_plan_action(act, ui, ctx);
            return;
        };
        let lib = &res.lib;
        let path = &res.path;
        let fixed = matches!(path.params.study, plan::Study::Fixed(_));
        let reading_mode = matches!(path.params.study, plan::Study::Read { .. });
        let total_first = path.params.objective == plan::Objective::Total;
        let source = k
            .as_ref()
            .map(|k| match (k.from_anki, k.listed.source.is_empty()) {
                (true, true) => "Anki".to_owned(),
                (true, false) => format!("Anki + {}", k.listed.source),
                (false, _) => k.listed.source.clone(),
            })
            .unwrap_or_else(|| "nothing marked known".to_owned());
        ui.horizontal_wrapped(|ui| {
            if self.plan.job.is_some() {
                palette::spinner(ui);
            }
            let n = path.steps.len();
            ui.label(format!(
                "{} {} · you know {} of {} {} unique words ({source})",
                fmt_int(n as u64),
                if n == 1 { "book" } else { "books" },
                fmt_int(res.known_words as u64),
                if n == 1 { "its" } else { "their" },
                fmt_int(res.path_words as u64),
            ));
            if res.key.skip_hapax {
                ui.label(RichText::new("(single-occurrence words left out)").weak());
            }
            ui.label(RichText::new(format!("· planned in {:.1} s", res.secs)).weak());
        });
        // The two figures in the order the objective compares them.
        let summary = |p: &plan::Path| {
            let (peak, total) = if reading_mode {
                (
                    format!("hardest beginning {:.1}% known", p.lowest_start()),
                    format!(
                        "{}, {} learned",
                        plural(p.total_lookups(), "unknown-word encounter"),
                        plural(p.total_learned() as u64, "unique word")
                    ),
                )
            } else if fixed {
                (
                    format!("lowest coverage while reading {:.1}%", p.lowest_reading()),
                    format!(
                        "average {:.1}%",
                        p.steps.iter().map(|s| s.reading).sum::<f64>()
                            / p.steps.len().max(1) as f64
                    ),
                )
            } else {
                (
                    format!(
                        "at most {} before one book",
                        plural(p.peak() as u64, "word")
                    ),
                    format!("{} to study in all", plural(p.total_study() as u64, "word")),
                )
            };
            if total_first {
                format!("{total}, {peak}")
            } else {
                format!("{peak}, {total}")
            }
        };
        let path_summary = summary(path);
        let naive_summary = summary(&res.naive);
        let show_naive = path.steps.len() > 1
            && (res.optimised.is_some()
                || (res.naive.order() != path.order() && naive_summary != path_summary));
        let summary_tip = match (reading_mode, fixed, style_on) {
            (true, _, true) => {
                "The beginning covers up to 20,000 words from your current position. Repeated encounters with unknown words each count. Learned words are counted once. The planner subtracts each book's Writing style offset when comparing beginnings. The percentages shown exclude this adjustment."
            }
            (true, _, false) => {
                "The beginning covers up to 20,000 words from your current position. Repeated encounters with unknown words each count. Learned words are counted once."
            }
            (false, true, true) => {
                "The planner subtracts each book's Writing style offset when comparing coverage. The percentages shown exclude this adjustment."
            }
            (false, true, false) => {
                "Coverage is the share of words you know after studying for each book, counting repeats."
            }
            _ => "Study counts show how many unique words you study before each book.",
        };
        ui.horizontal_wrapped(|ui| {
            match &res.optimised {
                Some(best) => {
                    ui.label(RichText::new(format!("Your order: {path_summary}.")).strong())
                        .on_hover_text(summary_tip);
                    ui.label(format!("The planner's order: {}.", summary(best)))
                        .on_hover_text(summary_tip);
                    if ui.button("Use the planner's order").clicked() {
                        act = Some(PlanAction::Optimise);
                    }
                }
                None => {
                    ui.label(RichText::new(format!("This order: {path_summary}.")).strong())
                        .on_hover_text(summary_tip);
                }
            }
            if show_naive {
                ui.label(
                    RichText::new(format!(
                        "Reading the easiest book first, then the next: {naive_summary}."
                    ))
                    .weak(),
                )
                .on_hover_text(summary_tip);
            }
        });
        let books: Vec<usize> = path.order();
        let segs = lib.segmenters(&books);
        if segs.len() > 1 {
            ui.label(
                RichText::new(format!(
                    "The books were segmented with {}: words they share are undercounted where the segmenters split them differently.",
                    segs.join(", ")
                ))
                .weak(),
            );
        }
        // Learning while reading, books analysed before word positions were kept.
        let estimated = if reading_mode {
            books
                .iter()
                .filter(|&&b| !lib.books[b].has_positions())
                .count()
        } else {
            0
        };
        if estimated > 0 {
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(format!(
                        "{} {} an estimate of where {} words occur until analysed again (the Library does this in the background).",
                        fmt_int(estimated as u64),
                        if estimated == 1 { "book uses" } else { "books use" },
                        if estimated == 1 { "its" } else { "their" },
                    ))
                    .weak(),
                );
                if self.batch.is_none()
                    && ui
                        .small_button("Analyse now")
                        .on_hover_text("Analyse them again in the background; saved analyses make this quick")
                        .clicked()
                {
                    act = Some(PlanAction::Backfill);
                }
            });
        }
        ui.add_space(4.0);

        let style_scores: HashMap<&str, f32> = if style_on {
            self.style.store.current_for(self.settings.library_korean)
        } else {
            HashMap::new()
        };
        let style_scale = self.style_scale();
        let exists = &self.exists;
        let covers = &mut self.covers;
        let hist = &self.history;
        let n = path.steps.len();
        let query = search::Query::new(&self.library_filter);
        // The steps shown: all, or those the search matches (numbered as on the whole path).
        let shown: Vec<usize> = (0..n)
            .filter(|&i| {
                let b = &lib.books[path.steps[i].book];
                query.is_empty()
                    || match by_id.get(b.id.as_str()) {
                        Some(e) => book_matches(&query, &b.title, &e.path, std::iter::empty()),
                        None => query.matches([b.title.as_str()]),
                    }
            })
            .collect();
        if shown.is_empty() {
            ui.label(RichText::new("No book on the path matches the search.").weak());
        }
        let dash = || RichText::new("–").weak();
        let read_here = self
            .known
            .settings
            .read
            .iter()
            .filter(|b| by_id.contains_key(b.id.as_str()))
            .count();
        // Everything but the table's rows (its header, scrollbar, and the
        // lines below it) as measured last frame, so the excluded books stay
        // on screen however tall they get.
        let overhead_id = egui::Id::unique("plan-table-overhead");
        let top = ui.cursor().top();
        let overhead = ctx.data(|d| d.get_temp::<f32>(overhead_id)).unwrap_or(
            if left_out.is_empty() && read_here == 0 {
                0.0
            } else {
                72.0
            },
        );
        let table_h = (ui.available_height() - overhead).max(120.0);
        // The other columns: #, the writing style, five or six figures, and the
        // buttons' least width (with room on the right for the vertical scrollbar).
        let figures = if fixed { 5 } else { 6 };
        let fit = palette::fitter(ui);
        let others = fit(88.0
            + 96.0 * figures as f32
            + PLAN_ACTIONS_COL
            + if style_on { 130.0 } else { 0.0 });
        let book_w = title_column_width(
            ui,
            // Every step, not the search's: the columns stay put while typing.
            path.steps.iter().map(|s| lib.books[s.book].title.as_str()),
            others,
            2 + figures + style_on as usize,
        );
        let rows_h = egui::ScrollArea::horizontal()
            .id_salt("plan-table-horizontal")
            .auto_shrink([false, true])
            .show(ui, |ui| {
        plan_table_builder(ui, table_h, book_w, style_on, figures)
            .header(fit(24.0), |mut h| {
                let mut heads: Vec<(&str, &str)> = if reading_mode { vec![
                    ("#", "Reading order. \u{e13c}\u{e136} set your own order; the planner's is shown alongside. A book you have started comes first (\u{e0e6})"),
                    ("Book", "Click a title to open the book"),
                    ("Known now", "Share of words you know now, counting repeats and excluding names"),
                    ("When reached", "Share of words you will know when you reach this book, before reading it"),
                    ("Beginning", "Coverage over up to 20,000 words from your current position, including words you learn as you encounter them"),
                    ("Over the book", "Share of words you will know as you read and learn frequent words. For a book already started, only the remaining text counts."),
                    ("Teaches", "Words reading it teaches: the ones it uses often enough, and those met often enough across books"),
                    ("From earlier", "Words of this book you don't know now that the path teaches before it"),
                    ("", ""),
                ] } else { vec![
                    ("#", "Reading order. \u{e13c}\u{e136} set your own order; the planner's is shown alongside"),
                    ("Book", "Click a title to open the book"),
                    ("Known now", "Share of words you know now, counting repeats and excluding names"),
                    ("When reached", "Share of words you will know when you reach this book, before studying for it"),
                    (
                        "Study",
                        "Words to study before reading it",
                    ),
                    (
                        "If read now",
                        "Words it would take to reach the target if you read it next",
                    ),
                    ("From earlier", "Words of this book you don't know now that the path teaches before it"),
                    ("While reading", "Share of words you will know while reading, after studying"),
                    ("", ""),
                ] };
                if fixed {
                    heads.remove(5);
                }
                if style_on {
                    heads.insert(
                        2,
                        (
                            "Writing style",
                            if reading_mode || fixed {
                                "How hard the prose is when you know its words (\u{e270}); the planner adjusts coverage before comparing orders"
                            } else {
                                "How hard the prose is when you know its words (\u{e270}); the planner raises the target for harder prose and lowers it for easier prose"
                            },
                        ),
                    );
                }
                for (t, hover) in heads {
                    h.col(|ui| {
                        ui.strong(t).on_hover_text(icons::rich(ui, hover));
                    });
                }
            })
            .body(|body| {
                body.rows(fit(COVER_ROW), shown.len(), |mut row| {
                    let i = shown[row.index()];
                    let s = &path.steps[i];
                    let b = &lib.books[s.book];
                    let e = by_id.get(b.id.as_str());
                    row.col(|ui| {
                        ui.label(RichText::new(format!("{}", i + 1)).strong());
                        // A series is read in volume order.
                        let after_volume = i > 0 && lib.precedes(path.steps[i - 1].book, s.book);
                        let before_volume = i + 1 < n && lib.precedes(s.book, path.steps[i + 1].book);
                        if ui
                            .add_enabled(query.is_empty() && i > 0 && !after_volume, egui::Button::new(icons::glyph(ui.ctx(), CARET_UP, false)).small())
                            .on_hover_text("Read earlier")
                            .on_disabled_hover_text(if !query.is_empty() { "Clear the search to reorder books" } else if after_volume { "The book above is an earlier volume of its series" } else { "This is the first book on the path" })
                            .clicked()
                        {
                            act = Some(PlanAction::Move(i, -1));
                        }
                        if ui
                            .add_enabled(query.is_empty() && i + 1 < n && !before_volume, egui::Button::new(icons::glyph(ui.ctx(), CARET_DOWN, false)).small())
                            .on_hover_text("Read later")
                            .on_disabled_hover_text(if !query.is_empty() { "Clear the search to reorder books" } else if before_volume { "The book below is a later volume of its series" } else { "This is the last book on the path" })
                            .clicked()
                        {
                            act = Some(PlanAction::Move(i, 1));
                        }
                    });
                    row.col(|ui| {
                        let tex = covers.get_or_request(ctx, &b.id, hist.cover(&b.id));
                        let (w, h) = COVER_SIZE;
                        match tex {
                            Some(t) => {
                                let [tw, th] = t.size().map(|x| x as f32);
                                let k = (w / tw).min(h / th);
                                ui.allocate_ui(egui::vec2(w, h), |ui| {
                                    ui.centered_and_justified(|ui| {
                                        ui.add(
                                            egui::Image::new(t)
                                                .fit_to_exact_size(egui::vec2(tw * k, th * k))
                                                .corner_radius(2.0),
                                        );
                                    });
                                });
                            }
                            None => {
                                ui.allocate_space(egui::vec2(w, h));
                            }
                        }
                        ui.add_space(6.0);
                        let hover = format!(
                            "{}\n{} · {} unique words, {} total",
                            e.map(|e| e.path.display().to_string()).unwrap_or_default(),
                            b.segmenter,
                            fmt_int(b.unique_words() as u64),
                            fmt_int(b.running_words()),
                        );
                        // Display the Reader's position, which is available even when
                        // the planner has no matching chapter in the analysis.
                        if let Some(p) = e.and_then(|e| chapter_lengths::saved_progress(&b.id, &e.path, ctx))
                            .filter(|&p| p >= 0.01)
                        {
                            let tip = if s.from.is_some() {
                                if e.is_some_and(|e| e.stats.format == "TXT") || !b.has_positions() {
                                    "Saved reading position. The planner starts here and estimates the remaining words from overall progress."
                                } else {
                                    "Saved reading position. The planner starts here and uses the rest of the book."
                                }
                            } else {
                                "Saved reading position"
                            };
                            reading_progress_badge(ui, p).on_hover_text(tip);
                        }
                        match e.filter(|e| exists.get(&e.path)) {
                            Some(e) => {
                                if ui.link(&b.title).on_hover_text(hover).clicked() {
                                    act = Some(PlanAction::Open(e.path.clone()));
                                }
                            }
                            None => {
                                ui.label(RichText::new(&b.title).weak()).on_hover_text(hover);
                            }
                        }
                    });
                    if style_on {
                        row.col(|ui| match style_scores.get(b.id.as_str()) {
                            Some(&x) => {
                                let t = ui.label(format!("{} · {}", style_scale.pct(x), style::label(x)));
                                let mut hover = style_scale.hover(x);
                                if s.offset.abs() >= 0.05 {
                                    hover.push_str("\n\n");
                                    hover.push_str(&match path.params.study {
                                        plan::Study::Target(target) => format!(
                                            "Target {:.1}% ({:+.1} points for its writing style)",
                                            (target + s.offset).clamp(0.0, 100.0),
                                            s.offset
                                        ),
                                        plan::Study::Fixed(_) => format!(
                                            "Counts as read at {:.1}% ({:+.1} points for its writing style)",
                                            s.reading - s.offset,
                                            -s.offset
                                        ),
                                        plan::Study::Read { .. } => format!(
                                            "Counts as starting at {:.1}% ({:+.1} points for its writing style)",
                                            s.start - s.offset,
                                            -s.offset
                                        ),
                                    });
                                }
                                t.on_hover_text(hover);
                            }
                            None => {
                                ui.label(dash()).on_hover_text("Not rated yet");
                            }
                        });
                    }
                    row.col(|ui| {
                        ui.label(format!("{:.1}%", s.now));
                    });
                    row.col(|ui| {
                        let up = s.reached - s.now;
                        let t = ui.label(format!("{:.1}%", s.reached));
                        if up >= 0.05 {
                            t.on_hover_text(format!("+{up:.1} points from the books before it"));
                        }
                    });
                    if reading_mode {
                        let estimate = if b.has_positions() {
                            ""
                        } else {
                            "\n\nAn estimate: where its words occur isn't known until it is analysed again."
                        };
                        row.col(|ui| {
                            // Coloured by the difficulty, writing style included.
                            let d = Difficulty::from_percent(s.start - s.offset);
                            ui.label(RichText::new(format!("{:.1}%", s.start)).color(difficulty_color(d)))
                                .on_hover_text(format!("{}: {}{estimate}", d.label(), d.description()));
                        });
                        row.col(|ui| {
                            ui.label(format!("{:.1}%", s.reading));
                        });
                        row.col(|ui| {
                            let t = ui.label(RichText::new(fmt_int(s.learned.len() as u64)).strong());
                            let left = (100.0 - s.reading) / 100.0;
                            let per1k = if left > 0.0 { left * 1000.0 } else { 0.0 };
                            let mut hover = format!(
                                "{} while reading{}: {:.0} per 1,000 words, counting repeats",
                                plural(s.lookups, "unknown-word encounter"),
                                if s.from.is_some() { " (the rest of it)" } else { "" },
                                per1k,
                            );
                            if s.from.is_some() {
                                hover.push_str(&format!(
                                    "\n{} of the words it teaches met often enough already, where you are",
                                    fmt_int(s.learned_so_far as u64)
                                ));
                            }
                            t.on_hover_text(hover);
                        });
                        row.col(|ui| {
                            ui.label(fmt_int(s.gained as u64));
                        });
                    } else {
                    row.col(|ui| {
                        ui.label(RichText::new(fmt_int(s.study.len() as u64)).strong());
                    });
                    if !fixed { row.col(|ui| match s.study_now {
                        Some(x) => {
                            ui.label(fmt_int(x as u64));
                        }
                        None => {
                            ui.label(dash());
                        }
                    }); }
                    row.col(|ui| {
                        let t = ui.label(fmt_int(s.gained as u64));
                        if s.by_reading > 0 {
                            t.on_hover_text(format!(
                                "Reading it teaches {} more (read {}+ times)",
                                fmt_int(s.by_reading as u64),
                                path.params.incidental.unwrap_or(0)
                            ));
                        }
                    });
                    row.col(|ui| {
                        // Coloured by the difficulty, writing style included.
                        let d = Difficulty::from_percent(s.reading - s.offset);
                        ui.label(RichText::new(format!("{:.1}%", s.reading)).color(difficulty_color(d)))
                            .on_hover_text(format!("{}: {}", d.label(), d.description()));
                    });
                    }
                    row.col(|ui| {
                        let (any, hover) = if reading_mode {
                            (
                                !s.learned.is_empty(),
                                "Save the words it teaches (word, tab, count in the book): study them first, or make Anki cards from them while reading",
                            )
                        } else {
                            (
                                !s.study.is_empty(),
                                "Save the words to study before it (word, tab, count in the book): import it as a word list once learned, or make Anki cards from it",
                            )
                        };
                        if ui
                            .add_enabled(any, egui::Button::new(icons::glyph(ui.ctx(), FLOPPY_DISK, false)).small())
                            .on_hover_text(hover)
                            .on_disabled_hover_text("There are no words to save for this book")
                            .clicked()
                        {
                            act = Some(PlanAction::SaveList(i));
                        }
                        if ui
                            .small_button(icons::glyph(ui.ctx(), CHECK, false))
                            .on_hover_text("Mark as read to remove this book from the reading path and choose whether to count its frequent words as known.")
                            .clicked()
                        {
                            act = Some(PlanAction::MarkRead(b.id.clone()));
                        }
                        if ui
                            .small_button(icons::glyph(ui.ctx(), X, false))
                            .on_hover_text("Leave it out of the path without marking it read")
                            .clicked()
                        {
                            act = Some(PlanAction::LeaveOut(b.id.clone()));
                        }
                    });
                });
            })
        })
        .inner
        .inner_rect
        .height();
        if read_here > 0 {
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(format!(
                        "{read_here} {} marked read {} not on the path.",
                        if read_here == 1 { "book" } else { "books" },
                        if read_here == 1 { "is" } else { "are" },
                    ))
                    .weak(),
                )
                .on_hover_text(icons::rich(
                    ui,
                    format!("Unmark one with its {CHECK} in the Library's Books tab"),
                ));
            });
        }
        plan_left_out(ui, &left_out, &mut act);
        let measured = (ui.cursor().top() - top - rows_h).max(0.0);
        if (measured - overhead).abs() > 0.5 {
            ctx.data_mut(|d| d.insert_temp(overhead_id, measured));
            ctx.request_repaint();
        }
        self.apply_plan_action(act, ui, ctx);
    }

    fn apply_plan_action(&mut self, act: Option<PlanAction>, ui: &egui::Ui, ctx: &egui::Context) {
        let Some(act) = act else { return };
        let st = &mut self.plan.settings;
        let mut save_settings = true;
        match act {
            PlanAction::Open(p) => {
                save_settings = false;
                self.open(p, ctx);
            }
            PlanAction::Move(i, d) => {
                let Some(res) = &self.plan.result else { return };
                let mut ids: Vec<String> = res
                    .path
                    .steps
                    .iter()
                    .map(|s| res.lib.books[s.book].id.clone())
                    .collect();
                let j = (i as isize + d) as usize;
                ids.swap(i, j);
                st.set_manual_order(self.settings.library_korean, ids);
            }
            PlanAction::LeaveOut(id) => {
                if !st.left_out.contains(&id) {
                    st.left_out.push(id);
                }
            }
            PlanAction::Include(id) => st.left_out.retain(|x| *x != id),
            PlanAction::MarkRead(id) => {
                save_settings = false;
                self.open_read_dialog(&id);
            }
            PlanAction::Optimise => {
                st.clear_manual_order(self.settings.library_korean);
            }
            PlanAction::SaveList(i) => {
                save_settings = false;
                let Some(res) = &self.plan.result else { return };
                let s = &res.path.steps[i];
                let title = &res.lib.books[s.book].title;
                let teaches = matches!(res.path.params.study, plan::Study::Read { .. });
                let mut text = if teaches {
                    format!(
                        "# Words {title} teaches (step {} of the reading path), with their counts in the book\n",
                        i + 1
                    )
                } else {
                    format!(
                        "# Words to study before {title} (step {} of the reading path), with their counts in the book\n",
                        i + 1
                    )
                };
                let words = if teaches { &s.learned } else { &s.study };
                for (w, n) in res.lib.study_list(s.book, words) {
                    text.push_str(&format!("{w}\t{n}\n"));
                }
                let name: String = title
                    .chars()
                    .map(|c| {
                        if r#"<>:"/\|?*"#.contains(c) || c.is_control() {
                            '_'
                        } else {
                            c
                        }
                    })
                    .collect();
                let file = if teaches {
                    "words it teaches"
                } else {
                    "study list"
                };
                if let Some(m) = save(&format!("{} - {file}.txt", name.trim()), "txt", text) {
                    self.toast = Some((m, ui.input(|i| i.time) + 3.0));
                }
            }
            PlanAction::Backfill => {
                save_settings = false;
                let have = self.plan_have();
                let no_positions = self.plan_no_positions();
                let du_out = self.plan_du_out();
                let todo: Vec<BatchItem> = self
                    .history
                    .rows(self.settings.library_korean)
                    .iter()
                    .filter(|e| !have.contains(&e.id) || no_positions.contains(&e.id))
                    .filter(|e| !du_out.contains(&e.id))
                    .filter(|e| e.path.is_file())
                    .map(Self::library_item)
                    .collect();
                self.plan.error = None;
                self.start_batch(todo, None, BatchMode::Refresh, ctx);
            }
        }
        if save_settings && let Err(e) = self.plan.settings.save() {
            self.plan.error = Some(e);
        }
    }
}

/// A book's reading speed: `speed` where changed from `default` (the ⚙
/// menu's), with a button to go back to it.
/// The reading speed estimates use: measured in the reader unless set by
/// hand (see [`App::cpm`]).
impl App {
    /// Chinese characters a minute: the speed measured in the reader, or
    /// the one in Settings when it is set by hand or nothing is measured yet.
    pub(crate) fn cpm(&self) -> f32 {
        if self.settings.cpm_by_hand {
            return self.settings.cpm;
        }
        reading_stats::measured_now().map_or(self.settings.cpm, |v| v as f32)
    }

    /// [`App::cpm`] for Korean books: Hangul syllables a minute.
    pub(crate) fn ko_cpm(&self) -> f32 {
        if self.settings.ko_cpm_by_hand {
            return self.settings.ko_cpm;
        }
        reading_stats::measured_now_of(true).map_or(self.settings.ko_cpm, |v| v as f32)
    }

    /// Characters a minute, for [`library_stats::reading_minutes`].
    pub(crate) fn speeds(&self) -> f64 {
        self.cpm() as f64
    }
}

fn speed_input(
    ui: &mut egui::Ui,
    speed: &mut Option<f32>,
    default: f32,
    range: std::ops::RangeInclusive<f32>,
    step: f64,
    suffix: &str,
) {
    let mut v = speed.unwrap_or(default);
    if ui
        .add(
            egui::DragValue::new(&mut v)
                .range(range)
                .speed(step)
                .suffix(suffix),
        )
        .on_hover_text(icons::rich(ui, format!("This book only, to try another speed. The default is your speed measured in the reader, or the one set in Settings ({GEAR})")))
        .changed()
    {
        *speed = Some(v);
    }
    if speed.is_some_and(|s| s != default)
        && ui
            .small_button(icons::glyph(ui.ctx(), ARROW_COUNTER_CLOCKWISE, false))
            .on_hover_text(format!("Back to the default, {default:.0}{suffix}"))
            .clicked()
    {
        *speed = None;
    }
}

/// Library row `e` brought up to date from its saved word data, when only
/// the known words (or the hapax setting) changed; `None` if the word data
/// lacks what that needs (written before character counts were kept).
fn coverage_only(
    e: &history::Entry,
    knowledge: Option<&anki::Knowledge>,
    skip_hapax: bool,
    history_path: &Path,
    inputs: Option<&Inputs>,
) -> Option<history::Entry> {
    let inputs = inputs?;
    let p = Profile::load(&profile::path_in(history_path, &e.id))?;
    let chars = p.chars.as_ref()?;
    let names: HashSet<String> = p.names.iter().cloned().collect();
    let known = knowledge.map(|k| {
        history::Known::from_coverage(&BookCoverage::compute(
            k, chars, &p.words, &names, skip_hapax,
        ))
    });
    let mut e = e.clone();
    e.stats.known = known;
    e.inputs = inputs.joined();
    Some(e)
}

/// The segmenter a Library row names (`SegmenterKind::label`); `Auto` if none does.
fn segmenter_by_label(label: &str) -> SegmenterKind {
    [
        SegmenterKind::Ckip,
        SegmenterKind::Ltp,
        SegmenterKind::Jieba,
    ]
    .into_iter()
    .find(|k| k.label() == label)
    .unwrap_or(SegmenterKind::Auto)
}

fn status_debug_bytes(s: Status) -> &'static [u8] {
    match s {
        Status::NotInAnki => b"NotInAnki",
        Status::New => b"New",
        Status::Learning => b"Learning",
        Status::Listed => b"Listed",
        Status::Young => b"Young",
        Status::Mature => b"Mature",
    }
}

/// A digest of everything [`BookCoverage::compute`] and a Library row read
/// from the known words.
fn knowledge_digest(k: &anki::Knowledge) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    let mut words: Vec<(&String, &Status)> = k.words.iter().collect();
    words.sort_unstable();
    h.update((words.len() as u64).to_le_bytes());
    for (w, s) in words {
        h.update((w.len() as u64).to_le_bytes());
        h.update(w.as_bytes());
        h.update(status_debug_bytes(*s));
        h.update([0]);
    }
    let mut chars: Vec<(&char, &Status)> = k.chars.iter().collect();
    chars.sort_unstable();
    h.update((chars.len() as u64).to_le_bytes());
    for (c, s) in chars {
        h.update(u32::from(*c).to_le_bytes());
        h.update(status_debug_bytes(*s));
        h.update([0]);
    }
    h.update([u8::from(k.fold), u8::from(k.from_anki)]);
    h.update(k.listed.source.as_bytes());
    h.finalize()[..12]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Width of a Library table's Book column (a cover, then the title): as
/// wide as the longest of `titles`, but no wider than the `n` other columns,
/// `others` wide together, leave, and at least 140 points (longer titles
/// are cut with "…").
fn title_column_width<'a>(
    ui: &egui::Ui,
    titles: impl Iterator<Item = &'a str>,
    others: f32,
    n: usize,
) -> f32 {
    let font = egui::TextStyle::Body.resolve(ui.style());
    let list: Vec<&'a str> = titles.collect();
    let key = {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        font.size.to_bits().hash(&mut h);
        palette::text_scale(ui.ctx()).to_bits().hash(&mut h);
        list.len().hash(&mut h);
        for t in &list {
            t.hash(&mut h);
        }
        h.finish()
    };
    let cache_id = ui.scope_id().with("title_col_longest");
    let longest = if let Some((k, w)) = ui.ctx().data(|d| d.get_temp::<(u64, f32)>(cache_id))
        && k == key
    {
        w
    } else {
        let p = ui.painter();
        let w = list
            .iter()
            .map(|t| {
                p.layout_no_wrap((*t).to_owned(), font.clone(), Color32::WHITE)
                    .size()
                    .x
            })
            .fold(0.0, f32::max);
        ui.ctx().data_mut(|d| d.insert_temp(cache_id, (key, w)));
        w
    };
    let gap = ui.spacing().item_spacing.x;
    // The cover, 6 points, and the spacing either side of them; a little
    // slack so the last letter isn't cut.
    let want = COVER_SIZE.0 + 6.0 + 2.0 * gap + longest + 4.0;
    // Between the columns, and room for the scroll bar.
    let room = ui.available_width() - others - gap * n as f32 - 12.0;
    want.min(room).max(140.0)
}

/// Size cover thumbnails are drawn at in the History table (points), and its row height.
const COVER_SIZE: (f32, f32) = (32.0, 44.0);
const COVER_ROW: f32 = 50.0;
/// The Library's 📕 Read column.
const READ_COL: f32 = 76.0;
/// Least width of the Reading path's actions column (save, mark read, leave
/// out), including right-side room so the vertical scrollbar never covers `X`.
const PLAN_ACTIONS_COL: f32 = 120.0;

fn plan_table_builder(
    ui: &mut egui::Ui,
    table_h: f32,
    book_w: f32,
    style_on: bool,
    figures: usize,
) -> TableBuilder<'_> {
    let fit = palette::fitter(ui);
    TableBuilder::new(ui)
        .id_salt("plan_table")
        .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
        .striped(true)
        .max_scroll_height(table_h)
        .column(Column::exact(fit(88.0)))
        .column(Column::exact(book_w).clip(true))
        .columns(Column::exact(fit(130.0)), style_on as usize)
        .columns(Column::exact(fit(96.0)), figures)
        .column(Column::remainder().at_least(fit(PLAN_ACTIONS_COL)))
}

fn cmp_opt<T: Ord>(a: Option<T>, b: Option<T>, desc: bool) -> std::cmp::Ordering {
    match (a, b) {
        (Some(a), Some(b)) => {
            if desc {
                b.cmp(&a)
            } else {
                a.cmp(&b)
            }
        }
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => std::cmp::Ordering::Equal,
    }
}

fn section_kind_rank(k: SectionKind) -> u8 {
    match k {
        SectionKind::FrontMatter => 0,
        SectionKind::NonLinear => 1,
        SectionKind::Nav => 2,
        SectionKind::Body => 3,
    }
}

fn suggest_note_rank(c: &Candidate) -> u8 {
    if c.recommended {
        0
    } else if c.in_dictionary {
        3
    } else if c.split_occurrences() == c.occurrences {
        2
    } else {
        1
    }
}

fn sort_char_rows(
    rows: &mut [usize],
    freq: &[(char, u32)],
    cum: &[f64],
    status: Option<&[Status]>,
    (col, desc): (CharCol, bool),
) {
    // Ties stay in frequency order.
    rows.sort_by(|&a, &b| {
        let o = match col {
            CharCol::Rank => a.cmp(&b),
            CharCol::Char | CharCol::CodePoint => freq[a].0.cmp(&freq[b].0),
            CharCol::Count | CharCol::Percent => freq[a].1.cmp(&freq[b].1),
            CharCol::Cumulative => cum[a].total_cmp(&cum[b]),
            CharCol::Status => status.map_or(std::cmp::Ordering::Equal, |s| s[a].cmp(&s[b])),
        };
        (if desc { o.reverse() } else { o }).then(a.cmp(&b))
    });
}

fn sort_word_rows(
    rows: &mut [usize],
    freq: &[(String, u32)],
    cum: &[f64],
    status: Option<&[Status]>,
    (col, desc): (WordCol, bool),
) {
    match col {
        // Each length counted once, not at every comparison.
        WordCol::Length => {
            rows.sort_by_cached_key(|&i| {
                let n = freq[i].0.chars().count();
                (if desc { usize::MAX - n } else { n }, i)
            });
        }
        _ => rows.sort_by(|&a, &b| {
            let o = match col {
                WordCol::Rank => a.cmp(&b),
                WordCol::Word => freq[a].0.cmp(&freq[b].0),
                WordCol::Count | WordCol::Percent => freq[a].1.cmp(&freq[b].1),
                WordCol::Cumulative => cum[a].total_cmp(&cum[b]),
                WordCol::Status => status.map_or(std::cmp::Ordering::Equal, |s| s[a].cmp(&s[b])),
                WordCol::Length => unreachable!(),
            };
            // Ties stay in frequency order.
            (if desc { o.reverse() } else { o }).then(a.cmp(&b))
        }),
    }
}

fn sort_section_rows(
    rows: &mut [usize],
    sections: &[analyze::SectionRow],
    included: &[bool],
    (col, desc): (SectionCol, bool),
) {
    match col {
        SectionCol::Label => {
            let keys: Vec<String> = sections.iter().map(|s| s.label.to_lowercase()).collect();
            rows.sort_by(|&a, &b| {
                let o = keys[a]
                    .cmp(&keys[b])
                    .then_with(|| sections[a].label.cmp(&sections[b].label));
                (if desc { o.reverse() } else { o }).then(a.cmp(&b))
            });
        }
        _ => rows.sort_by(|&a, &b| {
            let (sa, sb) = (&sections[a], &sections[b]);
            let o = match col {
                SectionCol::Included => included[a].cmp(&included[b]),
                SectionCol::Index => a.cmp(&b),
                SectionCol::Label => unreachable!(),
                SectionCol::Kind => section_kind_rank(sa.kind).cmp(&section_kind_rank(sb.kind)),
                SectionCol::Chars => sa.han.cmp(&sb.han),
                SectionCol::UniqueChars => sa.unique_han.cmp(&sb.unique_han),
                SectionCol::NewChars => {
                    return cmp_opt(sa.new_han, sb.new_han, desc).then(a.cmp(&b));
                }
                SectionCol::Words => sa.words.cmp(&sb.words),
                SectionCol::UniqueWords => sa.unique_words.cmp(&sb.unique_words),
                SectionCol::NewWords => {
                    return cmp_opt(sa.new_words, sb.new_words, desc).then(a.cmp(&b));
                }
            };
            (if desc { o.reverse() } else { o }).then(a.cmp(&b))
        }),
    }
}

fn sort_suggest_rows(
    rows: &mut [usize],
    cands: &[Candidate],
    selected: &HashSet<String>,
    merged: Option<&anki::Knowledge>,
    (col, desc): (SuggestCol, bool),
) {
    rows.sort_by(|&a, &b| {
        let (ca, cb) = (&cands[a], &cands[b]);
        let o = match col {
            SuggestCol::Selected => selected
                .contains(&ca.word)
                .cmp(&selected.contains(&cb.word)),
            SuggestCol::Word => ca.word.cmp(&cb.word),
            SuggestCol::Status => merged.map_or(std::cmp::Ordering::Equal, |k| {
                k.word(&ca.word).cmp(&k.word(&cb.word))
            }),
            SuggestCol::Occurrences => ca.occurrences.cmp(&cb.occurrences),
            SuggestCol::Wrong => {
                let ratio =
                    |c: &Candidate| c.split_occurrences() as f64 / c.occurrences.max(1) as f64;
                ca.split_occurrences()
                    .cmp(&cb.split_occurrences())
                    .then_with(|| ratio(ca).total_cmp(&ratio(cb)))
            }
            SuggestCol::Dependency => ca.dependency.total_cmp(&cb.dependency),
            SuggestCol::BoundaryFreedom => ca
                .left_entropy
                .min(ca.right_entropy)
                .total_cmp(&cb.left_entropy.min(cb.right_entropy)),
            SuggestCol::Note => suggest_note_rank(ca).cmp(&suggest_note_rank(cb)),
        };
        (if desc { o.reverse() } else { o }).then(a.cmp(&b))
    });
}

#[cfg(test)]
mod sort_tests {
    use super::*;

    #[test]
    fn a_saved_txt_chapter_starts_the_book_on_the_reading_path() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.txt");
        std::fs::write(
            &path,
            format!(
                "第一章 开头\n\n{}\n\n第二章 后续\n\n{}",
                "春天到了。".repeat(25),
                "花朵盛开。".repeat(75)
            ),
        )
        .unwrap();
        let analysed =
            profile::analyse_file(&path, SegmenterKind::Jieba, None, &[], &[], None, false)
                .unwrap();
        let id = "plan-txt-progress-test";
        let profile = Profile::from_report(id, &analysed.report, &analysed.names);
        let mut library = plan::Library::build_with(
            false,
            false,
            vec![("Book".to_owned(), profile, Some(analysed.positions))],
        );
        let epub = reader::epub::Epub::open(&path).unwrap();
        let spine = epub.toc[1].spine;
        let place = PlanPlace {
            id: id.to_owned(),
            path,
            plain_text: true,
            at: reading_stats::LeftAt {
                spine: spine as u32,
                offset: 0,
                saved: 42,
            },
        };
        assert!(
            library.books[0]
                .running_word_at(&epub.spine[spine], 0.0)
                .is_none()
        );
        assert!(
            library.set_reading(|book| place.running_word(book).map(|word| (word, place.at.saved)))
        );
        let lengths = chapter_lengths::get(id).unwrap();
        let progress = chapter_lengths::through(&lengths, place.at);
        assert!((0.20..0.30).contains(&progress));
        let params = plan::Settings::default().params();
        assert_eq!(library.started(&params, &[0]), [0]);
        let plan = library.evaluate(&library.known(None), &params, &[0]);
        assert!((plan.steps[0].from.unwrap() - f64::from(progress)).abs() < 0.01);
        chapter_lengths::forget(id);
    }

    #[test]
    fn char_table_sorts_all_columns() {
        let freq = [('的', 100), ('一', 50), ('了', 50), ('不', 10)];
        let cum = [47.62, 71.43, 95.24, 100.0];
        let status = [
            Status::Mature,
            Status::NotInAnki,
            Status::Learning,
            Status::Young,
        ];
        let run = |col, desc| {
            let mut rows = vec![0, 1, 2, 3];
            sort_char_rows(&mut rows, &freq, &cum, Some(&status), (col, desc));
            rows
        };

        assert_eq!(run(CharCol::Rank, false), vec![0, 1, 2, 3]);
        assert_eq!(run(CharCol::Rank, true), vec![3, 2, 1, 0]);
        // Code point order: 一 (4E00) < 不 (4E0D) < 了 (4E86) < 的 (7684)
        assert_eq!(run(CharCol::Char, false), vec![1, 3, 2, 0]);
        assert_eq!(run(CharCol::CodePoint, false), vec![1, 3, 2, 0]);
        assert_eq!(run(CharCol::CodePoint, true), vec![0, 2, 3, 1]);
        // Count & Percent preserve frequency tie-order (1 before 2)
        assert_eq!(run(CharCol::Count, true), vec![0, 1, 2, 3]);
        assert_eq!(run(CharCol::Count, false), vec![3, 1, 2, 0]);
        assert_eq!(run(CharCol::Percent, true), vec![0, 1, 2, 3]);
        assert_eq!(run(CharCol::Percent, false), vec![3, 1, 2, 0]);
        // Cumulative %
        assert_eq!(run(CharCol::Cumulative, true), vec![3, 2, 1, 0]);
        assert_eq!(run(CharCol::Cumulative, false), vec![0, 1, 2, 3]);
        // Status: NotInAnki < Learning < Young < Mature
        assert_eq!(run(CharCol::Status, false), vec![1, 2, 3, 0]);
        assert_eq!(run(CharCol::Status, true), vec![0, 3, 2, 1]);
    }

    #[test]
    fn word_table_sorts_all_columns() {
        let freq = [
            ("我们".to_owned(), 80),
            ("一".to_owned(), 40),
            ("不知道".to_owned(), 40),
            ("可以".to_owned(), 10),
        ];
        let cum = [47.06, 70.59, 94.12, 100.0];
        let status = [
            Status::Young,
            Status::Mature,
            Status::NotInAnki,
            Status::Listed,
        ];
        let run = |col, desc| {
            let mut rows = vec![0, 1, 2, 3];
            sort_word_rows(&mut rows, &freq, &cum, Some(&status), (col, desc));
            rows
        };

        assert_eq!(run(WordCol::Rank, false), vec![0, 1, 2, 3]);
        assert_eq!(run(WordCol::Word, false), vec![1, 2, 3, 0]);
        assert_eq!(run(WordCol::Count, true), vec![0, 1, 2, 3]);
        assert_eq!(run(WordCol::Count, false), vec![3, 1, 2, 0]);
        assert_eq!(run(WordCol::Percent, false), vec![3, 1, 2, 0]);
        assert_eq!(run(WordCol::Cumulative, true), vec![3, 2, 1, 0]);
        assert_eq!(run(WordCol::Status, false), vec![2, 3, 0, 1]);
        assert_eq!(run(WordCol::Length, true), vec![2, 0, 3, 1]);
        assert_eq!(run(WordCol::Length, false), vec![1, 0, 3, 2]);
    }

    #[test]
    fn section_table_sorts_all_columns_and_keeps_none_last() {
        let sections = [
            analyze::SectionRow {
                label: "Chapter 2".into(),
                kind: SectionKind::Body,
                included: true,
                han: 500,
                unique_han: 200,
                new_han: Some(50),
                words: 300,
                unique_words: 150,
                new_words: Some(40),
            },
            analyze::SectionRow {
                label: "Contents".into(),
                kind: SectionKind::Nav,
                included: false,
                han: 40,
                unique_han: 30,
                new_han: None,
                words: 20,
                unique_words: 15,
                new_words: None,
            },
            analyze::SectionRow {
                label: "chapter 1".into(),
                kind: SectionKind::FrontMatter,
                included: true,
                han: 800,
                unique_han: 350,
                new_han: Some(350),
                words: 450,
                unique_words: 220,
                new_words: Some(220),
            },
        ];
        let included = [true, false, true];
        let run = |col, desc| {
            let mut rows = vec![0, 1, 2];
            sort_section_rows(&mut rows, &sections, &included, (col, desc));
            rows
        };

        assert_eq!(run(SectionCol::Included, true), vec![0, 2, 1]);
        assert_eq!(run(SectionCol::Included, false), vec![1, 0, 2]);
        assert_eq!(run(SectionCol::Index, false), vec![0, 1, 2]);
        assert_eq!(run(SectionCol::Index, true), vec![2, 1, 0]);
        // Case-insensitive: chapter 1 < Chapter 2 < Contents
        assert_eq!(run(SectionCol::Label, false), vec![2, 0, 1]);
        assert_eq!(run(SectionCol::Label, true), vec![1, 0, 2]);
        // Kind: FrontMatter (0) < Nav (2) < Body (3)
        assert_eq!(run(SectionCol::Kind, false), vec![2, 1, 0]);
        assert_eq!(run(SectionCol::Chars, true), vec![2, 0, 1]);
        assert_eq!(run(SectionCol::UniqueChars, false), vec![1, 0, 2]);
        // Excluded section (None) stays last in both asc and desc
        assert_eq!(run(SectionCol::NewChars, true), vec![2, 0, 1]);
        assert_eq!(run(SectionCol::NewChars, false), vec![0, 2, 1]);
        assert_eq!(run(SectionCol::Words, true), vec![2, 0, 1]);
        assert_eq!(run(SectionCol::UniqueWords, false), vec![1, 0, 2]);
        assert_eq!(run(SectionCol::NewWords, true), vec![2, 0, 1]);
        assert_eq!(run(SectionCol::NewWords, false), vec![0, 2, 1]);
    }

    #[test]
    fn suggest_table_sorts_all_columns() {
        let cand = |word: &str,
                    occ: u32,
                    kept: u32,
                    dep: f64,
                    hl: f64,
                    hr: f64,
                    in_dict: bool,
                    rec: bool| Candidate {
            word: word.to_owned(),
            occurrences: occ,
            kept_whole: kept,
            cohesion: 10.0,
            dependency: dep,
            left_entropy: hl,
            right_entropy: hr,
            in_dictionary: in_dict,
            recommended: rec,
        };
        let cands = [
            cand("林婉儿", 30, 5, 0.95, 2.5, 1.8, false, true), // recommended, wrong 25, bf 1.8
            cand("张小凡", 40, 40 - 10, 0.70, 3.0, 2.2, false, false), // plain, wrong 10 (25%), bf 2.2
            cand("青云门", 10, 0, 0.85, 1.1, 2.9, false, false), // always split, wrong 10 (100%), bf 1.1
            cand("不知道", 50, 20, 0.60, 4.0, 3.5, true, false), // general word, wrong 30, bf 3.5
        ];
        let selected: HashSet<String> = ["林婉儿".to_owned(), "青云门".to_owned()].into();
        let mut knowledge = anki::Knowledge::empty(false);
        knowledge.words.insert("不知道".to_owned(), Status::Mature);
        knowledge
            .words
            .insert("张小凡".to_owned(), Status::Learning);

        let run = |col, desc| {
            let mut rows = vec![0, 1, 2, 3];
            sort_suggest_rows(&mut rows, &cands, &selected, Some(&knowledge), (col, desc));
            rows
        };

        assert_eq!(run(SuggestCol::Selected, true), vec![0, 2, 1, 3]);
        assert_eq!(run(SuggestCol::Selected, false), vec![1, 3, 0, 2]);
        // Code point order: 不 (4E0D) < 张 (5F20) < 林 (6797) < 青 (9752)
        assert_eq!(run(SuggestCol::Word, false), vec![3, 1, 0, 2]);
        // Status: NotInAnki (0, 2) < Learning (1) < Mature (3)
        assert_eq!(run(SuggestCol::Status, false), vec![0, 2, 1, 3]);
        assert_eq!(run(SuggestCol::Status, true), vec![3, 1, 0, 2]);
        assert_eq!(run(SuggestCol::Occurrences, true), vec![3, 1, 0, 2]);
        // Wrong: 30 (3) > 25 (0) > 10 @100% (2) > 10 @25% (1)
        assert_eq!(run(SuggestCol::Wrong, true), vec![3, 0, 2, 1]);
        assert_eq!(run(SuggestCol::Dependency, true), vec![0, 2, 1, 3]);
        // Boundary freedom: 3.5 (3) > 2.2 (1) > 1.8 (0) > 1.1 (2)
        assert_eq!(run(SuggestCol::BoundaryFreedom, true), vec![3, 1, 0, 2]);
        // Note: recommended (0) < plain (1) < always split (2) < general word (3)
        assert_eq!(run(SuggestCol::Note, false), vec![0, 1, 2, 3]);
        assert_eq!(run(SuggestCol::Note, true), vec![3, 2, 1, 0]);
    }

    #[test]
    fn ui_state_deserializes_without_new_sort_fields() {
        let old = r#"{"char_sort":["Rank",false],"word_sort":["Length",true]}"#;
        let ui: UiState = serde_json::from_str(old).unwrap();
        assert_eq!(ui.char_sort, (CharCol::Rank, false));
        assert_eq!(ui.word_sort, (WordCol::Length, true));
        assert_eq!(ui.section_sort, (SectionCol::Index, false));
        assert_eq!(ui.suggest_sort, (SuggestCol::Note, false));
    }

    #[test]
    fn check_open_files_detects_title_conflicts_only_for_different_files() {
        use std::io::Write;
        let dir = std::env::temp_dir().join(format!("hanstat-replace-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let orig_txt = dir.join("三体.txt");
        std::fs::write(&orig_txt, "旧版本正文").unwrap();
        let orig_id = history::file_id(&orig_txt).unwrap();

        let updated_dir = dir.join("updated");
        std::fs::create_dir_all(&updated_dir).unwrap();
        let updated_txt = updated_dir.join("三体.txt");
        std::fs::write(&updated_txt, "新版本正文").unwrap();

        let new_txt = dir.join("流浪地球.txt");
        std::fs::write(&new_txt, "新书").unwrap();

        // An EPUB with a different filename whose <dc:title> matches "三体".
        let epub = dir.join("three-body-fixed.epub");
        {
            let f = std::fs::File::create(&epub).unwrap();
            let mut z = zip::ZipWriter::new(f);
            let opts = zip::write::SimpleFileOptions::default();
            z.start_file("META-INF/container.xml", opts).unwrap();
            z.write_all(
                br#"<container xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
                    <rootfiles><rootfile full-path="content.opf"/></rootfiles>
                </container>"#,
            )
            .unwrap();
            z.start_file("content.opf", opts).unwrap();
            z.write_all(
                r#"<package><metadata xmlns:dc="http://purl.org/dc/elements/1.1/">
                    <dc:title>三体</dc:title>
                </metadata></package>"#
                    .as_bytes(),
            )
            .unwrap();
            z.finish().unwrap();
        }

        let missing = dir.join("missing.txt");

        let library = vec![ExistingBook {
            id: orig_id,
            title: "三体".into(),
            korean: false,
            format: "TXT".into(),
            han_total: 5,
            analysed: 100,
            file_name: "三体.txt".into(),
        }];

        let checked = check_open_files(
            vec![
                orig_txt.clone(),
                updated_txt.clone(),
                new_txt.clone(),
                epub.clone(),
                missing.clone(),
            ],
            &library,
            &Settings::default(),
        );

        // Identical file (same SHA-256): no conflict.
        assert_eq!(checked[0], CheckedFile::Ready(orig_txt));
        // Different TXT with the same title: conflict.
        assert!(matches!(
            &checked[1],
            CheckedFile::Conflict(c) if c.path == updated_txt && c.title == "三体" && c.existing.len() == 1
        ));
        // Different title: no conflict.
        assert_eq!(checked[2], CheckedFile::Ready(new_txt));
        // EPUB with different filename but matching metadata title: conflict.
        assert!(matches!(
            &checked[3],
            CheckedFile::Conflict(c) if c.path == epub && c.title == "三体" && c.existing.len() == 1
        ));
        // Non-existent path: falls through to normal open error.
        assert_eq!(checked[4], CheckedFile::Ready(missing));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn pending_open_applies_choices_and_preserves_order() {
        let existing = |id: &str, title: &str| ExistingBook {
            id: id.into(),
            title: title.into(),
            korean: false,
            format: "EPUB".into(),
            han_total: 100,
            analysed: 1,
            file_name: format!("{title}.epub"),
        };
        let checked = vec![
            CheckedFile::Ready(PathBuf::from("a.epub")),
            CheckedFile::Conflict(TitleConflict {
                path: PathBuf::from("b.epub"),
                title: "B".into(),
                existing: vec![existing("old-b", "B")],
            }),
            CheckedFile::Ready(PathBuf::from("c.epub")),
            CheckedFile::Conflict(TitleConflict {
                path: PathBuf::from("d.epub"),
                title: "D".into(),
                existing: vec![existing("old-d1", "D"), existing("old-d2", "D")],
            }),
        ];

        // Individual decisions: Replace first, KeepBoth second.
        let mut p = PendingOpen::from_checked(checked.clone());
        assert_eq!(p.total_conflicts, 2);
        assert_eq!(p.current, Some(1));
        assert!(p.apply_choice(ReplaceChoice::Replace).is_none());
        assert_eq!(p.current, Some(3));
        let ready = p.apply_choice(ReplaceChoice::KeepBoth).unwrap();
        assert_eq!(
            ready,
            vec![
                OpenFile {
                    path: PathBuf::from("a.epub"),
                    replace: vec![]
                },
                OpenFile {
                    path: PathBuf::from("b.epub"),
                    replace: vec!["old-b".into()]
                },
                OpenFile {
                    path: PathBuf::from("c.epub"),
                    replace: vec![]
                },
                OpenFile {
                    path: PathBuf::from("d.epub"),
                    replace: vec![]
                },
            ]
        );

        // Apply-all Skip: keeps only non-conflicting files in original order.
        let mut p = PendingOpen::from_checked(checked.clone());
        p.apply_all = true;
        let ready = p.apply_choice(ReplaceChoice::Skip).unwrap();
        assert_eq!(
            ready,
            vec![
                OpenFile {
                    path: PathBuf::from("a.epub"),
                    replace: vec![]
                },
                OpenFile {
                    path: PathBuf::from("c.epub"),
                    replace: vec![]
                },
            ]
        );

        // Apply-all Replace: replaces every conflicting book with all matching ids.
        let mut p = PendingOpen::from_checked(checked);
        p.apply_all = true;
        let ready = p.apply_choice(ReplaceChoice::Replace).unwrap();
        assert_eq!(
            ready,
            vec![
                OpenFile {
                    path: PathBuf::from("a.epub"),
                    replace: vec![]
                },
                OpenFile {
                    path: PathBuf::from("b.epub"),
                    replace: vec!["old-b".into()]
                },
                OpenFile {
                    path: PathBuf::from("c.epub"),
                    replace: vec![]
                },
                OpenFile {
                    path: PathBuf::from("d.epub"),
                    replace: vec!["old-d1".into(), "old-d2".into()],
                },
            ]
        );
    }

    #[test]
    fn plan_table_fills_wide_window_and_clears_scrollbar_from_x_button() {
        let run_case = |viewport_w: f32| {
            let ctx = egui::Context::default();
            let mut fonts = egui::FontDefinitions::default();
            icons::install(&mut fonts);
            ctx.set_fonts(fonts);
            palette::install(&ctx);

            let mut panel_right = 0.0_f32;
            let mut scroll_rect = egui::Rect::NOTHING;
            let mut scroll_content_w = 0.0_f32;
            let mut actions_col_rect = egui::Rect::NOTHING;
            let mut x_btn_rect = egui::Rect::NOTHING;
            let mut footer_rect = egui::Rect::NOTHING;
            let mut scrollbar_w = 0.0_f32;

            let titles = ["Book A", "Forever Faithful: A Dog's Story"];
            let figures = 6;
            let style_on = true;

            for _ in 0..3 {
                let raw = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(viewport_w, 600.0),
                    )),
                    ..Default::default()
                };
                let mut frame_out = ctx.run_ui(raw, |ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        panel_right = ui.available_rect_before_wrap().right();
                        scrollbar_w = ui.spacing().scroll.bar_width
                            + ui.spacing().scroll.bar_inner_margin
                            + ui.spacing().scroll.bar_outer_margin;
                        let table_h = (ui.available_height() - 72.0).max(120.0);
                        let others = 88.0
                            + 96.0 * figures as f32
                            + PLAN_ACTIONS_COL
                            + if style_on { 130.0 } else { 0.0 };
                        let book_w = title_column_width(
                            ui,
                            titles.iter().copied(),
                            others,
                            2 + figures + style_on as usize,
                        );
                        let out = egui::ScrollArea::horizontal()
                            .id_salt("plan-table-horizontal")
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                plan_table_builder(ui, table_h, book_w, style_on, figures)
                                    .header(24.0, |mut h| {
                                        for _ in 0..(3 + figures + style_on as usize) {
                                            h.col(|ui| {
                                                ui.strong("H");
                                            });
                                        }
                                    })
                                    .body(|body| {
                                        body.rows(COVER_ROW, 30, |mut row| {
                                            let idx = row.index();
                                            row.col(|ui| {
                                                ui.label(format!("{}", idx + 1));
                                            });
                                            row.col(|ui| {
                                                ui.label(titles[idx % titles.len()]);
                                            });
                                            if style_on {
                                                row.col(|ui| {
                                                    ui.label("27.4% · Typical");
                                                });
                                            }
                                            for _ in 0..figures {
                                                row.col(|ui| {
                                                    ui.label("95.1%");
                                                });
                                            }
                                            row.col(|ui| {
                                                let col_rect = ui.max_rect();
                                                let _ = ui.add(
                                                    egui::Button::new(icons::glyph(
                                                        ui.ctx(),
                                                        FLOPPY_DISK,
                                                        false,
                                                    ))
                                                    .small(),
                                                );
                                                let _ = ui.small_button(icons::glyph(
                                                    ui.ctx(),
                                                    CHECK,
                                                    false,
                                                ));
                                                let x_resp = ui.small_button(icons::glyph(
                                                    ui.ctx(),
                                                    X,
                                                    false,
                                                ));
                                                if idx == 0 {
                                                    actions_col_rect = col_rect;
                                                    x_btn_rect = x_resp.rect;
                                                }
                                            });
                                        });
                                    });
                            });
                        scroll_rect = out.inner_rect;
                        scroll_content_w = out.content_size.x;
                        ui.separator();
                        footer_rect = ui.label("4 books marked read are not on the path.").rect;
                    });
                });
                frame_out.textures_delta.clear();
            }
            (
                panel_right,
                scroll_rect,
                scroll_content_w,
                actions_col_rect,
                x_btn_rect,
                footer_rect,
                scrollbar_w,
            )
        };

        // Wide window: table stretches to full panel width, footer stays visible,
        // and the vertical scrollbar sits far to the right of the X button.
        let (panel_right, scroll_rect, content_w, actions_rect, x_rect, footer_rect, sb_w) =
            run_case(1920.0);
        assert!(
            (actions_rect.right() - panel_right).abs() <= 24.0,
            "expected table to fill panel width: actions_right={}, panel_right={panel_right}",
            actions_rect.right()
        );
        assert!(
            content_w <= scroll_rect.width() + 1.0,
            "unexpected horizontal overflow on wide window: content_w={content_w}, viewport_w={}",
            scroll_rect.width()
        );
        assert!(
            actions_rect.right() - x_rect.right() >= sb_w,
            "scrollbar overlaps X button on wide window: x_right={}, actions_right={}, sb_w={sb_w}",
            x_rect.right(),
            actions_rect.right()
        );
        assert!(
            footer_rect.bottom() <= 600.0,
            "footer pushed off-screen: footer_rect={footer_rect:?}"
        );

        // Narrow window: horizontal scroll activates, and X button still stays
        // clear of the vertical scrollbar at the right edge of the actions column.
        let (_panel_right, narrow_scroll, narrow_content_w, narrow_actions, narrow_x, _, sb_w) =
            run_case(800.0);
        assert!(
            narrow_content_w > narrow_scroll.width(),
            "expected horizontal scroll on narrow window: content_w={narrow_content_w}, viewport_w={}",
            narrow_scroll.width()
        );
        assert!(
            narrow_actions.right() - narrow_x.right() >= sb_w,
            "scrollbar overlaps X button on narrow window: x_right={}, actions_right={}, sb_w={sb_w}",
            narrow_x.right(),
            narrow_actions.right()
        );
    }
}

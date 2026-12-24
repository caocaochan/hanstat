//! Bundled typography and Phosphor 2.1.2 icon registration + typed icon widget.
//!
//! Icons are ALWAYS rendered through [`icon`] with explicit Phosphor font
//! families, completely preventing raw Private-Use-Area glyph leakage into
//! prose strings.

use gpui::{App, Div, Hsla, ObjectFit, RenderImage, Rgba, SharedString, div, img, prelude::*, px};
use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

static ANKI_ICON_PNG: &[u8] = include_bytes!("../../assets/anki.png");

pub(crate) static INTER_REGULAR: &[u8] = include_bytes!("../../assets/fonts/Inter-Regular.ttf");
pub(crate) static INTER_MEDIUM: &[u8] = include_bytes!("../../assets/fonts/Inter-Medium.ttf");
pub(crate) static INTER_SEMIBOLD: &[u8] = include_bytes!("../../assets/fonts/Inter-SemiBold.ttf");
pub(crate) static LXGW_WENKAI: &[u8] = include_bytes!("../../assets/fonts/LXGWWenKai-Medium.ttf");
static PHOSPHOR_REGULAR: &[u8] = include_bytes!("../../assets/fonts/Phosphor.ttf");
static PHOSPHOR_FILL: &[u8] = include_bytes!("../../assets/fonts/Phosphor-Fill.ttf");

pub const FONT_UI: &str = "Inter";
pub const FONT_LITERARY: &str = "LXGW WenKai";
pub const FONT_PHOSPHOR: &str = "Phosphor";
pub const FONT_PHOSPHOR_FILL: &str = "Phosphor-Fill";

/// Proper CJK sans-serif fallback chain for `script` so Windows DirectWrite uses
/// script-appropriate fonts instead of falling back to thin Japanese Yu Gothic UI.
/// Puts Traditional Chinese fonts first for `ZhHant`, Japanese fonts first for `Ja`,
/// Korean fonts first for `Ko`, and Simplified Chinese fonts first for `ZhHans` / `Latin`.
/// Cached in `OnceLock` so per-frame / per-paragraph calls allocate zero `String`s.
pub fn cjk_fallbacks_for(script: hanstat_reading_core::typeset::ScriptLang) -> gpui::FontFallbacks {
    use hanstat_reading_core::typeset::ScriptLang;
    use std::sync::OnceLock;
    // Note on macOS: GPUI 0.2.2's `open_type.rs` passes `FontFallbacks` entries into
    // `CTFontDescriptorCreateWithNameAndSize` (which expects PostScript names rather
    // than family names like "PingFang SC") and its `append_system_fallbacks` uses
    // an unconsumed `.map(...)`, dropping all OS fallbacks. Leaving the fallback list
    // empty skips `kCTFontCascadeListAttribute` so CoreText uses its intact native
    // cascade list, and `warm_macos_cjk_fonts` pre-registers genuine CJK CTFonts.
    match script {
        ScriptLang::ZhHans | ScriptLang::Latin => {
            static ZH: OnceLock<gpui::FontFallbacks> = OnceLock::new();
            ZH.get_or_init(|| {
                #[cfg(windows)]
                let list: &[&str] = &[
                    "Microsoft YaHei",
                    "Microsoft JhengHei",
                    "Malgun Gothic",
                    "Segoe UI Symbol",
                ];
                #[cfg(target_os = "macos")]
                let list: &[&str] = &[];
                #[cfg(not(any(windows, target_os = "macos")))]
                let list: &[&str] = &["Noto Sans CJK SC", "Noto Sans CJK TC", "Noto Sans CJK KR"];
                gpui::FontFallbacks::from_fonts(list.iter().map(|s| (*s).to_owned()).collect())
            })
            .clone()
        }
        ScriptLang::Ko => {
            static KO: OnceLock<gpui::FontFallbacks> = OnceLock::new();
            KO.get_or_init(|| {
                #[cfg(windows)]
                let list: &[&str] = &[
                    "Malgun Gothic",
                    "Microsoft YaHei",
                    "Microsoft JhengHei",
                    "Segoe UI Symbol",
                ];
                #[cfg(target_os = "macos")]
                let list: &[&str] = &[];
                #[cfg(not(any(windows, target_os = "macos")))]
                let list: &[&str] = &["Noto Sans CJK KR", "Noto Sans CJK SC", "Noto Sans CJK TC"];
                gpui::FontFallbacks::from_fonts(list.iter().map(|s| (*s).to_owned()).collect())
            })
            .clone()
        }
        ScriptLang::ZhHant => {
            static ZH_HANT: OnceLock<gpui::FontFallbacks> = OnceLock::new();
            ZH_HANT
                .get_or_init(|| {
                    #[cfg(windows)]
                    let list: &[&str] = &[
                        "Microsoft JhengHei",
                        "Microsoft YaHei",
                        "Malgun Gothic",
                        "Segoe UI Symbol",
                    ];
                    #[cfg(target_os = "macos")]
                    let list: &[&str] = &[];
                    #[cfg(not(any(windows, target_os = "macos")))]
                    let list: &[&str] =
                        &["Noto Sans CJK TC", "Noto Sans CJK SC", "Noto Sans CJK KR"];
                    gpui::FontFallbacks::from_fonts(list.iter().map(|s| (*s).to_owned()).collect())
                })
                .clone()
        }
        ScriptLang::Ja => {
            static JA: OnceLock<gpui::FontFallbacks> = OnceLock::new();
            JA.get_or_init(|| {
                #[cfg(windows)]
                let list: &[&str] = &[
                    "Yu Gothic",
                    "Meiryo",
                    "MS Gothic",
                    "Microsoft YaHei",
                    "Segoe UI Symbol",
                ];
                #[cfg(target_os = "macos")]
                let list: &[&str] = &[];
                #[cfg(not(any(windows, target_os = "macos")))]
                let list: &[&str] = &["Noto Sans CJK JP", "Noto Sans CJK SC", "Noto Sans CJK KR"];
                gpui::FontFallbacks::from_fonts(list.iter().map(|s| (*s).to_owned()).collect())
            })
            .clone()
        }
    }
}

/// The fallback chain for text in `lang`, delegating to [`cjk_fallbacks_for`] so
/// Japanese books get Japanese fonts first, Korean books get Korean fonts first,
/// and Chinese/Latin books get Simplified Chinese fallbacks first.
pub fn cjk_fallbacks(lang: hanstat_reading_core::lang::Lang) -> gpui::FontFallbacks {
    use hanstat_reading_core::typeset::ScriptLang;
    cjk_fallbacks_for(match lang {
        hanstat_reading_core::lang::Lang::Zh
        | hanstat_reading_core::lang::Lang::En
        | hanstat_reading_core::lang::Lang::De
        | hanstat_reading_core::lang::Lang::Fr
        | hanstat_reading_core::lang::Lang::Es => ScriptLang::ZhHans,
        hanstat_reading_core::lang::Lang::Ja => ScriptLang::Ja,
        hanstat_reading_core::lang::Lang::Ko => ScriptLang::Ko,
    })
}

/// Fast CJK/Latin-capable primary UI font for the Reader dictionary popup so Windows
/// DirectWrite doesn't walk a custom `IDWriteFontFallback` table on every line
/// (~4.6× faster than using Latin-only `Inter` with fallbacks).
pub fn popup_body_font(lang: hanstat_reading_core::lang::Lang) -> &'static str {
    #[cfg(windows)]
    {
        use hanstat_reading_core::lang::Lang;
        match lang {
            Lang::Ko => "Malgun Gothic",
            Lang::Ja => "Yu Gothic",
            Lang::En | Lang::De | Lang::Fr | Lang::Es => FONT_UI,
            Lang::Zh => "Microsoft YaHei",
        }
    }
    #[cfg(target_os = "macos")]
    {
        use hanstat_reading_core::lang::Lang;
        match lang {
            Lang::Ko => "Apple SD Gothic Neo",
            Lang::Ja => "Hiragino Sans",
            Lang::En | Lang::De | Lang::Fr | Lang::Es => FONT_UI,
            Lang::Zh => "PingFang SC",
        }
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = lang;
        FONT_UI
    }
}

/// Override inherited root fallbacks on Windows/macOS so DirectWrite /
/// CoreText use their fast built-in OS fallback only for rare glyphs missing from
/// `popup_body_font` (e.g. CJK Extension B or symbols).
pub fn popup_body_fallbacks(lang: hanstat_reading_core::lang::Lang) -> gpui::FontFallbacks {
    #[cfg(any(windows, target_os = "macos"))]
    {
        let _ = lang;
        use std::sync::OnceLock;
        static EMPTY: OnceLock<gpui::FontFallbacks> = OnceLock::new();
        EMPTY
            .get_or_init(|| gpui::FontFallbacks::from_fonts(Vec::new()))
            .clone()
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        cjk_fallbacks(lang)
    }
}

/// Pre-load native macOS CJK font families via `load_family` so GPUI's
/// `MacTextSystem.font_ids_by_postscript_name` holds genuine `CTFont` handles
/// instead of creating corrupted `CGFont`-roundtripped faces inside
/// `id_for_native_font` (which causes shifted/garbled CJK glyphs on `.ttc`
/// fonts like `PingFang.ttc` / `PingFangUI.ttc` on macOS).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn warm_macos_cjk_fonts(cx: &App) {
    let ts = cx.text_system();
    for family in [
        "PingFang SC",
        "PingFang TC",
        "Hiragino Sans GB",
        "Apple SD Gothic Neo",
        "Songti SC",
    ] {
        let _ = ts.resolve_font(&gpui::font(family));
    }
}

/// Register lightweight UI & Phosphor icon fonts (~1.8 MB, ~1.5 ms) before opening the window.
pub fn register_ui_fonts(cx: &App) {
    let fonts = vec![
        Cow::Borrowed(INTER_REGULAR),
        Cow::Borrowed(INTER_MEDIUM),
        Cow::Borrowed(INTER_SEMIBOLD),
        Cow::Borrowed(PHOSPHOR_REGULAR),
        Cow::Borrowed(PHOSPHOR_FILL),
    ];
    if let Err(err) = cx.text_system().add_fonts(fonts) {
        eprintln!("hanstat-gpui: failed to register UI fonts: {err:#}");
    }
    #[cfg(target_os = "macos")]
    warm_macos_cjk_fonts(cx);
}

/// Register the 25.8 MB bundled `LXGW WenKai` literary font after window creation
/// so startup isn't blocked (~18 ms).
pub fn register_literary_font(cx: &App) {
    if let Err(err) = cx.text_system().add_fonts(vec![Cow::Borrowed(LXGW_WENKAI)]) {
        eprintln!("hanstat-gpui: failed to register LXGW WenKai font: {err:#}");
    }
}

/// Register bundled Inter, LXGW WenKai, and Phosphor icon fonts into GPUI.
#[allow(dead_code)]
pub fn register_bundled_fonts(cx: &App) {
    register_ui_fonts(cx);
    register_literary_font(cx);
}

/// Typed Phosphor 2.1.2 icon glyphs matching `src/icons.rs`.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Icon {
    ArrowClockwise,
    ArrowCounterClockwise,
    ArrowLeft,
    ArrowSquareIn,
    ArrowUUpLeft,
    BookBookmark,
    BookOpen,
    Books,
    Calendar,
    Cards,
    CaretDown,
    CaretLeft,
    CaretRight,
    CaretUp,
    Check,
    CheckCircle,
    Columns,
    Comic,
    Confetti,
    CornersIn,
    CornersOut,
    Copy,
    DotsSixVertical,
    DotsThree,
    Download,
    Export,
    EyeSlash,
    Fire,
    FloppyDisk,
    FolderOpen,
    Gear,
    Globe,
    Hourglass,
    House,
    Image,
    Info,
    Lightbulb,
    List,
    ListChecks,
    MagnifyingGlass,
    Minus,
    Moon,
    /// The corner that resizes.
    Notches,
    Palette,
    Pause,
    Pencil,
    Play,
    SkipBack,
    SkipForward,
    SpeakerHigh,
    Square,
    Star,
    Stop,
    Sun,
    Trash,
    User,
    Warning,
    X,
    CalendarCheck,
    ChartBar,
    ChartBarHorizontal,
    Circle,
    Archive,
    ClockCounterClockwise,
    Eye,
    Medal,
    Plant,
    Plus,
    Repeat,
    ShareNetwork,
    ShieldCheck,
    Sliders,
    Sparkle,
    Stack,
    Target,
    TextAa,
    Timeline,
    Trophy,
    Bullets,
    WarningCircle,
    Lock,
    GlobeX,
    SignOut,
}

impl Icon {
    /// The names the shared core uses.
    pub fn named(name: &str) -> Self {
        match name {
            "chart" => Self::ChartBar,
            "bars" => Self::ChartBarHorizontal,
            "target" => Self::Target,
            "book" => Self::BookOpen,
            "books" => Self::Books,
            "bookmark" => Self::BookBookmark,
            "headphones" => Self::SpeakerHigh,
            "cards" => Self::Cards,
            "star" => Self::Star,
            "calendar" => Self::Calendar,
            "done" => Self::CalendarCheck,
            "gear" => Self::Gear,
            "search" => Self::MagnifyingGlass,
            "plus" => Self::Plus,
            "pencil" => Self::Pencil,
            "trophy" => Self::Trophy,
            "layers" => Self::Stack,
            "sliders" | "filters" => Self::Sliders,
            "hourglass" => Self::Hourglass,
            "words" | "glyph" => Self::TextAa,
            "sprout" => Self::Plant,
            "repeat" => Self::Repeat,
            "check" => Self::CheckCircle,
            "list" => Self::Bullets,
            "columns" => Self::Columns,
            "download" => Self::Download,
            "folder" => Self::FolderOpen,
            "export" => Self::Export,
            "copy" => Self::Copy,
            "share" => Self::ShareNetwork,
            "timeline" => Self::Timeline,
            "history" => Self::ClockCounterClockwise,
            "sparkle" => Self::Sparkle,
            "medal" => Self::Medal,
            "trash" => Self::Trash,
            "archive" => Self::Archive,
            "shield" => Self::ShieldCheck,
            "sync" => Self::ArrowClockwise,
            "eye" => Self::Eye,
            "hidden" => Self::EyeSlash,
            "pause" => Self::Pause,
            "play" => Self::Play,
            "image" => Self::Image,
            "info" => Self::Info,
            "warning" => Self::Warning,
            "alert" => Self::WarningCircle,
            "audio" => Self::SpeakerHigh,
            "globe" => Self::Globe,
            "fire" => Self::Fire,
            _ => Self::Circle,
        }
    }
    pub const fn glyph(self) -> &'static str {
        match self {
            Icon::CalendarCheck => "\u{e712}",
            Icon::ChartBar => "\u{e150}",
            Icon::ChartBarHorizontal => "\u{e152}",
            Icon::Circle => "\u{e18a}",
            Icon::Archive => "\u{e00c}",
            Icon::ClockCounterClockwise => "\u{e1a0}",
            Icon::Eye => "\u{e220}",
            Icon::Medal => "\u{e320}",
            Icon::Plant => "\u{ebae}",
            Icon::Plus => "\u{e3d4}",
            Icon::Repeat => "\u{e3f6}",
            Icon::ShareNetwork => "\u{e408}",
            Icon::ShieldCheck => "\u{e40c}",
            Icon::Sliders => "\u{e434}",
            Icon::Sparkle => "\u{e6a2}",
            Icon::Stack => "\u{e466}",
            Icon::Target => "\u{e47c}",
            Icon::TextAa => "\u{e6ee}",
            Icon::Timeline => "\u{e27a}",
            Icon::Trophy => "\u{e67e}",
            Icon::Bullets => "\u{e2f2}",
            Icon::WarningCircle => "\u{e4e2}",
            Icon::ArrowClockwise => "\u{e036}",
            Icon::ArrowCounterClockwise => "\u{e038}",
            Icon::ArrowLeft => "\u{e058}",
            Icon::ArrowSquareIn => "\u{e5dc}",
            Icon::ArrowUUpLeft => "\u{e08a}",
            Icon::BookBookmark => "\u{e0e4}",
            Icon::BookOpen => "\u{e0e6}",
            Icon::Notches => "\u{ed3a}",
            Icon::Books => "\u{e758}",
            Icon::Calendar => "\u{e10a}",
            Icon::Cards => "\u{e0f8}",
            Icon::CaretDown => "\u{e136}",
            Icon::CaretLeft => "\u{e138}",
            Icon::CaretRight => "\u{e13a}",
            Icon::CaretUp => "\u{e13c}",
            Icon::Check => "\u{e182}",
            Icon::CheckCircle => "\u{e184}",
            Icon::Columns => "\u{e546}",
            // "layout": the panels of a page
            Icon::Comic => "\u{e6d6}",
            Icon::Confetti => "\u{e81a}",
            Icon::Copy => "\u{e1ca}",
            Icon::CornersIn => "\u{e1ce}",
            Icon::CornersOut => "\u{e1d0}",
            Icon::DotsSixVertical => "\u{eae2}",
            Icon::DotsThree => "\u{e1fe}",
            Icon::Download => "\u{e20c}",
            Icon::Export => "\u{eaf0}",
            Icon::EyeSlash => "\u{e224}",
            Icon::Fire => "\u{e242}",
            Icon::FloppyDisk => "\u{e248}",
            Icon::FolderOpen => "\u{e256}",
            Icon::Gear => "\u{e270}",
            Icon::Globe => "\u{e288}",
            Icon::Hourglass => "\u{e2b2}",
            Icon::House => "\u{e2c2}",
            Icon::Image => "\u{e2ca}",
            Icon::Info => "\u{e2ce}",
            Icon::Lightbulb => "\u{e2dc}",
            Icon::List => "\u{e2f0}",
            Icon::ListChecks => "\u{eadc}",
            Icon::MagnifyingGlass => "\u{e30c}",
            Icon::Minus => "\u{e32a}",
            Icon::Moon => "\u{e330}",
            Icon::Palette => "\u{e6c8}",
            Icon::Pause => "\u{e39e}",
            Icon::Pencil => "\u{e3b4}",
            Icon::Play => "\u{e3d0}",
            Icon::SkipBack => "\u{e5a4}",
            Icon::SkipForward => "\u{e5a6}",
            Icon::SpeakerHigh => "\u{e44a}",
            Icon::Square => "\u{e45e}",
            Icon::Star => "\u{e46a}",
            Icon::Stop => "\u{e46c}",
            Icon::Sun => "\u{e472}",
            Icon::Trash => "\u{e4a6}",
            Icon::User => "\u{e4c2}",
            Icon::Warning => "\u{e4e0}",
            Icon::X => "\u{e4f6}",
            Icon::Lock => "\u{e308}",
            Icon::GlobeX => "\u{e286}",
            Icon::SignOut => "\u{e42a}",
        }
    }
}

/// Render a crisp Phosphor glyph (Regular or Fill) at `size_px`.
pub fn icon(which: Icon, size_px: f32, filled: bool, color: Hsla) -> Div {
    let family = if filled {
        FONT_PHOSPHOR_FILL
    } else {
        FONT_PHOSPHOR
    };
    div()
        .flex()
        .items_center()
        .justify_center()
        .flex_none()
        .font_family(SharedString::from(family))
        .text_size(gpui::rems(size_px / 16.0))
        .line_height(gpui::rems(size_px / 16.0))
        .text_color(color)
        .child(which.glyph())
}

/// Render the monochrome Anki two-star icon (Simple Icons, CC0) tinted to `tint`.
pub fn anki_icon(size_px: f32, tint: Hsla) -> Div {
    let render_img = tinted_anki_icon(tint);
    div()
        .flex_none()
        .w(px(size_px))
        .h(px(size_px))
        .flex()
        .items_center()
        .justify_center()
        .child(
            img(render_img)
                .w(px(size_px))
                .h(px(size_px))
                .object_fit(ObjectFit::Contain),
        )
}

fn tinted_anki_icon(tint: Hsla) -> Arc<RenderImage> {
    static ALPHA_MASK: OnceLock<(u32, u32, Vec<u8>)> = OnceLock::new();
    static CACHE: OnceLock<Mutex<HashMap<u32, Arc<RenderImage>>>> = OnceLock::new();

    let rgba: Rgba = tint.into();
    let r = (rgba.r.clamp(0.0, 1.0) * 255.0).round() as u8;
    let g = (rgba.g.clamp(0.0, 1.0) * 255.0).round() as u8;
    let b = (rgba.b.clamp(0.0, 1.0) * 255.0).round() as u8;
    let a_scale = rgba.a.clamp(0.0, 1.0);
    let a_key = (a_scale * 255.0).round() as u8;
    let key = u32::from_be_bytes([r, g, b, a_key]);

    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(hit) = cache.lock().unwrap_or_else(|e| e.into_inner()).get(&key) {
        return hit.clone();
    }

    let (w, h, alphas) = ALPHA_MASK.get_or_init(|| {
        let decoded = image::load_from_memory(ANKI_ICON_PNG)
            .expect("bundled assets/anki.png must decode")
            .to_rgba8();
        let (w, h) = decoded.dimensions();
        let alphas: Vec<u8> = decoded.pixels().map(|p| p.0[3]).collect();
        (w, h, alphas)
    });

    let mut buf = image::RgbaImage::new(*w, *h);
    for (px_out, &mask_a) in buf.pixels_mut().zip(alphas.iter()) {
        let out_a = ((mask_a as f32) * a_scale).round().clamp(0.0, 255.0) as u8;
        px_out.0 = [r, g, b, out_a];
    }
    let handle = crate::quote_export::rgba_to_render_image(buf);
    let mut guard = cache.lock().unwrap_or_else(|e| e.into_inner());
    if guard.len() > 32 {
        guard.clear();
    }
    guard.insert(key, handle.clone());
    handle
}

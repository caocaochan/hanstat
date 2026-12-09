//! Bundled typography and Phosphor 2.1.2 icon registration + typed icon widget.
//!
//! Icons are ALWAYS rendered through [`icon`] with explicit Phosphor font
//! families, completely preventing raw Private-Use-Area glyph leakage into
//! prose strings.

use gpui::{App, Div, Hsla, SharedString, div, prelude::*, px};
use std::borrow::Cow;

static INTER_REGULAR: &[u8] = include_bytes!("../../assets/fonts/Inter-Regular.ttf");
static INTER_SEMIBOLD: &[u8] = include_bytes!("../../assets/fonts/Inter-SemiBold.ttf");
static LXGW_WENKAI: &[u8] = include_bytes!("../../assets/fonts/LXGWWenKai-Medium.ttf");
static PHOSPHOR_REGULAR: &[u8] = include_bytes!("../../assets/fonts/Phosphor.ttf");
static PHOSPHOR_FILL: &[u8] = include_bytes!("../../assets/fonts/Phosphor-Fill.ttf");

pub const FONT_UI: &str = "Inter";
pub const FONT_LITERARY: &str = "LXGW WenKai";
pub const FONT_PHOSPHOR: &str = "Phosphor";
pub const FONT_PHOSPHOR_FILL: &str = "Phosphor-Fill";

/// Proper CJK sans-serif fallback chain so Windows DirectWrite uses Microsoft YaHei /
/// Malgun Gothic instead of falling back to thin Japanese Yu Gothic UI.
pub fn cjk_sans_fallbacks(korean: bool) -> gpui::FontFallbacks {
    #[cfg(windows)]
    let list: &[&str] = if korean {
        &[
            "Malgun Gothic",
            "Microsoft YaHei",
            "Microsoft JhengHei",
            "Segoe UI Symbol",
        ]
    } else {
        &[
            "Microsoft YaHei",
            "Microsoft JhengHei",
            "Malgun Gothic",
            "Segoe UI Symbol",
        ]
    };
    #[cfg(target_os = "macos")]
    let list: &[&str] = if korean {
        &["Apple SD Gothic Neo", "PingFang SC", "PingFang TC"]
    } else {
        &["PingFang SC", "PingFang TC", "Apple SD Gothic Neo"]
    };
    #[cfg(not(any(windows, target_os = "macos")))]
    let list: &[&str] = if korean {
        &["Noto Sans CJK KR", "Noto Sans CJK SC", "Noto Sans CJK TC"]
    } else {
        &["Noto Sans CJK SC", "Noto Sans CJK TC", "Noto Sans CJK KR"]
    };
    gpui::FontFallbacks::from_fonts(list.iter().map(|s| (*s).to_owned()).collect())
}

/// Scan installed system + bundled fonts suitable for Chinese/Korean reading,
/// putting the highest-quality literary & CJK sans/serif families first.
pub fn scan_reader_fonts(cx: &App) -> Vec<String> {
    let all = cx.text_system().all_font_names();
    let preferred = [
        FONT_LITERARY,
        "Microsoft YaHei",
        "Microsoft JhengHei",
        "SimSun",
        "NSimSun",
        "KaiTi",
        "FangSong",
        "SimHei",
        "DengXian",
        "Source Han Serif SC",
        "Source Han Serif TC",
        "Source Han Sans SC",
        "Noto Serif CJK SC",
        "Noto Sans CJK SC",
        "PingFang SC",
        "Songti SC",
        "Kaiti SC",
        "Malgun Gothic",
        "Batang",
        "Gungsuh",
        "Gowun Batang",
        "Nanum Myeongjo",
        "Nanum Gothic",
        "Noto Serif KR",
        "Noto Sans KR",
    ];
    let mut out: Vec<String> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    // Always ensure bundled LXGW WenKai is first
    out.push(FONT_LITERARY.to_owned());
    seen.insert(FONT_LITERARY.to_lowercase());

    for &pref in &preferred {
        if let Some(found) = all.iter().find(|f| f.eq_ignore_ascii_case(pref))
            && seen.insert(found.to_lowercase())
        {
            out.push(found.clone());
        }
    }
    // Include any other installed CJK / Song / Kai / Ming / Gothic / Serif fonts
    let keywords = [
        "cjk", "han", "song", "kai", "ming", "hei", "yahei", "jheng", "fang", "wenkai", "noto",
        "source", "batang", "nanum", "gowun", "malgun", "maru", "serif", "georgia",
    ];
    for f in all {
        let low = f.to_lowercase();
        if !low.starts_with('@') && keywords.iter().any(|k| low.contains(k)) && seen.insert(low) {
            out.push(f);
        }
    }
    out
}

/// Resolve the active reader font family from `reader.json` preferences.
pub fn active_reader_font(prefs: &crate::reader_state::ReaderPrefs, korean: bool) -> String {
    if korean {
        if prefs.sans_default {
            prefs
                .ko_sans
                .clone()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| {
                    if cfg!(windows) {
                        "Malgun Gothic".to_owned()
                    } else if cfg!(target_os = "macos") {
                        "Apple SD Gothic Neo".to_owned()
                    } else {
                        "Noto Sans CJK KR".to_owned()
                    }
                })
        } else {
            prefs
                .ko_serif
                .clone()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| {
                    if cfg!(windows) {
                        "Batang".to_owned()
                    } else {
                        FONT_LITERARY.to_owned()
                    }
                })
        }
    } else if prefs.sans_default {
        prefs
            .sans
            .clone()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| {
                if cfg!(windows) {
                    "Microsoft YaHei".to_owned()
                } else if cfg!(target_os = "macos") {
                    "PingFang SC".to_owned()
                } else {
                    "Noto Sans CJK SC".to_owned()
                }
            })
    } else {
        prefs
            .serif
            .clone()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| FONT_LITERARY.to_owned())
    }
}

/// Register bundled Inter, LXGW WenKai, and Phosphor icon fonts into GPUI.
pub fn register_bundled_fonts(cx: &App) {
    let fonts = vec![
        Cow::Borrowed(INTER_REGULAR),
        Cow::Borrowed(INTER_SEMIBOLD),
        Cow::Borrowed(LXGW_WENKAI),
        Cow::Borrowed(PHOSPHOR_REGULAR),
        Cow::Borrowed(PHOSPHOR_FILL),
    ];
    if let Err(err) = cx.text_system().add_fonts(fonts) {
        eprintln!("hanstat-gpui: failed to register bundled fonts: {err:#}");
    }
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
    Confetti,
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
    Pause,
    Pencil,
    Play,
    SkipBack,
    SkipForward,
    Square,
    Star,
    Stop,
    Sun,
    Trash,
    User,
    Warning,
    X,
}

impl Icon {
    pub const fn glyph(self) -> &'static str {
        match self {
            Icon::ArrowClockwise => "\u{e036}",
            Icon::ArrowCounterClockwise => "\u{e038}",
            Icon::ArrowLeft => "\u{e058}",
            Icon::ArrowSquareIn => "\u{e5dc}",
            Icon::ArrowUUpLeft => "\u{e08a}",
            Icon::BookBookmark => "\u{e0e4}",
            Icon::BookOpen => "\u{e0e6}",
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
            Icon::Confetti => "\u{e81a}",
            Icon::Copy => "\u{e1ca}",
            Icon::DotsSixVertical => "\u{eae2}",
            Icon::DotsThree => "\u{e1fe}",
            Icon::Download => "\u{e20c}",
            Icon::Export => "\u{eaf0}",
            Icon::EyeSlash => "\u{e224}",
            Icon::Fire => "\u{e242}",
            Icon::FloppyDisk => "\u{e248}",
            Icon::FolderOpen => "\u{e256}",
            Icon::Gear => "\u{e270}",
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
            Icon::Pause => "\u{e39e}",
            Icon::Pencil => "\u{e3b4}",
            Icon::Play => "\u{e3d0}",
            Icon::SkipBack => "\u{e5a4}",
            Icon::SkipForward => "\u{e5a6}",
            Icon::Square => "\u{e45e}",
            Icon::Star => "\u{e46a}",
            Icon::Stop => "\u{e46c}",
            Icon::Sun => "\u{e472}",
            Icon::Trash => "\u{e4a6}",
            Icon::User => "\u{e4c2}",
            Icon::Warning => "\u{e4e0}",
            Icon::X => "\u{e4f6}",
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
        .text_size(px(size_px))
        .line_height(px(size_px))
        .text_color(color)
        .child(which.glyph())
}

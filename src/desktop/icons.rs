//! Bundled typography and the shared Reed icon set.

use gpui::{App, Div, Hsla, ObjectFit, RenderImage, Rgba, SharedString, div, img, prelude::*, px};
use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

static ANKI_ICON_PNG: &[u8] = include_bytes!("../../assets/anki.png");

pub(crate) static INTER_REGULAR: &[u8] = include_bytes!("../../assets/fonts/Inter-Regular.ttf");
pub(crate) static INTER_MEDIUM: &[u8] = include_bytes!("../../assets/fonts/Inter-Medium.ttf");
pub(crate) static INTER_SEMIBOLD: &[u8] = include_bytes!("../../assets/fonts/Inter-SemiBold.ttf");

/// The bundled literary font. Inside the exe on Windows and macOS, so the exe
/// works alone.
#[cfg(not(target_os = "linux"))]
pub(crate) fn literary_font() -> Option<&'static [u8]> {
    Some(include_bytes!("../../assets/fonts/LXGWWenKai-Medium.ttf"))
}

/// The bundled literary font. A file of its own on Linux: the Flatpak's
/// repository is on GitHub, which refuses files over 100 MiB, and Flatpak
/// downloads a changed program file whole. `share/hanstat/bundled` is beside
/// the `fonts` folder rather than in it, so the font picker doesn't find the
/// font a second time.
#[cfg(target_os = "linux")]
pub(crate) fn literary_font() -> Option<&'static [u8]> {
    static FONT: OnceLock<Option<memmap2::Mmap>> = OnceLock::new();
    FONT.get_or_init(|| {
        let installed = std::env::current_exe().ok().and_then(|exe| {
            Some(
                exe.parent()?
                    .parent()?
                    .join("share/hanstat/bundled/LXGWWenKai-Medium.ttf"),
            )
        });
        let source = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/assets/fonts/LXGWWenKai-Medium.ttf"
        );
        let file = installed
            .into_iter()
            .chain([source.into()])
            .find_map(|p| std::fs::File::open(p).ok());
        // SAFETY: the file belongs to the installed app and is only read.
        let font = file.and_then(|f| unsafe { memmap2::Mmap::map(&f) }.ok());
        if font.is_none() {
            eprintln!("hanstat-gpui: the LXGW WenKai font file is missing");
        }
        font
    })
    .as_deref()
}

pub const FONT_UI: &str = "Inter";
pub const FONT_LITERARY: &str = "LXGW WenKai";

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
        hanstat_reading_core::lang::Lang::Ja => ScriptLang::Ja,
        hanstat_reading_core::lang::Lang::Ko => ScriptLang::Ko,
        _ => ScriptLang::ZhHans,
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
            l if l.is_latin() => FONT_UI,
            _ => "Microsoft YaHei",
        }
    }
    #[cfg(target_os = "macos")]
    {
        use hanstat_reading_core::lang::Lang;
        match lang {
            Lang::Ko => "Apple SD Gothic Neo",
            Lang::Ja => "Hiragino Sans",
            l if l.is_latin() => FONT_UI,
            _ => "PingFang SC",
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

/// Register UI fonts before opening the window.
pub fn register_ui_fonts(cx: &App) {
    let fonts = vec![
        Cow::Borrowed(INTER_REGULAR),
        Cow::Borrowed(INTER_MEDIUM),
        Cow::Borrowed(INTER_SEMIBOLD),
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
    let Some(font) = literary_font() else { return };
    if let Err(err) = cx.text_system().add_fonts(vec![Cow::Borrowed(font)]) {
        eprintln!("hanstat-gpui: failed to register LXGW WenKai font: {err:#}");
    }
}

/// Register bundled Inter and LXGW WenKai into GPUI.
#[allow(dead_code)]
pub fn register_bundled_fonts(cx: &App) {
    register_ui_fonts(cx);
    register_literary_font(cx);
}

// Both builds derive the typed names from assets/icons/reed/*.svg.
macro_rules! reed {
    ($($variant:ident => $name:literal $(| $alias:literal)*,)+) => {
        #[allow(clippy::enum_variant_names)]
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum Icon { $($variant,)+ }

        impl Icon {
            pub fn named(name: &str) -> Self {
                match name {
                    $($name $(| $alias)* => Self::$variant,)+
                    _ => Self::Pending,
                }
            }

            pub fn path(self, active: bool) -> &'static str {
                match self {
                    $(Self::$variant => if active {
                        concat!("reed/active/", $name, ".svg")
                    } else {
                        concat!("reed/", $name, ".svg")
                    },)+
                }
            }
        }

        const ALL: &[Icon] = &[$(Icon::$variant,)+];

        fn artwork(file: &str) -> Option<&'static str> {
            match file {
                $(concat!($name, ".svg") => Some(include_str!(concat!(
                    env!("CARGO_MANIFEST_DIR"), "/assets/icons/reed/", $name, ".svg"
                ))),)+
                _ => None,
            }
        }
    }
}

include!(concat!(env!("OUT_DIR"), "/reed.rs"));

// Active `save-word` fills the ribbon while punching out the two word lines with even-odd fill.
const SAVE_WORD_ACTIVE_SVG: &str = concat!(
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" width="24" height="24" fill-rule="evenodd">"#,
    r#"<path d="M5 21V5Q5 3 7 3H17Q19 3 19 5V21L12 16.5ZM9 7H15A1 1 0 0 1 15 9H9A1 1 0 0 1 9 7ZM9 11H12A1 1 0 0 1 12 13H9A1 1 0 0 1 9 11Z" fill="currentColor" fill-rule="evenodd" />"#,
    r#"<path d="M5 21V5Q5 3 7 3H17Q19 3 19 5V21L12 16.5Z" fill="none" stroke="currentColor" stroke-width="1.95" stroke-linecap="round" stroke-linejoin="round" />"#,
    r#"</svg>"#,
);

pub struct ReedAssets;

impl gpui::AssetSource for ReedAssets {
    fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
        let Some(file) = path.strip_prefix("reed/") else {
            return Ok(None);
        };
        let active = file.strip_prefix("active/");
        let Some(svg) = artwork(active.unwrap_or(file)) else {
            return Ok(None);
        };
        // GPUI caches the resulting alpha mask per path and size. Keep counters
        // open when emphasizing detailed icons, even in monochrome themes.
        Ok(Some(match active {
            None => Cow::Borrowed(svg.as_bytes()),
            Some("bookmark.svg" | "rating.svg") => Cow::Owned(
                svg.replace(r#"fill="none""#, r#"fill="currentColor""#)
                    .into_bytes(),
            ),
            Some("save-word.svg") => Cow::Borrowed(SAVE_WORD_ACTIVE_SVG.as_bytes()),
            Some(_) => Cow::Owned(
                svg.replace(r#"stroke-width="1.95""#, r#"stroke-width="2.55""#)
                    .into_bytes(),
            ),
        }))
    }

    fn list(&self, path: &str) -> gpui::Result<Vec<SharedString>> {
        Ok(ALL
            .iter()
            .map(|i| i.path(false))
            .filter(|p| p.starts_with(path))
            .map(SharedString::from)
            .collect())
    }
}

pub fn icon(which: Icon, size_px: f32, active: bool, color: Hsla) -> Div {
    let side = gpui::rems(size_px / 16.0);
    div().flex_none().size(side).child(
        gpui::svg()
            .path(which.path(active))
            .size_full()
            .text_color(color),
    )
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

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::AssetSource;
    use hanstat_progress::directory::{PLACES, SECTIONS};

    #[test]
    fn reed_assets_resolve_in_both_states() {
        for &icon in ALL {
            let name = icon
                .path(false)
                .strip_prefix("reed/")
                .unwrap()
                .strip_suffix(".svg")
                .unwrap();
            assert_eq!(Icon::named(name), icon);
            for active in [false, true] {
                let path = icon.path(active);
                let bytes = ReedAssets.load(path).unwrap().unwrap();
                let svg = std::str::from_utf8(&bytes).unwrap();
                assert!(
                    svg.contains(r#"viewBox="0 0 24 24""#) && svg.contains("<path "),
                    "{path}"
                );
            }
        }
    }

    #[test]
    fn save_word_active_uses_filled_cutout_paths() {
        let inactive = ReedAssets
            .load(Icon::SaveWord.path(false))
            .unwrap()
            .unwrap();
        let active = ReedAssets.load(Icon::SaveWord.path(true)).unwrap().unwrap();
        let inactive_svg = std::str::from_utf8(&inactive).unwrap();
        let active_svg = std::str::from_utf8(&active).unwrap();
        assert!(inactive_svg.contains(r#"fill="none""#));
        assert!(!inactive_svg.contains(r#"fill="currentColor""#));
        assert!(active_svg.contains(r#"fill="currentColor" fill-rule="evenodd""#));
        assert!(active_svg.contains(r#"stroke-width="1.95""#));
    }

    #[test]
    fn reed_covers_progress_directory() {
        for key in SECTIONS
            .iter()
            .map(|s| s.icon)
            .chain(PLACES.iter().map(|p| p.icon))
        {
            assert_ne!(Icon::named(key), Icon::Pending, "unmapped icon {key}");
        }
        assert_eq!(Icon::named("chart"), Icon::Progress);
        assert_eq!(Icon::named(""), Icon::Pending);
    }
}

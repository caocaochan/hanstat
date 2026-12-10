//! High-resolution (`1600px` wide) pure-Rust offscreen Book Analysis Report PNG
//! renderer (`ab_glyph` + `image`) with SDF anti-aliased shapes, gradients, soft
//! shadows, book cover compositing, comprehension gauge ring, stacked breakdown
//! bar with full legend, coverage milestones, smooth cumulative coverage curve,
//! word length distribution chart, top unknown/frequent words, and text profile.
//!
//! Styled in Catppuccin Mocha (dark) & Catppuccin Latte (light) matching the
//! desktop `YeduTheme`.

use crate::store::{fmt_duration, fmt_int};
use crate::theme::YeduTheme;
use ab_glyph::{Font, FontArc, FontRef, GlyphId, PxScale, ScaleFont};
use hanstat::anki::Difficulty;
use image::imageops::FilterType;
use image::{Rgba, RgbaImage};
use std::path::Path;
use std::sync::OnceLock;

fn wenkai() -> &'static FontRef<'static> {
    static F: OnceLock<FontRef<'static>> = OnceLock::new();
    F.get_or_init(|| {
        FontRef::try_from_slice(crate::icons::LXGW_WENKAI).expect("bundled WenKai font")
    })
}

fn inter_sb() -> &'static FontRef<'static> {
    static F: OnceLock<FontRef<'static>> = OnceLock::new();
    F.get_or_init(|| {
        FontRef::try_from_slice(crate::icons::INTER_SEMIBOLD).expect("bundled Inter SemiBold")
    })
}

fn inter_reg() -> &'static FontRef<'static> {
    static F: OnceLock<FontRef<'static>> = OnceLock::new();
    F.get_or_init(|| {
        FontRef::try_from_slice(crate::icons::INTER_REGULAR).expect("bundled Inter Regular")
    })
}

/// Optional on-demand Hangul fallback font for Korean book titles and words,
/// loaded lazily from standard system font paths when a glyph is missing from
/// the bundled Inter + LXGW WenKai fonts.
fn hangul_fallback() -> Option<&'static FontArc> {
    static F: OnceLock<Option<FontArc>> = OnceLock::new();
    F.get_or_init(|| {
        let candidates: &[&str] = &[
            // Windows
            r"C:\Windows\Fonts\malgun.ttf",
            r"C:\Windows\Fonts\malgunbd.ttf",
            r"C:\Windows\Fonts\gulim.ttc",
            // macOS
            "/System/Library/Fonts/AppleSDGothicNeo.ttc",
            "/Library/Fonts/NanumGothic.ttf",
            // Linux
            "/usr/share/fonts/truetype/noto/NotoSansCJK-Regular.ttc",
            "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
            "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
            "/usr/share/fonts/truetype/nanum/NanumGothic.ttf",
        ];
        for path in candidates {
            if let Ok(bytes) = std::fs::read(path)
                && let Ok(font) = FontArc::try_from_vec(bytes)
                && font.glyph_id('한') != GlyphId(0)
            {
                return Some(font);
            }
        }
        None
    })
    .as_ref()
}

/// Complete, self-contained snapshot of a book's analysis for PNG rendering.
#[derive(Clone, Debug)]
pub struct BookReportData {
    pub book_id: String,
    pub title: String,
    pub korean: bool,
    pub format: String,
    pub segmenter: String,
    pub script_variant: String,
    pub date_label: String,

    /// Raw encoded cover image bytes (JPEG/PNG/WebP/GIF), if available.
    pub cover_bytes: Option<Vec<u8>>,

    // Volume & structure
    pub han_total: u64,
    pub han_unique: u64,
    pub han_hapax: u64,
    pub nonspace_total: u64,
    pub words_total: u64,
    pub words_unique: u64,
    pub words_hapax: u64,
    pub avg_word_len: f64,
    pub sentences: u64,
    pub avg_sentence_han: f64,
    pub paragraphs: u64,
    pub avg_paragraph_han: f64,
    pub sections_included: usize,
    pub sections_total: usize,

    // Korean-specific extras
    pub hanja_total: Option<u64>,
    pub eojeol_total: Option<u64>,

    // Reading pace
    pub cpm: f64,
    pub est_reading_secs: f64,

    // Writing style
    pub style_score: Option<f32>,
    pub style_label: Option<String>,
    pub style_adjusted: bool,

    // Coverage & difficulty (None when no Anki / known vocabulary is active)
    pub has_knowledge: bool,
    pub difficulty: Option<Difficulty>,
    pub running_words_known_pct: Option<f64>,
    pub running_chars_known_pct: Option<f64>,
    pub unique_words_known: Option<(u64, u64)>,
    pub unique_chars_known: Option<(u64, u64)>,
    /// Running word counts for `[Mature, Young, Listed, Learning, New, Unknown]`.
    pub status_counts: Option<[u64; 6]>,
    pub name_tokens_excluded: u64,
    pub hapax_excluded: bool,
    pub vocab_source: Option<String>,
    pub folded_scripts: bool,

    // Milestones & distributions
    /// `(pct, unique_words_needed)` for `[80, 90, 95, 98, 99]`.
    pub word_milestones: [(u32, u64); 5],
    /// Character coverage milestones `(pct, unique_chars_needed)` e.g. for 95% and 98%.
    pub char_milestones: Vec<(u32, u64)>,
    /// Normalized cumulative word coverage curve points `(0..=1, 0..=1)`.
    pub curve_pts: Vec<(f32, f32)>,
    /// Running-word counts for lengths `[1, 2, 3, 4, 5+]` chars.
    pub word_length_tokens: [u64; 5],

    // Ranked highlight words
    /// Top unknown words `(word, count)` when knowledge is active; otherwise empty.
    pub top_unknown_words: Vec<(String, u32)>,
    /// Top frequent words `(word, count)` (fallback when no knowledge or 0 unknown).
    pub top_frequent_words: Vec<(String, u32)>,
    /// Top detected proper names (up to a few for display).
    pub proper_names: Vec<String>,
    /// Total distinct proper names detected.
    pub proper_names_total: usize,
}

#[derive(Clone, Copy)]
struct Palette {
    dark: bool,
    crust: u32,
    mantle: u32,
    card: u32,
    tile: u32,
    surface0: u32,
    surface1: u32,
    border: u32,
    hairline: u32,
    text: u32,
    subtext: u32,
    muted: u32,
    // Accents (fills)
    blue: u32,
    mauve: u32,
    lavender: u32,
    teal: u32,
    sapphire: u32,
    green: u32,
    yellow: u32,
    peach: u32,
    red: u32,
    pink: u32,
    // High-contrast ink tokens
    blue_ink: u32,
    mauve_ink: u32,
    teal_ink: u32,
    green_ink: u32,
    peach_ink: u32,
    red_ink: u32,
}

impl Palette {
    fn from_theme(th: &YeduTheme) -> Self {
        if th.dark {
            Self {
                dark: true,
                crust: 0x11111b,
                mantle: 0x181825,
                card: 0x1e1e2e,
                tile: 0x171724,
                surface0: 0x313244,
                surface1: 0x45475a,
                border: 0x383a4f,
                hairline: 0x2b2c3d,
                text: 0xcdd6f4,
                subtext: 0xbac2de,
                muted: 0x898ea7,
                blue: 0x89b4fa,
                mauve: 0xcba6f7,
                lavender: 0xb4befe,
                teal: 0x94e2d5,
                sapphire: 0x74c7ec,
                green: 0xa6e3a1,
                yellow: 0xf9e2af,
                peach: 0xfab387,
                red: 0xf38ba8,
                pink: 0xf5c2e7,
                blue_ink: 0x89b4fa,
                mauve_ink: 0xcba6f7,
                teal_ink: 0x94e2d5,
                green_ink: 0xa6e3a1,
                peach_ink: 0xfab387,
                red_ink: 0xf38ba8,
            }
        } else {
            Self {
                dark: false,
                crust: 0xe2e6ef,
                mantle: 0xebeff6,
                card: 0xf9fafd,
                tile: 0xf0f2f8,
                surface0: 0xd5d9e4,
                surface1: 0xbcc0cc,
                border: 0xcfd4e0,
                hairline: 0xdce0eb,
                text: 0x4c4f69,
                subtext: 0x5c5f77,
                muted: 0x6c6f85,
                blue: 0x1e66f5,
                mauve: 0x8839ef,
                lavender: 0x7287fd,
                teal: 0x179299,
                sapphire: 0x209fb5,
                green: 0x40a02b,
                yellow: 0xdf8e1d,
                peach: 0xfe640b,
                red: 0xd20f39,
                pink: 0xea76cb,
                blue_ink: 0x1d5ee1,
                mauve_ink: 0x7c32e0,
                teal_ink: 0x147078,
                green_ink: 0x2f7524,
                peach_ink: 0xad4810,
                red_ink: 0xc61238,
            }
        }
    }

    fn difficulty_colors(&self, d: Difficulty) -> (u32, u32) {
        match d {
            Difficulty::Easy => (self.green, self.green_ink),
            Difficulty::Moderate => (self.teal, self.teal_ink),
            Difficulty::Challenging => (self.blue, self.blue_ink),
            Difficulty::Hard => (self.peach, self.peach_ink),
            Difficulty::VeryHard => (self.red, self.red_ink),
        }
    }

    fn fallback_book_accent(&self, id: &str) -> u32 {
        let hash: usize = id.bytes().fold(0usize, |acc, b| {
            acc.wrapping_mul(31).wrapping_add(b as usize)
        });
        let colors = [
            self.mauve,
            self.blue,
            self.teal,
            self.peach,
            self.lavender,
            self.pink,
            self.green,
            self.sapphire,
        ];
        colors[hash % colors.len()]
    }
}

#[derive(Clone, Copy)]
enum FontRole {
    UiRegular,
    UiSemiBold,
    Literary,
}

fn rgba(rgb: u32, a: u8) -> Rgba<u8> {
    Rgba([
        ((rgb >> 16) & 0xff) as u8,
        ((rgb >> 8) & 0xff) as u8,
        (rgb & 0xff) as u8,
        a,
    ])
}

fn lerp_rgb(a: u32, b: u32, t: f32) -> u32 {
    let t = t.clamp(0.0, 1.0);
    let ar = ((a >> 16) & 0xff) as f32;
    let ag = ((a >> 8) & 0xff) as f32;
    let ab = (a & 0xff) as f32;
    let br = ((b >> 16) & 0xff) as f32;
    let bg = ((b >> 8) & 0xff) as f32;
    let bb = (b & 0xff) as f32;
    let r = (ar + (br - ar) * t).round().clamp(0.0, 255.0) as u32;
    let g = (ag + (bg - ag) * t).round().clamp(0.0, 255.0) as u32;
    let bl = (ab + (bb - ab) * t).round().clamp(0.0, 255.0) as u32;
    (r << 16) | (g << 8) | bl
}

#[inline]
fn blend_px(dst: &mut Rgba<u8>, src: Rgba<u8>, alpha: f32) {
    let a = (alpha * (src[3] as f32 / 255.0)).clamp(0.0, 1.0);
    if a <= 0.001 {
        return;
    }
    let inv = 1.0 - a;
    dst[0] = (src[0] as f32 * a + dst[0] as f32 * inv).round() as u8;
    dst[1] = (src[1] as f32 * a + dst[1] as f32 * inv).round() as u8;
    dst[2] = (src[2] as f32 * a + dst[2] as f32 * inv).round() as u8;
    dst[3] = 255;
}

#[inline]
fn sd_rounded_box(px: f32, py: f32, bx: f32, by: f32, r: f32) -> f32 {
    let r = r.min(bx).min(by).max(0.0);
    let qx = px.abs() - bx + r;
    let qy = py.abs() - by + r;
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r
}

fn fill_vertical_gradient(img: &mut RgbaImage, top_rgb: u32, bot_rgb: u32) {
    let (w, h) = img.dimensions();
    let denom = (h.saturating_sub(1)).max(1) as f32;
    for y in 0..h {
        let col = rgba(lerp_rgb(top_rgb, bot_rgb, y as f32 / denom), 255);
        for x in 0..w {
            *img.get_pixel_mut(x, y) = col;
        }
    }
}

fn fill_radial_glow(img: &mut RgbaImage, cx: f32, cy: f32, radius: f32, rgb: u32, max_alpha: f32) {
    let iw = img.width() as i32;
    let ih = img.height() as i32;
    let x0 = ((cx - radius).floor() as i32).max(0);
    let y0 = ((cy - radius).floor() as i32).max(0);
    let x1 = ((cx + radius).ceil() as i32).min(iw);
    let y1 = ((cy + radius).ceil() as i32).min(ih);
    let col = rgba(rgb, 255);
    let inv_r = 1.0 / radius.max(1.0);
    for y in y0..y1 {
        let dy = y as f32 + 0.5 - cy;
        for x in x0..x1 {
            let dx = x as f32 + 0.5 - cx;
            let d = (dx * dx + dy * dy).sqrt() * inv_r;
            if d < 1.0 {
                // Smooth cubic bell falloff
                let t = 1.0 - d;
                let a = max_alpha * t * t * (3.0 - 2.0 * t) * t;
                if a > 0.002 {
                    blend_px(img.get_pixel_mut(x as u32, y as u32), col, a);
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_card_shadow(
    img: &mut RgbaImage,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    radius: f32,
    blur: f32,
    dy: f32,
    shadow_rgb: u32,
    max_alpha: f32,
) {
    let iw = img.width() as i32;
    let ih = img.height() as i32;
    let sx = x;
    let sy = y + dy;
    let cx = sx + w * 0.5;
    let cy = sy + h * 0.5;
    let bx = w * 0.5;
    let by = h * 0.5;
    let x0 = ((sx - blur).floor() as i32).max(0);
    let y0 = ((sy - blur).floor() as i32).max(0);
    let x1 = ((sx + w + blur).ceil() as i32).min(iw);
    let y1 = ((sy + h + blur).ceil() as i32).min(ih);
    let col = rgba(shadow_rgb, 255);
    let inv_blur = 1.0 / blur.max(1.0);

    for py in y0..y1 {
        let fy = py as f32 + 0.5 - cy;
        for px in x0..x1 {
            let fx = px as f32 + 0.5 - cx;
            let d = sd_rounded_box(fx, fy, bx, by, radius);
            if d < blur {
                let t = if d <= 0.0 {
                    1.0
                } else {
                    (1.0 - d * inv_blur).clamp(0.0, 1.0)
                };
                let a = max_alpha * t * t * t;
                if a > 0.002 {
                    blend_px(img.get_pixel_mut(px as u32, py as u32), col, a);
                }
            }
        }
    }
}

fn fill_rounded_rect_aa(
    img: &mut RgbaImage,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    radius: f32,
    col: Rgba<u8>,
) {
    if w <= 0.0 || h <= 0.0 || col[3] == 0 {
        return;
    }
    let iw = img.width() as i32;
    let ih = img.height() as i32;
    let cx = x + w * 0.5;
    let cy = y + h * 0.5;
    let bx = w * 0.5;
    let by = h * 0.5;
    let x0 = (x.floor() as i32 - 1).max(0);
    let y0 = (y.floor() as i32 - 1).max(0);
    let x1 = ((x + w).ceil() as i32 + 1).min(iw);
    let y1 = ((y + h).ceil() as i32 + 1).min(ih);

    for py in y0..y1 {
        let fy = py as f32 + 0.5 - cy;
        for px in x0..x1 {
            let fx = px as f32 + 0.5 - cx;
            let d = sd_rounded_box(fx, fy, bx, by, radius);
            let cov = (0.5 - d).clamp(0.0, 1.0);
            if cov > 0.001 {
                blend_px(img.get_pixel_mut(px as u32, py as u32), col, cov);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn fill_rounded_rect_grad_v(
    img: &mut RgbaImage,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    radius: f32,
    top_col: Rgba<u8>,
    bot_col: Rgba<u8>,
) {
    if w <= 0.0 || h <= 0.0 {
        return;
    }
    let iw = img.width() as i32;
    let ih = img.height() as i32;
    let cx = x + w * 0.5;
    let cy = y + h * 0.5;
    let bx = w * 0.5;
    let by = h * 0.5;
    let x0 = (x.floor() as i32 - 1).max(0);
    let y0 = (y.floor() as i32 - 1).max(0);
    let x1 = ((x + w).ceil() as i32 + 1).min(iw);
    let y1 = ((y + h).ceil() as i32 + 1).min(ih);

    for py in y0..y1 {
        let fy = py as f32 + 0.5 - cy;
        let t = ((py as f32 + 0.5 - y) / h.max(1.0)).clamp(0.0, 1.0);
        let col = Rgba([
            (top_col[0] as f32 + (bot_col[0] as f32 - top_col[0] as f32) * t).round() as u8,
            (top_col[1] as f32 + (bot_col[1] as f32 - top_col[1] as f32) * t).round() as u8,
            (top_col[2] as f32 + (bot_col[2] as f32 - top_col[2] as f32) * t).round() as u8,
            (top_col[3] as f32 + (bot_col[3] as f32 - top_col[3] as f32) * t).round() as u8,
        ]);
        for px in x0..x1 {
            let fx = px as f32 + 0.5 - cx;
            let d = sd_rounded_box(fx, fy, bx, by, radius);
            let cov = (0.5 - d).clamp(0.0, 1.0);
            if cov > 0.001 {
                blend_px(img.get_pixel_mut(px as u32, py as u32), col, cov);
            }
        }
    }
}

/// Vertical gradient column bar with rounded top corners and a crisp flush flat bottom.
#[allow(clippy::too_many_arguments)]
fn fill_bar_top_rounded_grad_v(
    img: &mut RgbaImage,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    top_radius: f32,
    top_col: Rgba<u8>,
    bot_col: Rgba<u8>,
) {
    if w <= 0.0 || h <= 0.0 {
        return;
    }
    let iw = img.width() as i32;
    let ih = img.height() as i32;
    let r = top_radius.min(w * 0.5).min(h).max(0.0);
    // Use an extended rounded box below the baseline and clip sharply at `y + h`
    let ext_h = h + r;
    let cx = x + w * 0.5;
    let cy = y + ext_h * 0.5;
    let bx = w * 0.5;
    let by = ext_h * 0.5;
    let y_bot = y + h;
    let x0 = (x.floor() as i32 - 1).max(0);
    let y0 = (y.floor() as i32 - 1).max(0);
    let x1 = ((x + w).ceil() as i32 + 1).min(iw);
    let y1 = (y_bot.ceil() as i32 + 1).min(ih);

    for py in y0..y1 {
        let fy_abs = py as f32 + 0.5;
        let bot_cov = (y_bot - fy_abs + 0.5).clamp(0.0, 1.0);
        if bot_cov <= 0.001 {
            continue;
        }
        let fy = fy_abs - cy;
        let t = ((fy_abs - y) / h.max(1.0)).clamp(0.0, 1.0);
        let col = Rgba([
            (top_col[0] as f32 + (bot_col[0] as f32 - top_col[0] as f32) * t).round() as u8,
            (top_col[1] as f32 + (bot_col[1] as f32 - top_col[1] as f32) * t).round() as u8,
            (top_col[2] as f32 + (bot_col[2] as f32 - top_col[2] as f32) * t).round() as u8,
            (top_col[3] as f32 + (bot_col[3] as f32 - top_col[3] as f32) * t).round() as u8,
        ]);
        for px in x0..x1 {
            let fx = px as f32 + 0.5 - cx;
            let d = sd_rounded_box(fx, fy, bx, by, r);
            let cov = (0.5 - d).clamp(0.0, 1.0) * bot_cov;
            if cov > 0.001 {
                blend_px(img.get_pixel_mut(px as u32, py as u32), col, cov);
            }
        }
    }
}

fn fill_horizontal_gradient_rect(
    img: &mut RgbaImage,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    stops: &[(f32, u32)],
) {
    let iw = img.width() as i32;
    let ih = img.height() as i32;
    let xs = x.max(0);
    let ys = y.max(0);
    let xe = (x + w).min(iw);
    let ye = (y + h).min(ih);
    if stops.is_empty() || w <= 0 {
        return;
    }
    for px in xs..xe {
        let t = ((px - x) as f32 / (w - 1).max(1) as f32).clamp(0.0, 1.0);
        let mut rgb = stops[0].1;
        for pair in stops.windows(2) {
            if t >= pair[0].0 && t <= pair[1].0 {
                let lt = (t - pair[0].0) / (pair[1].0 - pair[0].0).max(0.0001);
                rgb = lerp_rgb(pair[0].1, pair[1].1, lt);
                break;
            }
            if t > pair[1].0 {
                rgb = pair[1].1;
            }
        }
        let col = rgba(rgb, 255);
        for py in ys..ye {
            *img.get_pixel_mut(px as u32, py as u32) = col;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn stroke_rounded_rect_aa(
    img: &mut RgbaImage,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    radius: f32,
    stroke_w: f32,
    col: Rgba<u8>,
) {
    if w <= 0.0 || h <= 0.0 || col[3] == 0 {
        return;
    }
    let iw = img.width() as i32;
    let ih = img.height() as i32;
    let cx = x + w * 0.5;
    let cy = y + h * 0.5;
    let bx = w * 0.5;
    let by = h * 0.5;
    let pad = stroke_w.ceil() as i32 + 1;
    let x0 = (x.floor() as i32 - pad).max(0);
    let y0 = (y.floor() as i32 - pad).max(0);
    let x1 = ((x + w).ceil() as i32 + pad).min(iw);
    let y1 = ((y + h).ceil() as i32 + pad).min(ih);
    let half = stroke_w * 0.5;

    for py in y0..y1 {
        let fy = py as f32 + 0.5 - cy;
        for px in x0..x1 {
            let fx = px as f32 + 0.5 - cx;
            // Fast skip well inside interior
            if fx.abs() < bx - radius - stroke_w - 2.0 && fy.abs() < by - radius - stroke_w - 2.0 {
                continue;
            }
            let d = sd_rounded_box(fx, fy, bx, by, radius);
            let ring_d = (d + half).abs() - half;
            let cov = (0.5 - ring_d).clamp(0.0, 1.0);
            if cov > 0.001 {
                blend_px(img.get_pixel_mut(px as u32, py as u32), col, cov);
            }
        }
    }
}

fn draw_elevated_card(
    img: &mut RgbaImage,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    radius: f32,
    pal: &Palette,
) {
    if pal.dark {
        draw_card_shadow(img, x, y, w, h, radius, 18.0, 6.0, 0x05050a, 0.34);
    } else {
        draw_card_shadow(img, x, y, w, h, radius, 16.0, 5.0, 0x4c4f69, 0.11);
    }
    fill_rounded_rect_aa(img, x, y, w, h, radius, rgba(pal.card, 255));
    stroke_rounded_rect_aa(
        img,
        x,
        y,
        w,
        h,
        radius,
        1.2,
        rgba(pal.border, if pal.dark { 220 } else { 200 }),
    );
    // Subtle top specular highlight on dark cards
    if pal.dark {
        let hx0 = (x + radius).round() as i32;
        let hx1 = (x + w - radius).round() as i32;
        let hy = (y + 1.0).round() as i32;
        if hy >= 0 && hy < img.height() as i32 {
            let hl = rgba(0xcdd6f4, 18);
            for px in hx0.max(0)..hx1.min(img.width() as i32) {
                blend_px(img.get_pixel_mut(px as u32, hy as u32), hl, 1.0);
            }
        }
    }
}

fn fill_circle_aa(img: &mut RgbaImage, cx: f32, cy: f32, r: f32, col: Rgba<u8>) {
    let iw = img.width() as i32;
    let ih = img.height() as i32;
    let x0 = ((cx - r - 1.5).floor() as i32).max(0);
    let y0 = ((cy - r - 1.5).floor() as i32).max(0);
    let x1 = ((cx + r + 1.5).ceil() as i32).min(iw);
    let y1 = ((cy + r + 1.5).ceil() as i32).min(ih);
    for py in y0..y1 {
        let dy = py as f32 + 0.5 - cy;
        for px in x0..x1 {
            let dx = px as f32 + 0.5 - cx;
            let d = (dx * dx + dy * dy).sqrt() - r;
            let cov = (0.5 - d).clamp(0.0, 1.0);
            if cov > 0.001 {
                blend_px(img.get_pixel_mut(px as u32, py as u32), col, cov);
            }
        }
    }
}

fn draw_line_aa(
    img: &mut RgbaImage,
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    thickness: f32,
    col: Rgba<u8>,
) {
    let iw = img.width() as i32;
    let ih = img.height() as i32;
    let half = thickness * 0.5;
    let pad = half + 1.5;
    let min_x = (x0.min(x1) - pad).floor() as i32;
    let max_x = (x0.max(x1) + pad).ceil() as i32;
    let min_y = (y0.min(y1) - pad).floor() as i32;
    let max_y = (y0.max(y1) + pad).ceil() as i32;
    let dx = x1 - x0;
    let dy = y1 - y0;
    let len_sq = dx * dx + dy * dy;
    if len_sq < 1e-6 {
        fill_circle_aa(img, x0, y0, half, col);
        return;
    }
    let inv_len_sq = 1.0 / len_sq;

    for py in min_y.max(0)..max_y.min(ih) {
        let fy = py as f32 + 0.5;
        for px in min_x.max(0)..max_x.min(iw) {
            let fx = px as f32 + 0.5;
            let t = (((fx - x0) * dx + (fy - y0) * dy) * inv_len_sq).clamp(0.0, 1.0);
            let proj_x = x0 + t * dx;
            let proj_y = y0 + t * dy;
            let dist = (fx - proj_x).hypot(fy - proj_y) - half;
            let cov = (0.5 - dist).clamp(0.0, 1.0);
            if cov > 0.001 {
                blend_px(img.get_pixel_mut(px as u32, py as u32), col, cov);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_dashed_hline_aa(
    img: &mut RgbaImage,
    x0: f32,
    x1: f32,
    y: f32,
    dash: f32,
    gap: f32,
    thickness: f32,
    col: Rgba<u8>,
) {
    let mut cx = x0;
    let step = (dash + gap).max(2.0);
    while cx < x1 {
        let seg_end = (cx + dash).min(x1);
        draw_line_aa(img, cx, y, seg_end, y, thickness, col);
        cx += step;
    }
}

/// Smooth SDF anti-aliased circular progress ring starting at 12 o'clock clockwise,
/// with rounded caps, track, optional glow, and smooth gradient along the arc.
#[allow(clippy::too_many_arguments)]
fn draw_progress_ring_aa(
    img: &mut RgbaImage,
    cx: f32,
    cy: f32,
    radius: f32,
    thickness: f32,
    fraction: f32,
    track_col: Rgba<u8>,
    arc_start_rgb: u32,
    arc_end_rgb: u32,
    dark: bool,
) {
    let frac = fraction.clamp(0.0, 1.0);
    let half_t = thickness * 0.5;
    let outer = radius + half_t + 10.0;
    let iw = img.width() as i32;
    let ih = img.height() as i32;
    let x0 = ((cx - outer).floor() as i32).max(0);
    let y0 = ((cy - outer).floor() as i32).max(0);
    let x1 = ((cx + outer).ceil() as i32).min(iw);
    let y1 = ((cy + outer).ceil() as i32).min(ih);

    let sweep = frac * std::f32::consts::TAU;
    let start_x = cx;
    let start_y = cy - radius;
    let end_angle = -std::f32::consts::FRAC_PI_2 + sweep;
    let end_x = cx + radius * end_angle.cos();
    let end_y = cy + radius * end_angle.sin();

    for py in y0..y1 {
        let dy = py as f32 + 0.5 - cy;
        for px in x0..x1 {
            let dx = px as f32 + 0.5 - cx;
            let dist_c = (dx * dx + dy * dy).sqrt();
            let ring_dist = (dist_c - radius).abs() - half_t;

            // Track ring
            let track_cov = (0.5 - ring_dist).clamp(0.0, 1.0);
            if track_cov > 0.001 {
                blend_px(
                    img.get_pixel_mut(px as u32, py as u32),
                    track_col,
                    track_cov,
                );
            }

            if frac <= 0.002 {
                continue;
            }

            // Angle clockwise from 12 o'clock in [0, TAU)
            let mut ang = dy.atan2(dx) + std::f32::consts::FRAC_PI_2;
            if ang < 0.0 {
                ang += std::f32::consts::TAU;
            }

            let arc_dist = if frac >= 0.999 || ang <= sweep {
                ring_dist
            } else {
                let d0 = (px as f32 + 0.5 - start_x).hypot(py as f32 + 0.5 - start_y);
                let d1 = (px as f32 + 0.5 - end_x).hypot(py as f32 + 0.5 - end_y);
                d0.min(d1) - half_t
            };

            let t = if sweep > 0.001 {
                (ang / sweep).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let arc_rgb = lerp_rgb(arc_start_rgb, arc_end_rgb, t);

            // Subtle halo glow around active arc in dark mode
            if dark && arc_dist > 0.0 && arc_dist < 8.0 {
                let g = (1.0 - arc_dist / 8.0).clamp(0.0, 1.0);
                let ga = 0.14 * g * g;
                if ga > 0.002 {
                    blend_px(
                        img.get_pixel_mut(px as u32, py as u32),
                        rgba(arc_rgb, 255),
                        ga,
                    );
                }
            }

            let arc_cov = (0.5 - arc_dist).clamp(0.0, 1.0);
            if arc_cov > 0.001 {
                blend_px(
                    img.get_pixel_mut(px as u32, py as u32),
                    rgba(arc_rgb, 255),
                    arc_cov,
                );
            }
        }
    }
}

/// Extract dominant vibrant RGB from a decoded cover image for subtle header aura.
fn extract_cover_aura_rgb(rgba_img: &RgbaImage, fallback_rgb: u32) -> u32 {
    let mut r_sum = 0.0_f64;
    let mut g_sum = 0.0_f64;
    let mut b_sum = 0.0_f64;
    let mut w_sum = 0.0_f64;
    for (i, p) in rgba_img.pixels().enumerate() {
        if i % 11 != 0 || p[3] < 200 {
            continue;
        }
        let r = p[0] as f64 / 255.0;
        let g = p[1] as f64 / 255.0;
        let b = p[2] as f64 / 255.0;
        let max = r.max(g).max(b);
        let min = r.min(g).min(b);
        let sat = if max > 0.01 { (max - min) / max } else { 0.0 };
        let weight = 0.20 + sat * 2.8;
        r_sum += r * weight;
        g_sum += g * weight;
        b_sum += b * weight;
        w_sum += weight;
    }
    if w_sum <= 0.0 {
        return fallback_rgb;
    }
    let r = ((r_sum / w_sum) * 255.0).round().clamp(0.0, 255.0) as u32;
    let g = ((g_sum / w_sum) * 255.0).round().clamp(0.0, 255.0) as u32;
    let b = ((b_sum / w_sum) * 255.0).round().clamp(0.0, 255.0) as u32;
    (r << 16) | (g << 8) | b
}

/// Render a rounded book cover (real EPUB artwork or literary paperback fallback)
/// with realistic drop shadow, left spine crease, and top specular rim.
#[allow(clippy::too_many_arguments)]
fn draw_book_cover(
    img: &mut RgbaImage,
    cover_rgba: Option<&RgbaImage>,
    title: &str,
    accent_rgb: u32,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    radius: f32,
    pal: &Palette,
) {
    // Grounded paperback drop shadow
    draw_card_shadow(
        img,
        x,
        y,
        w,
        h,
        radius,
        20.0,
        7.0,
        if pal.dark { 0x05050a } else { 0x3b3e54 },
        if pal.dark { 0.55 } else { 0.24 },
    );

    if let Some(src) = cover_rgba {
        // Center-crop (`object-fit: cover`) to exact target aspect ratio
        let sw = src.width().max(1);
        let sh = src.height().max(1);
        let target_ar = w / h;
        let src_ar = sw as f32 / sh as f32;
        let (cw, ch, cx0, cy0) = if src_ar > target_ar {
            let nw = (sh as f32 * target_ar).round().max(1.0) as u32;
            (nw.min(sw), sh, (sw.saturating_sub(nw)) / 2, 0)
        } else {
            let nh = (sw as f32 / target_ar).round().max(1.0) as u32;
            (sw, nh.min(sh), 0, (sh.saturating_sub(nh)) / 2)
        };
        let cropped = image::imageops::crop_imm(src, cx0, cy0, cw, ch).to_image();
        let tw = w.round().max(1.0) as u32;
        let th = h.round().max(1.0) as u32;
        let resized = image::imageops::resize(&cropped, tw, th, FilterType::Lanczos3);

        let cx = x + w * 0.5;
        let cy = y + h * 0.5;
        let bx = w * 0.5;
        let by = h * 0.5;
        let iw = img.width() as i32;
        let ih = img.height() as i32;

        for sy in 0..th {
            let py = y.round() as i32 + sy as i32;
            if py < 0 || py >= ih {
                continue;
            }
            let fy = py as f32 + 0.5 - cy;
            for sx in 0..tw {
                let px = x.round() as i32 + sx as i32;
                if px < 0 || px >= iw {
                    continue;
                }
                let fx = px as f32 + 0.5 - cx;
                let d = sd_rounded_box(fx, fy, bx, by, radius);
                let cov = (0.5 - d).clamp(0.0, 1.0);
                if cov > 0.001 {
                    let sp = *resized.get_pixel(sx, sy);
                    blend_px(img.get_pixel_mut(px as u32, py as u32), sp, cov);
                }
            }
        }
    } else {
        // Bespoke literary paperback fallback matching `components::book_cover`
        let top_rgb = lerp_rgb(pal.crust, accent_rgb, if pal.dark { 0.40 } else { 0.24 });
        let bot_rgb = lerp_rgb(pal.mantle, accent_rgb, if pal.dark { 0.14 } else { 0.10 });
        fill_rounded_rect_grad_v(
            img,
            x,
            y,
            w,
            h,
            radius,
            rgba(top_rgb, 255),
            rgba(bot_rgb, 255),
        );
        // Subtle editorial inner hairline frame
        stroke_rounded_rect_aa(
            img,
            x + 11.0,
            y + 9.0,
            w - 19.0,
            h - 18.0,
            5.0,
            0.9,
            rgba(accent_rgb, if pal.dark { 70 } else { 58 }),
        );
        // Top accent rule
        fill_rounded_rect_aa(
            img,
            x + 18.0,
            y + 20.0,
            28.0,
            3.0,
            1.5,
            rgba(accent_rgb, 230),
        );
        // Wrapped WenKai title sized to avoid awkward orphan characters
        let title_px = 15.5_f32;
        let title_lines = wrap_text_mixed(FontRole::Literary, title_px, title, w - 34.0, 4);
        let mut ty = y + 48.0;
        for line in &title_lines {
            draw_text_mixed(
                img,
                FontRole::Literary,
                title_px,
                x + 18.0,
                ty,
                0.3,
                line,
                rgba(pal.text, 245),
            );
            ty += 22.0;
        }
        // Decorative footer divider + colophon seal
        draw_line_aa(
            img,
            x + 18.0,
            y + h - 34.0,
            x + w - 16.0,
            y + h - 34.0,
            0.8,
            rgba(accent_rgb, if pal.dark { 75 } else { 65 }),
        );
        draw_text_mixed(
            img,
            FontRole::Literary,
            12.5,
            x + 18.0,
            y + h - 17.0,
            0.5,
            "夜读",
            rgba(pal.subtext, 205),
        );
    }

    // Subtle left spine crease shading + specular highlight clipped to cover shape
    let cx = x + w * 0.5;
    let cy = y + h * 0.5;
    let bx = w * 0.5;
    let by = h * 0.5;
    let iw = img.width() as i32;
    let ih = img.height() as i32;
    let spine_w = 11.0_f32;
    let y0 = (y.floor() as i32).max(0);
    let y1 = ((y + h).ceil() as i32).min(ih);
    let x0 = (x.floor() as i32).max(0);
    let x1 = ((x + spine_w).ceil() as i32).min(iw);
    for py in y0..y1 {
        let fy = py as f32 + 0.5 - cy;
        for px in x0..x1 {
            let fx = px as f32 + 0.5 - cx;
            let d = sd_rounded_box(fx, fy, bx, by, radius);
            let cov = (0.5 - d).clamp(0.0, 1.0);
            if cov <= 0.001 {
                continue;
            }
            let lx = (px as f32 + 0.5 - x).clamp(0.0, spine_w);
            if lx < 5.5 {
                let a = (1.0 - lx / 5.5) * 0.28 * cov;
                blend_px(
                    img.get_pixel_mut(px as u32, py as u32),
                    rgba(0x000000, 255),
                    a,
                );
            } else if lx < 8.5 {
                let a = (1.0 - ((lx - 7.0).abs() / 1.5)).clamp(0.0, 1.0) * 0.14 * cov;
                blend_px(
                    img.get_pixel_mut(px as u32, py as u32),
                    rgba(0xffffff, 255),
                    a,
                );
            }
        }
    }
    stroke_rounded_rect_aa(
        img,
        x,
        y,
        w,
        h,
        radius,
        1.1,
        rgba(0xffffff, if pal.dark { 30 } else { 70 }),
    );
}

// ---------------------------------------------------------------------------
// Smart multi-font text engine (zero tofu boxes for mixed Latin + CJK + Hangul)
// ---------------------------------------------------------------------------

enum ResolvedFont {
    Static(&'static FontRef<'static>, f32),
    Dynamic(&'static FontArc, f32),
}

fn primary_font(role: FontRole) -> &'static FontRef<'static> {
    match role {
        FontRole::UiRegular => inter_reg(),
        FontRole::UiSemiBold => inter_sb(),
        FontRole::Literary => wenkai(),
    }
}

fn resolve_char_font(role: FontRole, ch: char, scale_px: f32) -> ResolvedFont {
    let prim = primary_font(role);
    if ch.is_whitespace() || prim.glyph_id(ch) != GlyphId(0) {
        return ResolvedFont::Static(prim, scale_px);
    }
    let wk = wenkai();
    if wk.glyph_id(ch) != GlyphId(0) {
        let s = match role {
            FontRole::Literary => scale_px,
            _ => scale_px * 1.05,
        };
        return ResolvedFont::Static(wk, s);
    }
    if let Some(ko) = hangul_fallback()
        && ko.glyph_id(ch) != GlyphId(0)
    {
        return ResolvedFont::Dynamic(ko, scale_px * 0.98);
    }
    let reg = inter_reg();
    if reg.glyph_id(ch) != GlyphId(0) {
        return ResolvedFont::Static(reg, scale_px);
    }
    ResolvedFont::Static(prim, scale_px)
}

fn measure_text_mixed(role: FontRole, scale_px: f32, tracking: f32, text: &str) -> f32 {
    let mut w = 0.0_f32;
    let mut prev: Option<(usize, GlyphId)> = None;
    for (count, ch) in text.chars().enumerate() {
        if count > 0 {
            w += tracking;
        }
        match resolve_char_font(role, ch, scale_px) {
            ResolvedFont::Static(f, s) => {
                let fid = f as *const FontRef<'static> as usize;
                let gid = f.glyph_id(ch);
                let scaled = f.as_scaled(PxScale::from(s));
                if let Some((pfid, pgid)) = prev
                    && pfid == fid
                {
                    w += scaled.kern(pgid, gid);
                }
                prev = Some((fid, gid));
                w += scaled.h_advance(gid);
            }
            ResolvedFont::Dynamic(f, s) => {
                let fid = f as *const FontArc as usize;
                let gid = f.glyph_id(ch);
                let scaled = f.as_scaled(PxScale::from(s));
                if let Some((pfid, pgid)) = prev
                    && pfid == fid
                {
                    w += scaled.kern(pgid, gid);
                }
                prev = Some((fid, gid));
                w += scaled.h_advance(gid);
            }
        }
    }
    w
}

#[allow(clippy::too_many_arguments)]
fn draw_text_mixed(
    img: &mut RgbaImage,
    role: FontRole,
    scale_px: f32,
    x: f32,
    y_baseline: f32,
    tracking: f32,
    text: &str,
    col: Rgba<u8>,
) -> f32 {
    let mut caret = x;
    let mut prev: Option<(usize, GlyphId)> = None;
    let iw = img.width() as i32;
    let ih = img.height() as i32;

    for (count, ch) in text.chars().enumerate() {
        if count > 0 {
            caret += tracking;
        }
        match resolve_char_font(role, ch, scale_px) {
            ResolvedFont::Static(f, s) => {
                let fid = f as *const FontRef<'static> as usize;
                let gid = f.glyph_id(ch);
                let scale = PxScale::from(s);
                let scaled = f.as_scaled(scale);
                if let Some((pfid, pgid)) = prev
                    && pfid == fid
                {
                    caret += scaled.kern(pgid, gid);
                }
                prev = Some((fid, gid));
                let glyph = gid.with_scale_and_position(scale, ab_glyph::point(caret, y_baseline));
                if let Some(outlined) = f.outline_glyph(glyph) {
                    let bb = outlined.px_bounds();
                    outlined.draw(|gx, gy, cov| {
                        let px = bb.min.x as i32 + gx as i32;
                        let py = bb.min.y as i32 + gy as i32;
                        if px >= 0 && px < iw && py >= 0 && py < ih && cov > 0.004 {
                            blend_px(img.get_pixel_mut(px as u32, py as u32), col, cov);
                        }
                    });
                }
                caret += scaled.h_advance(gid);
            }
            ResolvedFont::Dynamic(f, s) => {
                let fid = f as *const FontArc as usize;
                let gid = f.glyph_id(ch);
                let scale = PxScale::from(s);
                let scaled = f.as_scaled(scale);
                if let Some((pfid, pgid)) = prev
                    && pfid == fid
                {
                    caret += scaled.kern(pgid, gid);
                }
                prev = Some((fid, gid));
                let glyph = gid.with_scale_and_position(scale, ab_glyph::point(caret, y_baseline));
                if let Some(outlined) = f.outline_glyph(glyph) {
                    let bb = outlined.px_bounds();
                    outlined.draw(|gx, gy, cov| {
                        let px = bb.min.x as i32 + gx as i32;
                        let py = bb.min.y as i32 + gy as i32;
                        if px >= 0 && px < iw && py >= 0 && py < ih && cov > 0.004 {
                            blend_px(img.get_pixel_mut(px as u32, py as u32), col, cov);
                        }
                    });
                }
                caret += scaled.h_advance(gid);
            }
        }
    }
    caret - x
}

#[allow(clippy::too_many_arguments)]
fn draw_text_right(
    img: &mut RgbaImage,
    role: FontRole,
    scale_px: f32,
    x_right: f32,
    y_baseline: f32,
    tracking: f32,
    text: &str,
    col: Rgba<u8>,
) -> f32 {
    let w = measure_text_mixed(role, scale_px, tracking, text);
    draw_text_mixed(
        img,
        role,
        scale_px,
        x_right - w,
        y_baseline,
        tracking,
        text,
        col,
    )
}

#[allow(clippy::too_many_arguments)]
fn draw_text_center(
    img: &mut RgbaImage,
    role: FontRole,
    scale_px: f32,
    cx: f32,
    y_baseline: f32,
    tracking: f32,
    text: &str,
    col: Rgba<u8>,
) -> f32 {
    let w = measure_text_mixed(role, scale_px, tracking, text);
    draw_text_mixed(
        img,
        role,
        scale_px,
        cx - w * 0.5,
        y_baseline,
        tracking,
        text,
        col,
    )
}

fn truncate_text(role: FontRole, scale_px: f32, tracking: f32, text: &str, max_w: f32) -> String {
    if measure_text_mixed(role, scale_px, tracking, text) <= max_w {
        return text.to_owned();
    }
    let ell = "…";
    let ell_w = measure_text_mixed(role, scale_px, tracking, ell);
    let mut out = String::new();
    for ch in text.chars() {
        let mut next = out.clone();
        next.push(ch);
        if measure_text_mixed(role, scale_px, tracking, &next) + ell_w > max_w {
            break;
        }
        out = next;
    }
    out = out.trim_end().to_owned();
    out.push('…');
    out
}

fn wrap_text_mixed(
    role: FontRole,
    scale_px: f32,
    text: &str,
    max_w: f32,
    max_lines: usize,
) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    let mut cur = String::new();
    for ch in text.chars() {
        if ch == '\n' {
            lines.push(std::mem::take(&mut cur));
            continue;
        }
        let mut next = cur.clone();
        next.push(ch);
        if !cur.is_empty() && measure_text_mixed(role, scale_px, 0.0, &next) > max_w {
            // Try breaking at last ASCII space for nicer English wrapping
            if let Some(sp) = cur.rfind(' ')
                && sp > 0
                && ch.is_ascii_alphanumeric()
            {
                let rem = cur[sp + 1..].to_owned();
                lines.push(cur[..sp].to_owned());
                cur = rem;
                cur.push(ch);
                continue;
            }
            lines.push(cur);
            cur = if ch == ' ' {
                String::new()
            } else {
                ch.to_string()
            };
        } else {
            cur = next;
        }
    }
    if !cur.is_empty() {
        lines.push(cur);
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    if lines.len() > max_lines {
        lines.truncate(max_lines);
        if let Some(last) = lines.last_mut() {
            let trimmed = truncate_text(role, scale_px, 0.0, last, max_w);
            if !trimmed.ends_with('…') {
                *last = truncate_text(role, scale_px, 0.0, &format!("{last}…"), max_w);
            } else {
                *last = trimmed;
            }
        }
    }
    lines
}

/// Compute optical vertical-center baseline for a single line of text inside `[y, y + h]`.
fn centered_baseline(role: FontRole, scale_px: f32, box_y: f32, box_h: f32) -> f32 {
    let f = primary_font(role);
    let scaled = f.as_scaled(PxScale::from(scale_px));
    let cap_h = scaled.ascent() * 0.72;
    box_y + (box_h + cap_h) * 0.5
}

/// Draw a rounded pill badge with translucent tinted background, subtle border,
/// and centered label; returns the pill width so adjacent pills flow cleanly.
#[allow(clippy::too_many_arguments)]
fn draw_pill(
    img: &mut RgbaImage,
    x: f32,
    y: f32,
    h: f32,
    pad_x: f32,
    text: &str,
    font_px: f32,
    accent_rgb: u32,
    ink_rgb: u32,
    dark: bool,
) -> f32 {
    let tw = measure_text_mixed(FontRole::UiSemiBold, font_px, 0.2, text);
    let w = (tw + pad_x * 2.0).ceil();
    let r = h * 0.5;
    let fill_a = if dark { 40 } else { 30 };
    let border_a = if dark { 92 } else { 78 };
    fill_rounded_rect_aa(img, x, y, w, h, r, rgba(accent_rgb, fill_a));
    stroke_rounded_rect_aa(img, x, y, w, h, r, 1.1, rgba(accent_rgb, border_a));
    let baseline = centered_baseline(FontRole::UiSemiBold, font_px, y, h);
    draw_text_mixed(
        img,
        FontRole::UiSemiBold,
        font_px,
        x + pad_x,
        baseline,
        0.2,
        text,
        rgba(ink_rgb, 255),
    );
    w
}

fn fmt_compact(n: u64) -> String {
    if n >= 1_000_000 {
        format!("{:.1}M", n as f64 / 1_000_000.0)
    } else if n >= 10_000 {
        format!("{:.1}k", n as f64 / 1_000.0)
    } else if n >= 1_000 {
        format!("{:.2}k", n as f64 / 1_000.0)
    } else {
        n.to_string()
    }
}

// ---------------------------------------------------------------------------
// Main Book Analysis Report PNG Renderer
// ---------------------------------------------------------------------------

/// Render a full, publication-grade Book Analysis Report PNG (`1600px` wide)
/// in the active Catppuccin Mocha (dark) or Latte (light) theme.
pub fn render_book_report_rgba(data: &BookReportData, th: &YeduTheme) -> RgbaImage {
    let pal = Palette::from_theme(th);
    let has_breakdown = data.has_knowledge && data.status_counts.is_some();

    let w: u32 = 1600;
    let margin = 44.0_f32;
    let content_w = w as f32 - margin * 2.0; // 1512.0
    let gap = 20.0_f32;

    // Decode cover image once (if present) so we can extract its ambient aura
    let cover_rgba = data
        .cover_bytes
        .as_deref()
        .and_then(|b| image::load_from_memory(b).ok())
        .map(|im| im.to_rgba8());
    let fallback_accent = pal.fallback_book_accent(&data.book_id);
    let cover_aura_rgb = cover_rgba
        .as_ref()
        .map(|im| extract_cover_aura_rgb(im, fallback_accent))
        .unwrap_or(fallback_accent);

    let (hero_ring_accent, hero_ring_ink) = data
        .difficulty
        .map(|d| pal.difficulty_colors(d))
        .unwrap_or((pal.mauve, pal.mauve_ink));

    // Calculate exact vertical layout upfront so canvas height fits seamlessly
    let eyebrow_y = 30.0_f32;
    let hero_y = 64.0_f32;
    let hero_h = 212.0_f32;

    let kpi_y = hero_y + hero_h + gap; // 314
    let kpi_h = 134.0_f32;

    let breakdown_y = kpi_y + kpi_h + gap;
    let breakdown_h = if has_breakdown { 148.0_f32 } else { 0.0 };

    let milestones_y = if has_breakdown {
        breakdown_y + breakdown_h + gap
    } else {
        kpi_y + kpi_h + gap
    };
    let milestones_h = 122.0_f32;

    let charts_y = milestones_y + milestones_h + gap;
    let charts_h = 296.0_f32;

    let bottom_y = charts_y + charts_h + gap;
    let bottom_h = 282.0_f32;

    let footer_y = bottom_y + bottom_h + 22.0;
    let total_h = (footer_y + 52.0).round() as u32;

    // 1. Canvas backdrop + subtle ambient atmospheric glows
    let mut img = RgbaImage::new(w, total_h);
    fill_vertical_gradient(&mut img, pal.crust, pal.mantle);
    fill_radial_glow(
        &mut img,
        240.0,
        170.0,
        520.0,
        cover_aura_rgb,
        if pal.dark { 0.13 } else { 0.08 },
    );
    fill_radial_glow(
        &mut img,
        1380.0,
        180.0,
        460.0,
        hero_ring_accent,
        if pal.dark { 0.11 } else { 0.07 },
    );
    fill_radial_glow(
        &mut img,
        800.0,
        total_h as f32 - 120.0,
        560.0,
        pal.mauve,
        if pal.dark { 0.06 } else { 0.04 },
    );

    // Sleek 4px full-bleed top editorial accent stripe
    fill_horizontal_gradient_rect(
        &mut img,
        0,
        0,
        w as i32,
        4,
        &[
            (0.0, pal.mauve),
            (0.45, pal.lavender),
            (0.78, pal.sapphire),
            (1.0, pal.teal),
        ],
    );

    // 2. Top Eyebrow Bar
    fill_circle_aa(
        &mut img,
        margin + 5.0,
        eyebrow_y + 9.0,
        4.5,
        rgba(pal.mauve, 240),
    );
    draw_text_mixed(
        &mut img,
        FontRole::UiSemiBold,
        13.5,
        margin + 18.0,
        eyebrow_y + 14.0,
        1.4,
        "BOOK VOCABULARY ANALYSIS",
        rgba(pal.mauve_ink, 255),
    );
    let top_meta = format!(
        "{}  ·  {}  ·  {}",
        data.format.to_uppercase(),
        data.segmenter,
        data.date_label
    );
    draw_text_right(
        &mut img,
        FontRole::UiRegular,
        13.5,
        margin + content_w,
        eyebrow_y + 14.0,
        0.2,
        &top_meta,
        rgba(pal.muted, 235),
    );

    // 3. Hero Header Card
    draw_elevated_card(&mut img, margin, hero_y, content_w, hero_h, 18.0, &pal);

    // Subtle internal atmospheric aura tint inside hero card (left cover + right ring)
    {
        let hcx = margin + content_w * 0.5;
        let hcy = hero_y + hero_h * 0.5;
        let hbx = content_w * 0.5;
        let hby = hero_h * 0.5;
        let y0 = (hero_y.floor() as i32).max(0);
        let y1 = ((hero_y + hero_h).ceil() as i32).min(img.height() as i32);
        let x0 = (margin.floor() as i32).max(0);
        let x1 = ((margin + content_w).ceil() as i32).min(img.width() as i32);
        let l_cx = margin + 120.0;
        let l_cy = hero_y + hero_h * 0.5;
        let r_cx = margin + content_w - 124.0;
        let r_cy = hero_y + hero_h * 0.5;
        let l_col = rgba(cover_aura_rgb, 255);
        let r_col = rgba(hero_ring_accent, 255);
        let l_max = if pal.dark { 0.11_f32 } else { 0.06_f32 };
        let r_max = if pal.dark { 0.10_f32 } else { 0.055_f32 };
        for py in y0..y1 {
            let fy = py as f32 + 0.5 - hcy;
            for px in x0..x1 {
                let fx = px as f32 + 0.5 - hcx;
                let d = sd_rounded_box(fx, fy, hbx, hby, 18.0);
                let mask = (0.5 - d).clamp(0.0, 1.0);
                if mask <= 0.001 {
                    continue;
                }
                let ax = px as f32 + 0.5;
                let ay = py as f32 + 0.5;
                let dl = ((ax - l_cx).hypot(ay - l_cy) / 310.0).min(1.0);
                if dl < 1.0 {
                    let t = 1.0 - dl;
                    let a = l_max * t * t * t * mask;
                    if a > 0.002 {
                        blend_px(img.get_pixel_mut(px as u32, py as u32), l_col, a);
                    }
                }
                let dr = ((ax - r_cx).hypot(ay - r_cy) / 260.0).min(1.0);
                if dr < 1.0 {
                    let t = 1.0 - dr;
                    let a = r_max * t * t * t * mask;
                    if a > 0.002 {
                        blend_px(img.get_pixel_mut(px as u32, py as u32), r_col, a);
                    }
                }
            }
        }
    }

    let cover_w = 116.0_f32;
    let cover_h = 164.0_f32;
    let cover_x = margin + 28.0;
    let cover_y = hero_y + (hero_h - cover_h) * 0.5;
    draw_book_cover(
        &mut img,
        cover_rgba.as_ref(),
        &data.title,
        fallback_accent,
        cover_x,
        cover_y,
        cover_w,
        cover_h,
        10.0,
        &pal,
    );

    // Middle info column inside hero card (optically vertically centered)
    let info_x = cover_x + cover_w + 30.0;
    let ring_cx = margin + content_w - 124.0;
    let ring_cy = hero_y + hero_h * 0.5;
    let ring_radius = 70.0_f32;
    let ring_thick = 13.0_f32;
    let info_max_w = (ring_cx - ring_radius - 56.0) - info_x;

    // Subtle vertical divider separating hero text from hero ring
    let div_x = ring_cx - ring_radius - 32.0;
    draw_line_aa(
        &mut img,
        div_x,
        hero_y + 28.0,
        div_x,
        hero_y + hero_h - 28.0,
        1.0,
        rgba(pal.hairline, 210),
    );

    // Smart-sized book title (1 line at 42px, or 2 lines at 32px)
    let single_w = measure_text_mixed(FontRole::Literary, 42.0, 0.0, &data.title);
    let (title_px, title_lines, title_y0, pills_y) = if single_w <= info_max_w {
        (
            42.0_f32,
            vec![data.title.clone()],
            hero_y + 72.0,
            hero_y + 98.0,
        )
    } else {
        let lines = wrap_text_mixed(FontRole::Literary, 32.0, &data.title, info_max_w, 2);
        if lines.len() >= 2 {
            (32.0_f32, lines, hero_y + 56.0, hero_y + 112.0)
        } else {
            (32.0_f32, lines, hero_y + 72.0, hero_y + 98.0)
        }
    };
    let mut ty = title_y0;
    for line in &title_lines {
        draw_text_mixed(
            &mut img,
            FontRole::Literary,
            title_px,
            info_x,
            ty,
            0.0,
            line,
            rgba(pal.text, 255),
        );
        ty += title_px * 1.24;
    }

    // Metadata pills row
    let mut px_cur = info_x;
    let pill_h = 28.0_f32;
    let pill_gap = 9.0_f32;
    let lang_pill = if data.korean {
        "Korean".to_owned()
    } else if data.script_variant.is_empty() || data.script_variant == "Unknown" {
        "Chinese".to_owned()
    } else {
        format!("Chinese · {}", data.script_variant)
    };
    px_cur += draw_pill(
        &mut img,
        px_cur,
        pills_y,
        pill_h,
        13.0,
        &lang_pill,
        13.0,
        pal.blue,
        pal.blue_ink,
        pal.dark,
    ) + pill_gap;

    let seg_pill = format!("{} · {}", data.segmenter, data.format.to_uppercase());
    px_cur += draw_pill(
        &mut img,
        px_cur,
        pills_y,
        pill_h,
        13.0,
        &seg_pill,
        13.0,
        pal.surface1,
        pal.subtext,
        pal.dark,
    ) + pill_gap;

    let sec_pill = if data.sections_included < data.sections_total && data.sections_total > 0 {
        format!(
            "{} / {} sections",
            data.sections_included, data.sections_total
        )
    } else {
        let noun = if data.sections_total == 1 {
            "section"
        } else {
            "sections"
        };
        format!("{} {noun}", data.sections_total.max(1))
    };
    px_cur += draw_pill(
        &mut img,
        px_cur,
        pills_y,
        pill_h,
        13.0,
        &sec_pill,
        13.0,
        pal.surface1,
        pal.subtext,
        pal.dark,
    ) + pill_gap;

    if let Some(score) = data.style_score {
        let style_txt = if let Some(ref lbl) = data.style_label {
            format!("Style {score:.1} · {lbl}")
        } else {
            format!("Style {score:.1}")
        };
        if px_cur + measure_text_mixed(FontRole::UiSemiBold, 13.0, 0.2, &style_txt) + 30.0
            <= info_x + info_max_w
        {
            px_cur += draw_pill(
                &mut img,
                px_cur,
                pills_y,
                pill_h,
                13.0,
                &style_txt,
                13.0,
                pal.peach,
                pal.peach_ink,
                pal.dark,
            ) + pill_gap;
        }
    }

    if data.has_knowledge
        && let Some(ref src) = data.vocab_source
        && !src.is_empty()
    {
        let avail = (info_x + info_max_w) - px_cur;
        if avail > 110.0 {
            let trimmed = truncate_text(FontRole::UiSemiBold, 13.0, 0.2, src, avail - 28.0);
            let _ = draw_pill(
                &mut img,
                px_cur,
                pills_y,
                pill_h,
                13.0,
                &trimmed,
                13.0,
                pal.mauve,
                pal.mauve_ink,
                pal.dark,
            );
        }
    }

    // Difficulty callout row beneath pills
    let diff_y = pills_y + 44.0;
    if let Some(diff) = data.difficulty {
        let (d_acc, d_ink) = pal.difficulty_colors(diff);
        let dw = draw_pill(
            &mut img,
            info_x,
            diff_y,
            32.0,
            15.0,
            &format!("Difficulty: {}", diff.label()),
            14.5,
            d_acc,
            d_ink,
            pal.dark,
        );
        let mut desc = diff.description().to_owned();
        if data.style_adjusted {
            desc.push_str("  ·  style-adjusted");
        }
        let desc_x = info_x + dw + 14.0;
        let desc_max = (info_x + info_max_w) - desc_x;
        let desc_fit = truncate_text(FontRole::UiRegular, 15.0, 0.0, &desc, desc_max);
        let desc_base = centered_baseline(FontRole::UiRegular, 15.0, diff_y, 32.0);
        draw_text_mixed(
            &mut img,
            FontRole::UiRegular,
            15.0,
            desc_x,
            desc_base,
            0.0,
            &desc_fit,
            rgba(pal.subtext, 240),
        );
    } else {
        let words_98 = data.word_milestones[3].1;
        let note = format!(
            "Top {} unique words cover 98% of running text  ·  Connect Anki or known lists for personal coverage",
            fmt_int(words_98)
        );
        let fit = truncate_text(FontRole::UiRegular, 14.5, 0.0, &note, info_max_w);
        draw_text_mixed(
            &mut img,
            FontRole::UiRegular,
            14.5,
            info_x,
            diff_y + 20.0,
            0.0,
            &fit,
            rgba(pal.muted, 240),
        );
    }

    // Hero Circular Comprehension Ring (right side of hero card)
    let (ring_frac, ring_val, ring_sub, ring_start, ring_end) =
        if let Some(pct) = data.running_words_known_pct {
            let end_col = lerp_rgb(hero_ring_accent, pal.lavender, 0.25);
            (
                (pct / 100.0) as f32,
                format!("{pct:.1}%"),
                "RUNNING KNOWN".to_owned(),
                hero_ring_accent,
                end_col,
            )
        } else {
            // Compute how much of the book is covered by its top 1,000 (or 20%) unique words
            let pct_at_20 = data
                .curve_pts
                .iter()
                .find(|(nx, _)| *nx >= 0.20)
                .map(|(_, ny)| (*ny * 100.0) as f64)
                .unwrap_or(80.0);
            (
                (pct_at_20 / 100.0) as f32,
                format!("{pct_at_20:.0}%"),
                "TOP 20% WORDS".to_owned(),
                pal.mauve,
                pal.teal,
            )
        };

    // Soft tinted interior disc inside ring for extra depth
    fill_circle_aa(
        &mut img,
        ring_cx,
        ring_cy,
        ring_radius - ring_thick * 0.5 - 3.0,
        rgba(hero_ring_accent, if pal.dark { 14 } else { 11 }),
    );
    draw_progress_ring_aa(
        &mut img,
        ring_cx,
        ring_cy,
        ring_radius,
        ring_thick,
        ring_frac,
        rgba(pal.surface0, if pal.dark { 200 } else { 190 }),
        ring_start,
        ring_end,
        pal.dark,
    );
    draw_text_center(
        &mut img,
        FontRole::UiSemiBold,
        33.0,
        ring_cx,
        ring_cy + 5.0,
        -0.5,
        &ring_val,
        rgba(pal.text, 255),
    );
    draw_text_center(
        &mut img,
        FontRole::UiSemiBold,
        10.0,
        ring_cx,
        ring_cy + 26.0,
        0.9,
        &ring_sub,
        rgba(hero_ring_ink, 245),
    );

    // 4. Core KPI Row (4 rich cards)
    let kpi_gap = 18.0_f32;
    let kpi_w = (content_w - kpi_gap * 3.0) / 4.0;
    let char_label = if data.korean {
        "SYLLABLES"
    } else {
        "CHARACTERS"
    };

    let kpi1_sub2 = if let Some((kn, tot)) = data.unique_chars_known {
        let pct = if tot > 0 {
            (kn as f64 / tot as f64) * 100.0
        } else {
            0.0
        };
        (
            format!(
                "Unique known: {pct:.1}% ({} / {})",
                fmt_int(kn),
                fmt_int(tot)
            ),
            pal.teal_ink,
        )
    } else if let Some((_, c98)) = data.char_milestones.iter().find(|(p, _)| *p == 98) {
        (
            format!("98% covered by {} unique", fmt_int(*c98)),
            pal.teal_ink,
        )
    } else {
        (
            format!("{} non-space total", fmt_int(data.nonspace_total)),
            pal.muted,
        )
    };

    let kpi2_sub2 = if let Some((kn, tot)) = data.unique_words_known {
        let pct = if tot > 0 {
            (kn as f64 / tot as f64) * 100.0
        } else {
            0.0
        };
        (
            format!(
                "Unique known: {pct:.1}% ({} / {})",
                fmt_int(kn),
                fmt_int(tot)
            ),
            pal.mauve_ink,
        )
    } else {
        let hapax_pct = if data.words_unique > 0 {
            (data.words_hapax as f64 / data.words_unique as f64) * 100.0
        } else {
            0.0
        };
        (
            format!(
                "{} hapax ({hapax_pct:.0}% of unique)",
                fmt_int(data.words_hapax)
            ),
            pal.mauve_ink,
        )
    };

    let est_time_str = fmt_duration(data.est_reading_secs);
    let lexical_div = if data.words_total > 0 {
        (data.words_unique as f64 / data.words_total as f64) * 100.0
    } else {
        0.0
    };

    let kpi4_sub2 = if data.korean {
        let mut parts = Vec::new();
        if let Some(hj) = data.hanja_total
            && hj > 0
        {
            parts.push(format!("Hanja {}", fmt_int(hj)));
        }
        if let Some(eo) = data.eojeol_total
            && eo > 0
        {
            parts.push(format!("Eojeol {}", fmt_int(eo)));
        }
        if parts.is_empty() {
            (
                format!("Lexical diversity: {lexical_div:.1}%"),
                pal.blue_ink,
            )
        } else {
            (parts.join(" · "), pal.blue_ink)
        }
    } else {
        (
            format!("Lexical diversity: {lexical_div:.1}% unique"),
            pal.blue_ink,
        )
    };

    let kpis = [
        (
            char_label,
            fmt_int(data.han_total),
            format!(
                "{} unique · {} hapax (1×)",
                fmt_int(data.han_unique),
                fmt_int(data.han_hapax)
            ),
            kpi1_sub2.0,
            pal.teal,
            kpi1_sub2.1,
        ),
        (
            "WORDS",
            fmt_int(data.words_total),
            format!(
                "{} unique · avg {:.2} ch",
                fmt_int(data.words_unique),
                data.avg_word_len
            ),
            kpi2_sub2.0,
            pal.mauve,
            kpi2_sub2.1,
        ),
        (
            "EST. READING TIME",
            est_time_str,
            format!(
                "at {:.0} {}/min",
                data.cpm,
                if data.korean { "syl" } else { "ch" }
            ),
            format!(
                "{} sentences · {} paras",
                fmt_int(data.sentences),
                fmt_int(data.paragraphs)
            ),
            pal.blue,
            pal.blue_ink,
        ),
        (
            "AVG SENTENCE LENGTH",
            format!("{:.1} ch", data.avg_sentence_han),
            format!("avg {:.0} ch per paragraph", data.avg_paragraph_han),
            kpi4_sub2.0,
            pal.lavender,
            kpi4_sub2.1,
        ),
    ];

    for (i, (label, val, sub1, sub2, accent, sub2_ink)) in kpis.iter().enumerate() {
        let kx = margin + i as f32 * (kpi_w + kpi_gap);
        draw_elevated_card(&mut img, kx, kpi_y, kpi_w, kpi_h, 15.0, &pal);
        // Subtle top-left accent indicator bar
        fill_rounded_rect_aa(
            &mut img,
            kx + 22.0,
            kpi_y + 18.0,
            26.0,
            3.5,
            1.75,
            rgba(*accent, 235),
        );
        draw_text_mixed(
            &mut img,
            FontRole::UiSemiBold,
            11.5,
            kx + 56.0,
            kpi_y + 24.0,
            1.1,
            label,
            rgba(pal.muted, 245),
        );
        draw_text_mixed(
            &mut img,
            FontRole::UiSemiBold,
            34.0,
            kx + 22.0,
            kpi_y + 70.0,
            -0.4,
            val,
            rgba(pal.text, 255),
        );
        let sub1_fit = truncate_text(FontRole::UiRegular, 13.0, 0.0, sub1, kpi_w - 44.0);
        draw_text_mixed(
            &mut img,
            FontRole::UiRegular,
            13.0,
            kx + 22.0,
            kpi_y + 96.0,
            0.0,
            &sub1_fit,
            rgba(pal.subtext, 235),
        );
        let sub2_fit = truncate_text(FontRole::UiSemiBold, 12.5, 0.0, sub2, kpi_w - 44.0);
        draw_text_mixed(
            &mut img,
            FontRole::UiSemiBold,
            12.5,
            kx + 22.0,
            kpi_y + 117.0,
            0.0,
            &sub2_fit,
            rgba(*sub2_ink, 240),
        );
    }

    // 5. Known Word Breakdown Card (when Anki / known vocabulary is active)
    if let Some(counts) = data.status_counts
        && has_breakdown
    {
        draw_elevated_card(
            &mut img,
            margin,
            breakdown_y,
            content_w,
            breakdown_h,
            16.0,
            &pal,
        );
        let bx = margin + 26.0;
        let bw = content_w - 52.0;

        draw_text_mixed(
            &mut img,
            FontRole::UiSemiBold,
            12.5,
            bx,
            breakdown_y + 32.0,
            1.1,
            "KNOWN WORD BREAKDOWN  ·  RUNNING TOKENS",
            rgba(pal.subtext, 250),
        );

        // Right-aligned running chars known + exclusions metadata
        let mut meta_parts = Vec::new();
        if let Some(rc) = data.running_chars_known_pct {
            meta_parts.push(format!("Running chars known: {rc:.1}%"));
        }
        if data.name_tokens_excluded > 0 && data.hapax_excluded {
            meta_parts.push(format!(
                "Excl. {} name tokens & 1× words",
                fmt_int(data.name_tokens_excluded)
            ));
        } else if data.name_tokens_excluded > 0 {
            meta_parts.push(format!(
                "Excl. {} name tokens",
                fmt_int(data.name_tokens_excluded)
            ));
        } else if data.hapax_excluded {
            meta_parts.push("1× words excluded".to_owned());
        }
        if !meta_parts.is_empty() {
            draw_text_right(
                &mut img,
                FontRole::UiRegular,
                13.0,
                bx + bw,
                breakdown_y + 32.0,
                0.0,
                &meta_parts.join("  ·  "),
                rgba(pal.muted, 245),
            );
        }

        // Exact Catppuccin colors matching `views/book.rs` `stacked_bar`
        let seg_meta: [(&str, u64, u32); 6] = [
            ("Mature", counts[0], pal.green),
            ("Young", counts[1], pal.teal),
            ("Listed", counts[2], pal.mauve),
            ("Learning", counts[3], pal.yellow),
            ("New", counts[4], pal.blue),
            ("Unknown", counts[5], pal.red),
        ];
        let seg_total: u64 = counts.iter().sum();

        // Pill-clipped stacked bar with crisp 2.5px gaps
        let bar_y = breakdown_y + 52.0;
        let bar_h = 22.0_f32;
        let bar_r = bar_h * 0.5;
        fill_rounded_rect_aa(
            &mut img,
            bx,
            bar_y,
            bw,
            bar_h,
            bar_r,
            rgba(pal.surface0, if pal.dark { 210 } else { 190 }),
        );

        if seg_total > 0 {
            let active: Vec<(&str, u64, u32)> =
                seg_meta.iter().copied().filter(|x| x.1 > 0).collect();
            let seg_gap = 2.5_f32;
            let total_gaps = seg_gap * active.len().saturating_sub(1) as f32;
            let avail_w = (bw - total_gaps).max(10.0);

            // Proportional widths with 6px minimum for visibility
            let mut widths: Vec<f32> = active
                .iter()
                .map(|(_, c, _)| ((*c as f64 / seg_total as f64) as f32 * avail_w).max(6.0))
                .collect();
            let sum_w: f32 = widths.iter().sum();
            if sum_w > 0.0 {
                let scale = avail_w / sum_w;
                for sw in &mut widths {
                    *sw *= scale;
                }
            }

            // Compute each segment's `[x0, x1]` span and paint clipped to the outer pill SDF
            let mut spans: Vec<(f32, f32, u32)> = Vec::with_capacity(active.len());
            let mut cur_x = bx;
            for ((_, _, rgb), sw) in active.iter().zip(widths.iter()) {
                spans.push((cur_x, cur_x + *sw, *rgb));
                cur_x += *sw + seg_gap;
            }

            let pill_cx = bx + bw * 0.5;
            let pill_cy = bar_y + bar_h * 0.5;
            let pill_bx = bw * 0.5;
            let pill_by = bar_h * 0.5;
            let y0 = (bar_y.floor() as i32 - 1).max(0);
            let y1 = ((bar_y + bar_h).ceil() as i32 + 1).min(img.height() as i32);
            let x0 = (bx.floor() as i32 - 1).max(0);
            let x1 = ((bx + bw).ceil() as i32 + 1).min(img.width() as i32);

            for py in y0..y1 {
                let fy = py as f32 + 0.5 - pill_cy;
                let vt = ((py as f32 + 0.5 - bar_y) / bar_h).clamp(0.0, 1.0);
                for px in x0..x1 {
                    let fx_abs = px as f32 + 0.5;
                    let d = sd_rounded_box(fx_abs - pill_cx, fy, pill_bx, pill_by, bar_r);
                    let pill_cov = (0.5 - d).clamp(0.0, 1.0);
                    if pill_cov <= 0.001 {
                        continue;
                    }
                    for &(sx0, sx1, rgb) in &spans {
                        if fx_abs >= sx0 - 0.5 && fx_abs <= sx1 + 0.5 {
                            let edge_l = (fx_abs - sx0 + 0.5).clamp(0.0, 1.0);
                            let edge_r = (sx1 - fx_abs + 0.5).clamp(0.0, 1.0);
                            let cov = pill_cov * edge_l.min(edge_r);
                            if cov > 0.001 {
                                // Subtle glossy vertical shading inside bar
                                let shade = if pal.dark {
                                    lerp_rgb(rgb, 0xffffff, (1.0 - vt) * 0.08)
                                } else {
                                    lerp_rgb(rgb, 0x000000, vt * 0.06)
                                };
                                blend_px(
                                    img.get_pixel_mut(px as u32, py as u32),
                                    rgba(shade, 255),
                                    cov,
                                );
                            }
                            break;
                        }
                    }
                }
            }
        }

        // Rich horizontal legend with dot + name + count + percentage
        let leg_y = breakdown_y + 108.0;
        let visible: Vec<(&str, u64, u32)> = if seg_total > 0 {
            seg_meta.iter().copied().filter(|x| x.1 > 0).collect()
        } else {
            seg_meta.to_vec()
        };
        let mut lx = bx;
        let mut ly = leg_y;
        for (lbl, cnt, rgb) in visible {
            let pct = if seg_total > 0 {
                (cnt as f64 / seg_total as f64) * 100.0
            } else {
                0.0
            };
            let detail = if pct >= 0.1 || cnt == 0 {
                format!("{} ({pct:.1}%)", fmt_int(cnt))
            } else {
                format!("{} (<0.1%)", fmt_int(cnt))
            };
            let lbl_w = measure_text_mixed(FontRole::UiSemiBold, 14.0, 0.0, lbl);
            let det_w = measure_text_mixed(FontRole::UiRegular, 13.5, 0.0, &detail);
            let item_w = 18.0 + lbl_w + 7.0 + det_w;

            if lx + item_w > bx + bw + 2.0 && lx > bx {
                lx = bx;
                ly += 24.0;
            }
            fill_circle_aa(&mut img, lx + 5.5, ly - 4.5, 5.5, rgba(rgb, 255));
            draw_text_mixed(
                &mut img,
                FontRole::UiSemiBold,
                14.0,
                lx + 17.0,
                ly,
                0.0,
                lbl,
                rgba(pal.text, 255),
            );
            draw_text_mixed(
                &mut img,
                FontRole::UiRegular,
                13.5,
                lx + 17.0 + lbl_w + 7.0,
                ly,
                0.0,
                &detail,
                rgba(pal.muted, 245),
            );
            lx += item_w + 26.0;
        }
    }

    // 6. Coverage Milestones Strip (80% · 90% · 95% · 98% · 99%)
    draw_elevated_card(
        &mut img,
        margin,
        milestones_y,
        content_w,
        milestones_h,
        16.0,
        &pal,
    );
    let ms_x = margin + 26.0;
    let ms_w = content_w - 52.0;
    draw_text_mixed(
        &mut img,
        FontRole::UiSemiBold,
        12.5,
        ms_x,
        milestones_y + 30.0,
        1.1,
        "COVERAGE MILESTONES  ·  MOST FREQUENT UNIQUE WORDS",
        rgba(pal.subtext, 250),
    );
    if !data.char_milestones.is_empty() {
        let char_noun = if data.korean { "Syllables" } else { "Chars" };
        let cm_str: String = data
            .char_milestones
            .iter()
            .map(|(p, n)| format!("{p}%: {}", fmt_int(*n)))
            .collect::<Vec<_>>()
            .join("  ·  ");
        draw_text_right(
            &mut img,
            FontRole::UiRegular,
            13.0,
            ms_x + ms_w,
            milestones_y + 30.0,
            0.0,
            &format!("{char_noun} coverage — {cm_str}"),
            rgba(pal.muted, 245),
        );
    }

    let tile_gap = 14.0_f32;
    let tile_w = (ms_w - tile_gap * 4.0) / 5.0;
    let tile_y = milestones_y + 44.0;
    let tile_h = 62.0_f32;
    let ms_colors = [
        (pal.blue, pal.blue_ink),
        (pal.lavender, pal.mauve_ink),
        (pal.teal, pal.teal_ink),
        (pal.green, pal.green_ink),
        (pal.mauve, pal.mauve_ink),
    ];
    for (i, &(pct, words_needed)) in data.word_milestones.iter().enumerate() {
        let tx = ms_x + i as f32 * (tile_w + tile_gap);
        let (acc, ink) = ms_colors[i % ms_colors.len()];
        fill_rounded_rect_aa(
            &mut img,
            tx,
            tile_y,
            tile_w,
            tile_h,
            11.0,
            rgba(pal.tile, 255),
        );
        stroke_rounded_rect_aa(
            &mut img,
            tx,
            tile_y,
            tile_w,
            tile_h,
            11.0,
            1.0,
            rgba(pal.hairline, 230),
        );
        // Left vertical accent pill
        fill_rounded_rect_aa(
            &mut img,
            tx + 10.0,
            tile_y + 12.0,
            3.5,
            tile_h - 24.0,
            1.75,
            rgba(acc, 235),
        );
        draw_text_mixed(
            &mut img,
            FontRole::UiSemiBold,
            11.0,
            tx + 22.0,
            tile_y + 22.0,
            0.9,
            &format!("{pct}% COVERAGE"),
            rgba(pal.muted, 245),
        );
        draw_text_mixed(
            &mut img,
            FontRole::UiSemiBold,
            21.0,
            tx + 22.0,
            tile_y + 49.0,
            -0.2,
            &format!("{} words", fmt_int(words_needed)),
            rgba(ink, 255),
        );
        if data.words_unique > 0 {
            let vocab_share = (words_needed as f64 / data.words_unique as f64) * 100.0;
            draw_text_right(
                &mut img,
                FontRole::UiRegular,
                11.5,
                tx + tile_w - 14.0,
                tile_y + 48.0,
                0.0,
                &format!("{vocab_share:.0}%"),
                rgba(pal.muted, 210),
            );
        }
    }

    // 7. Two-Column Visual Analytics Charts Row
    let left_w = 892.0_f32;
    let right_w = content_w - left_w - gap; // 600.0
    let right_x = margin + left_w + gap;

    // 7A. Left Card: Cumulative Word Coverage Curve
    draw_elevated_card(&mut img, margin, charts_y, left_w, charts_h, 16.0, &pal);
    draw_coverage_curve_card(&mut img, margin, charts_y, left_w, charts_h, data, &pal);

    // 7B. Right Card: Word Length Distribution (Tokens)
    draw_elevated_card(&mut img, right_x, charts_y, right_w, charts_h, 16.0, &pal);
    draw_word_length_card(&mut img, right_x, charts_y, right_w, charts_h, data, &pal);

    // 8. Bottom Two-Column Deep Insights Row
    // 8A. Left Card: Top Unknown Words (or Most Frequent Words)
    draw_elevated_card(&mut img, margin, bottom_y, left_w, bottom_h, 16.0, &pal);
    draw_top_words_card(&mut img, margin, bottom_y, left_w, bottom_h, data, &pal);

    // 8B. Right Card: Text Profile & Details
    draw_elevated_card(&mut img, right_x, bottom_y, right_w, bottom_h, 16.0, &pal);
    draw_text_profile_card(&mut img, right_x, bottom_y, right_w, bottom_h, data, &pal);

    // 9. Refined Footer Colophon
    draw_line_aa(
        &mut img,
        margin,
        footer_y,
        margin + content_w,
        footer_y,
        1.0,
        rgba(pal.hairline, 210),
    );
    let mut foot_left = format!("Generated {}  ·  Book Analysis Report", data.date_label);
    if data.folded_scripts && !data.korean {
        foot_left.push_str("  ·  Trad/Simp folded");
    }
    if data.hapax_excluded && data.has_knowledge {
        foot_left.push_str("  ·  1× words excluded from coverage");
    }
    draw_text_mixed(
        &mut img,
        FontRole::UiRegular,
        13.5,
        margin,
        footer_y + 28.0,
        0.1,
        &foot_left,
        rgba(pal.muted, 230),
    );

    // Right-side brand seal: `Generated with` + `夜读` literary seal pill
    let seal_text = "夜读";
    let seal_w = measure_text_mixed(FontRole::Literary, 16.5, 0.8, seal_text) + 22.0;
    let seal_x = margin + content_w - seal_w;
    let seal_y = footer_y + 10.0;
    let seal_h = 26.0_f32;
    let prefix_base = centered_baseline(FontRole::UiRegular, 13.5, seal_y, seal_h);
    draw_text_right(
        &mut img,
        FontRole::UiRegular,
        13.5,
        seal_x - 10.0,
        prefix_base,
        0.1,
        "Generated with",
        rgba(pal.muted, 225),
    );
    fill_rounded_rect_aa(
        &mut img,
        seal_x,
        seal_y,
        seal_w,
        seal_h,
        7.0,
        rgba(pal.mauve, if pal.dark { 44 } else { 32 }),
    );
    stroke_rounded_rect_aa(
        &mut img,
        seal_x,
        seal_y,
        seal_w,
        seal_h,
        7.0,
        1.0,
        rgba(pal.mauve, if pal.dark { 110 } else { 88 }),
    );
    let seal_base = centered_baseline(FontRole::Literary, 16.5, seal_y, seal_h);
    draw_text_mixed(
        &mut img,
        FontRole::Literary,
        16.5,
        seal_x + 11.0,
        seal_base,
        0.8,
        seal_text,
        rgba(pal.mauve_ink, 255),
    );

    img
}

/// Render the Cumulative Word Coverage Curve card.
fn draw_coverage_curve_card(
    img: &mut RgbaImage,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    data: &BookReportData,
    pal: &Palette,
) {
    let pad = 26.0_f32;
    draw_text_mixed(
        img,
        FontRole::UiSemiBold,
        12.5,
        x + pad,
        y + 30.0,
        1.1,
        "CUMULATIVE WORD COVERAGE",
        rgba(pal.subtext, 250),
    );

    // Legend top-right: `— 98% Easy   — 95% Comfort`
    let leg95 = "— 95% Comfort";
    let leg98 = "— 98% Easy";
    let w95 = draw_text_right(
        img,
        FontRole::UiSemiBold,
        12.0,
        x + w - pad,
        y + 30.0,
        0.0,
        leg95,
        rgba(pal.teal_ink, 245),
    );
    draw_text_right(
        img,
        FontRole::UiSemiBold,
        12.0,
        x + w - pad - w95 - 16.0,
        y + 30.0,
        0.0,
        leg98,
        rgba(pal.green_ink, 245),
    );

    let plot_x = x + 66.0;
    let plot_y = y + 52.0;
    let plot_w = w - 66.0 - 28.0;
    let plot_h = h - 52.0 - 44.0;
    let plot_bot = plot_y + plot_h;

    // Subtle horizontal gridlines + Y labels
    for &(pct, label) in &[(0.0_f32, "0%"), (0.50, "50%"), (0.80, "80%"), (1.0, "100%")] {
        let gy = plot_bot - pct * plot_h;
        draw_line_aa(
            img,
            plot_x,
            gy,
            plot_x + plot_w,
            gy,
            1.0,
            rgba(pal.hairline, if pct == 0.0 { 240 } else { 150 }),
        );
        draw_text_right(
            img,
            FontRole::UiRegular,
            11.5,
            plot_x - 10.0,
            gy + 4.0,
            0.0,
            label,
            rgba(pal.muted, 230),
        );
    }

    // Dashed threshold guides at 95% (teal) & 98% (green)
    let y95 = plot_bot - 0.95 * plot_h;
    let y98 = plot_bot - 0.98 * plot_h;
    draw_dashed_hline_aa(
        img,
        plot_x,
        plot_x + plot_w,
        y95,
        6.0,
        5.0,
        1.2,
        rgba(pal.teal, if pal.dark { 145 } else { 130 }),
    );
    draw_dashed_hline_aa(
        img,
        plot_x,
        plot_x + plot_w,
        y98,
        6.0,
        5.0,
        1.2,
        rgba(pal.green, if pal.dark { 155 } else { 135 }),
    );

    // X-axis tick labels
    let total_u = data.words_unique.max(1);
    for (frac, lbl) in [
        (0.0_f32, "0".to_owned()),
        (0.25, fmt_compact(total_u / 4)),
        (0.50, fmt_compact(total_u / 2)),
        (0.75, fmt_compact((total_u * 3) / 4)),
        (1.0, format!("{} words", fmt_int(total_u))),
    ] {
        let tx = plot_x + frac * plot_w;
        if frac == 0.0 {
            draw_text_mixed(
                img,
                FontRole::UiRegular,
                11.5,
                tx,
                plot_bot + 22.0,
                0.0,
                &lbl,
                rgba(pal.muted, 225),
            );
        } else if frac >= 0.99 {
            draw_text_right(
                img,
                FontRole::UiRegular,
                11.5,
                tx,
                plot_bot + 22.0,
                0.0,
                &lbl,
                rgba(pal.muted, 225),
            );
        } else {
            draw_text_center(
                img,
                FontRole::UiRegular,
                11.5,
                tx,
                plot_bot + 22.0,
                0.0,
                &lbl,
                rgba(pal.muted, 225),
            );
        }
    }

    if data.curve_pts.len() < 2 {
        return;
    }

    // Build screen-space points
    let pts: Vec<(f32, f32)> = data
        .curve_pts
        .iter()
        .map(|&(nx, ny)| {
            (
                plot_x + nx.clamp(0.0, 1.0) * plot_w,
                plot_bot - ny.clamp(0.0, 1.0) * plot_h,
            )
        })
        .collect();

    // Translucent vertical gradient fill under the curve (per pixel column)
    let x_start = plot_x.ceil() as i32;
    let x_end = (plot_x + plot_w).floor() as i32;
    let bot_i = plot_bot.floor() as i32;
    let fill_col = rgba(pal.mauve, 255);
    let max_fill_a = if pal.dark { 0.28_f32 } else { 0.20_f32 };

    let mut seg_idx = 0usize;
    for px in x_start..=x_end {
        let fx = px as f32 + 0.5;
        while seg_idx + 2 < pts.len() && pts[seg_idx + 1].0 < fx {
            seg_idx += 1;
        }
        let (ax, ay) = pts[seg_idx];
        let (bx, by) = pts[seg_idx + 1];
        let t = if (bx - ax).abs() > 1e-4 {
            ((fx - ax) / (bx - ax)).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let cy = ay + (by - ay) * t;
        let top_i = (cy.floor() as i32).max(0);
        for py in top_i..bot_i.min(img.height() as i32) {
            let fy = py as f32 + 0.5;
            let edge = (fy - cy + 0.5).clamp(0.0, 1.0);
            let vt = ((fy - cy) / (plot_bot - cy).max(1.0)).clamp(0.0, 1.0);
            let a = max_fill_a * (1.0 - vt * 0.88) * edge;
            if a > 0.002 && px >= 0 && px < img.width() as i32 {
                blend_px(img.get_pixel_mut(px as u32, py as u32), fill_col, a);
            }
        }
    }

    // Crisp anti-aliased curve stroke with subtle color transition (mauve -> lavender)
    let n_segs = (pts.len() - 1).max(1);
    for (i, pair) in pts.windows(2).enumerate() {
        let t = i as f32 / n_segs as f32;
        let stroke_rgb = lerp_rgb(pal.mauve, pal.lavender, t * 0.65);
        draw_line_aa(
            img,
            pair[0].0,
            pair[0].1,
            pair[1].0,
            pair[1].1,
            3.0,
            rgba(stroke_rgb, 255),
        );
    }

    // Highlighted milestone dots snapped cleanly onto the rendered curve,
    // with delicate vertical drop lines and compact word-count badges
    let u_denom = data.words_unique.max(1) as f32;
    let eval_curve_y = |tx: f32| -> f32 {
        for pair in pts.windows(2) {
            if tx >= pair[0].0 && tx <= pair[1].0 {
                let span = (pair[1].0 - pair[0].0).max(1e-4);
                let t = ((tx - pair[0].0) / span).clamp(0.0, 1.0);
                return pair[0].1 + (pair[1].1 - pair[0].1) * t;
            }
        }
        pts.last().map(|p| p.1).unwrap_or(plot_y)
    };
    let mut prev_tag_right = -1_000.0_f32;
    for &(pct_lbl, words_n, dot_rgb, ink_rgb) in &[
        ("95%", data.word_milestones[2].1, pal.teal, pal.teal_ink),
        ("98%", data.word_milestones[3].1, pal.green, pal.green_ink),
    ] {
        let nx = (words_n as f32 / u_denom).clamp(0.02, 0.98);
        let dx = plot_x + nx * plot_w;
        let dy = eval_curve_y(dx);
        // Subtle vertical drop guide from dot to x-axis
        draw_line_aa(
            img,
            dx,
            dy + 6.0,
            dx,
            plot_bot,
            1.0,
            rgba(dot_rgb, if pal.dark { 58 } else { 52 }),
        );
        fill_circle_aa(
            img,
            dx,
            dy,
            9.0,
            rgba(dot_rgb, if pal.dark { 62 } else { 44 }),
        );
        fill_circle_aa(img, dx, dy, 5.2, rgba(pal.card, 255));
        fill_circle_aa(img, dx, dy, 3.6, rgba(dot_rgb, 255));

        // Compact callout chip below the curve dot so it never clips the top axis
        let tag = format!("{pct_lbl} · {}", fmt_int(words_n));
        let tw = measure_text_mixed(FontRole::UiSemiBold, 10.5, 0.1, &tag) + 14.0;
        let mut tx = (dx - tw * 0.5).clamp(plot_x + 4.0, plot_x + plot_w - tw - 4.0);
        if tx < prev_tag_right + 8.0 {
            tx = (prev_tag_right + 8.0).min(plot_x + plot_w - tw - 4.0);
        }
        let ty = (dy + 13.0).min(plot_bot - 26.0);
        fill_rounded_rect_aa(
            img,
            tx,
            ty,
            tw,
            20.0,
            6.0,
            rgba(pal.card, if pal.dark { 228 } else { 238 }),
        );
        stroke_rounded_rect_aa(
            img,
            tx,
            ty,
            tw,
            20.0,
            6.0,
            1.0,
            rgba(dot_rgb, if pal.dark { 120 } else { 110 }),
        );
        let tb = centered_baseline(FontRole::UiSemiBold, 10.5, ty, 20.0);
        draw_text_mixed(
            img,
            FontRole::UiSemiBold,
            10.5,
            tx + 7.0,
            tb,
            0.1,
            &tag,
            rgba(ink_rgb, 255),
        );
        prev_tag_right = tx + tw;
    }
}

/// Render the Word Length Distribution vertical bar chart card.
fn draw_word_length_card(
    img: &mut RgbaImage,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    data: &BookReportData,
    pal: &Palette,
) {
    let pad = 26.0_f32;
    draw_text_mixed(
        img,
        FontRole::UiSemiBold,
        12.5,
        x + pad,
        y + 30.0,
        1.1,
        "WORD LENGTHS (TOKENS)",
        rgba(pal.subtext, 250),
    );
    draw_text_right(
        img,
        FontRole::UiRegular,
        12.5,
        x + w - pad,
        y + 30.0,
        0.0,
        &format!("Avg {:.2} ch/word", data.avg_word_len),
        rgba(pal.muted, 240),
    );

    let plot_x = x + pad;
    let plot_w = w - pad * 2.0;
    let plot_top = y + 72.0;
    let plot_bot = y + h - 46.0;
    let plot_h = (plot_bot - plot_top).max(40.0);

    // Subtle horizontal guide lines
    for frac in [0.0_f32, 0.33, 0.66, 1.0] {
        let gy = plot_bot - frac * plot_h;
        draw_line_aa(
            img,
            plot_x,
            gy,
            plot_x + plot_w,
            gy,
            1.0,
            rgba(pal.hairline, if frac == 0.0 { 240 } else { 120 }),
        );
    }

    let total = data.words_total.max(1) as f64;
    let max_cnt = data
        .word_length_tokens
        .iter()
        .copied()
        .max()
        .unwrap_or(1)
        .max(1) as f32;
    let labels = ["1 ch", "2 ch", "3 ch", "4 ch", "5+ ch"];
    let bar_colors = [pal.blue, pal.sapphire, pal.teal, pal.lavender, pal.mauve];

    let col_w = plot_w / 5.0;
    let bar_w = (col_w * 0.56).clamp(36.0, 62.0);

    for i in 0..5 {
        let cnt = data.word_length_tokens[i];
        let pct = (cnt as f64 / total) * 100.0;
        let frac = (cnt as f32 / max_cnt).clamp(0.0, 1.0);
        let bh = if cnt > 0 {
            (frac * plot_h).max(5.0)
        } else {
            2.0
        };
        let cx = plot_x + (i as f32 + 0.5) * col_w;
        let bx = cx - bar_w * 0.5;
        let by = plot_bot - bh;
        let top_rgb = bar_colors[i];
        let bot_rgb = lerp_rgb(top_rgb, pal.card, if pal.dark { 0.34 } else { 0.22 });

        fill_bar_top_rounded_grad_v(
            img,
            bx,
            by,
            bar_w,
            bh,
            7.0,
            rgba(top_rgb, 245),
            rgba(bot_rgb, 225),
        );

        // Percentage + compact count above each bar
        draw_text_center(
            img,
            FontRole::UiSemiBold,
            13.5,
            cx,
            by - 20.0,
            0.0,
            &format!("{pct:.1}%"),
            rgba(pal.text, 250),
        );
        draw_text_center(
            img,
            FontRole::UiRegular,
            11.0,
            cx,
            by - 6.0,
            0.0,
            &fmt_compact(cnt),
            rgba(pal.muted, 225),
        );
        // X-axis label
        draw_text_center(
            img,
            FontRole::UiSemiBold,
            12.5,
            cx,
            plot_bot + 22.0,
            0.0,
            labels[i],
            rgba(pal.subtext, 240),
        );
    }
}

/// Render Top Unknown Words (or Most Frequent Words when knowledge isn't configured)
/// in a clean 2-column × 6-row ranked table.
fn draw_top_words_card(
    img: &mut RgbaImage,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    data: &BookReportData,
    pal: &Palette,
) {
    let pad = 26.0_f32;
    let showing_unknown = data.has_knowledge && !data.top_unknown_words.is_empty();
    let all_known = data.has_knowledge && data.top_unknown_words.is_empty();

    let (title, subtitle, words, bar_rgb, count_ink) = if showing_unknown {
        (
            "TOP UNKNOWN WORDS",
            "Highest-impact words to learn first",
            &data.top_unknown_words,
            pal.red,
            pal.peach_ink,
        )
    } else if all_known {
        (
            "MOST FREQUENT WORDS",
            "All recurring words known!",
            &data.top_frequent_words,
            pal.green,
            pal.green_ink,
        )
    } else {
        (
            "MOST FREQUENT WORDS",
            "Top recurring words in this book",
            &data.top_frequent_words,
            pal.mauve,
            pal.mauve_ink,
        )
    };

    draw_text_mixed(
        img,
        FontRole::UiSemiBold,
        12.5,
        x + pad,
        y + 30.0,
        1.1,
        title,
        rgba(pal.subtext, 250),
    );
    draw_text_right(
        img,
        FontRole::UiRegular,
        12.5,
        x + w - pad,
        y + 30.0,
        0.0,
        subtitle,
        rgba(if all_known { pal.green_ink } else { pal.muted }, 240),
    );

    if words.is_empty() {
        draw_text_mixed(
            img,
            FontRole::UiRegular,
            15.0,
            x + pad,
            y + h * 0.5,
            0.0,
            "No word frequency entries available.",
            rgba(pal.muted, 220),
        );
        return;
    }

    let items: Vec<&(String, u32)> = words.iter().take(12).collect();
    let max_c = items.first().map(|x| x.1).unwrap_or(1).max(1) as f32;
    let total_tokens = data.words_total.max(1) as f64;

    let col_gap = 28.0_f32;
    let col_w = (w - pad * 2.0 - col_gap) * 0.5;
    let rows_per_col = 6usize;
    let start_y = y + 50.0;
    let row_h = (h - 68.0) / rows_per_col as f32;

    // Subtle vertical divider between the 2 word columns (only when column 2 is populated)
    if items.len() > rows_per_col {
        let mid_x = x + pad + col_w + col_gap * 0.5;
        draw_line_aa(
            img,
            mid_x,
            start_y + 4.0,
            mid_x,
            y + h - 22.0,
            1.0,
            rgba(pal.hairline, 180),
        );
    }

    for (idx, (word, count)) in items.iter().enumerate() {
        let col = idx / rows_per_col;
        let row = idx % rows_per_col;
        let rx = x + pad + col as f32 * (col_w + col_gap);
        let ry = start_y + row as f32 * row_h;

        // Subtle alternating row tint
        if row.is_multiple_of(2) {
            fill_rounded_rect_aa(
                img,
                rx - 8.0,
                ry + 2.0,
                col_w + 16.0,
                row_h - 4.0,
                7.0,
                rgba(pal.tile, if pal.dark { 170 } else { 150 }),
            );
        }

        let base_ui = centered_baseline(FontRole::UiRegular, 13.0, ry, row_h);
        let base_word = centered_baseline(FontRole::Literary, 19.0, ry, row_h);

        // Rank number (`01`..`12`)
        draw_text_mixed(
            img,
            FontRole::UiSemiBold,
            12.0,
            rx + 2.0,
            base_ui,
            0.2,
            &format!("{:02}", idx + 1),
            rgba(pal.muted, 210),
        );

        // Word in WenKai (truncated gracefully if long)
        let word_x = rx + 28.0;
        let word_max = 114.0_f32;
        let word_fit = truncate_text(FontRole::Literary, 19.0, 0.0, word, word_max);
        draw_text_mixed(
            img,
            FontRole::Literary,
            19.0,
            word_x,
            base_word,
            0.0,
            &word_fit,
            rgba(pal.text, 255),
        );

        // Mini horizontal frequency bar
        let bar_x = rx + 148.0;
        let count_col_right = rx + col_w - 50.0;
        let bar_w = (count_col_right - bar_x - 62.0).max(56.0);
        let bar_h = 6.0_f32;
        let bar_y = ry + (row_h - bar_h) * 0.5;
        fill_rounded_rect_aa(
            img,
            bar_x,
            bar_y,
            bar_w,
            bar_h,
            3.0,
            rgba(pal.surface0, if pal.dark { 190 } else { 165 }),
        );
        let frac = (*count as f32 / max_c).clamp(0.06, 1.0);
        fill_rounded_rect_aa(
            img,
            bar_x,
            bar_y,
            (bar_w * frac).max(6.0),
            bar_h,
            3.0,
            rgba(bar_rgb, if pal.dark { 225 } else { 205 }),
        );

        // Tabular fixed-column right alignment for count and share %
        let share = (*count as f64 / total_tokens) * 100.0;
        let share_txt = if share >= 0.1 {
            format!("{share:.1}%")
        } else {
            format!("{share:.2}%")
        };
        draw_text_right(
            img,
            FontRole::UiSemiBold,
            13.5,
            count_col_right,
            base_ui,
            0.0,
            &format!("×{}", fmt_int(*count as u64)),
            rgba(count_ink, 245),
        );
        draw_text_right(
            img,
            FontRole::UiRegular,
            11.5,
            rx + col_w - 2.0,
            base_ui,
            0.0,
            &share_txt,
            rgba(pal.muted, 215),
        );
    }
}

/// Render the Text Profile & Details editorial spec-sheet card.
fn draw_text_profile_card(
    img: &mut RgbaImage,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    data: &BookReportData,
    pal: &Palette,
) {
    let pad = 26.0_f32;
    draw_text_mixed(
        img,
        FontRole::UiSemiBold,
        12.5,
        x + pad,
        y + 30.0,
        1.1,
        "TEXT PROFILE & DETAILS",
        rgba(pal.subtext, 250),
    );

    let han_share = if data.nonspace_total > 0 {
        (data.han_total as f64 / data.nonspace_total as f64) * 100.0
    } else {
        0.0
    };
    let script_val = if data.korean {
        let mut s = format!("Hangul ({han_share:.1}% of text)");
        if let Some(hj) = data.hanja_total
            && hj > 0
        {
            s.push_str(&format!(" · {} Hanja", fmt_int(hj)));
        }
        s
    } else {
        let var = if data.script_variant.is_empty() || data.script_variant == "Unknown" {
            "Chinese"
        } else {
            data.script_variant.as_str()
        };
        format!("{var} · {han_share:.1}% Han chars")
    };

    let hapax_w_pct = if data.words_unique > 0 {
        (data.words_hapax as f64 / data.words_unique as f64) * 100.0
    } else {
        0.0
    };
    let hapax_c_pct = if data.han_unique > 0 {
        (data.han_hapax as f64 / data.han_unique as f64) * 100.0
    } else {
        0.0
    };
    let hapax_val = format!(
        "{} words ({hapax_w_pct:.0}%) · {} chars ({hapax_c_pct:.0}%)",
        fmt_int(data.words_hapax),
        fmt_int(data.han_hapax)
    );

    let names_val = if !data.proper_names.is_empty() {
        let preview = data
            .proper_names
            .iter()
            .take(3)
            .cloned()
            .collect::<Vec<_>>()
            .join("、");
        if data.proper_names_total > 3 {
            format!("{preview} (+{})", data.proper_names_total - 3)
        } else {
            preview
        }
    } else if data.name_tokens_excluded > 0 {
        format!(
            "{} name tokens excluded",
            fmt_int(data.name_tokens_excluded)
        )
    } else {
        "None detected".to_owned()
    };

    let style_val = match (data.style_score, data.style_label.as_deref()) {
        (Some(sc), Some(lbl)) => format!("{sc:.2} / 10 · {lbl}"),
        (Some(sc), None) => format!("{sc:.2} / 10"),
        _ => "Not rated".to_owned(),
    };

    let vocab_val = data
        .vocab_source
        .as_deref()
        .filter(|s| !s.is_empty())
        .unwrap_or("Not configured")
        .to_owned();

    let struct_val = format!(
        "{}/{} sec · {} paras · {} sents",
        data.sections_included,
        data.sections_total.max(1),
        fmt_int(data.paragraphs),
        fmt_int(data.sentences)
    );

    let rows: [(&str, String, u32); 6] = [
        ("Script & density", script_val, pal.text),
        ("Hapax (1× items)", hapax_val, pal.text),
        ("Proper names", names_val, pal.text),
        (
            "Writing style",
            style_val,
            if data.style_score.is_some() {
                pal.peach_ink
            } else {
                pal.muted
            },
        ),
        (
            "Vocab source",
            vocab_val,
            if data.has_knowledge {
                pal.mauve_ink
            } else {
                pal.muted
            },
        ),
        ("Book structure", struct_val, pal.subtext),
    ];

    let start_y = y + 50.0;
    let row_h = (h - 68.0) / rows.len() as f32;
    let label_w = 148.0_f32;
    let val_max_w = (w - pad * 2.0 - label_w - 12.0).max(120.0);

    for (i, (lbl, val, val_rgb)) in rows.iter().enumerate() {
        let ry = start_y + i as f32 * row_h;
        if i > 0 {
            draw_line_aa(
                img,
                x + pad,
                ry,
                x + w - pad,
                ry,
                1.0,
                rgba(pal.hairline, 185),
            );
        }
        let base = centered_baseline(FontRole::UiRegular, 13.5, ry, row_h);
        draw_text_mixed(
            img,
            FontRole::UiRegular,
            13.5,
            x + pad,
            base,
            0.0,
            lbl,
            rgba(pal.muted, 240),
        );
        let val_fit = truncate_text(FontRole::UiSemiBold, 13.5, 0.0, val, val_max_w);
        draw_text_right(
            img,
            FontRole::UiSemiBold,
            13.5,
            x + w - pad,
            base,
            0.0,
            &val_fit,
            rgba(*val_rgb, 250),
        );
    }
}

/// Save a Book Analysis Report PNG to `path`.
pub fn save_book_report_png(
    path: &Path,
    data: &BookReportData,
    th: &YeduTheme,
) -> Result<(), String> {
    let img = render_book_report_rgba(data, th);
    img.save(path).map_err(|e| format!("PNG save failed: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_report_data() -> BookReportData {
        let mut curve_pts = Vec::new();
        for i in 0..=40 {
            let nx = i as f32 / 40.0;
            let ny = 1.0 - (1.0 - nx).powf(4.2);
            curve_pts.push((nx, ny));
        }
        BookReportData {
            book_id: "summer-tunnel".to_owned(),
            title: "通往夏天的隧道，再见的出口".to_owned(),
            korean: false,
            format: "epub".to_owned(),
            segmenter: "LTP".to_owned(),
            script_variant: "Simplified".to_owned(),
            date_label: "2026-12-10".to_owned(),
            cover_bytes: None,
            han_total: 94_120,
            han_unique: 2_342,
            han_hapax: 412,
            nonspace_total: 109_840,
            words_total: 61_437,
            words_unique: 6_118,
            words_hapax: 2_814,
            avg_word_len: 1.53,
            sentences: 3_842,
            avg_sentence_han: 24.5,
            paragraphs: 1_290,
            avg_paragraph_han: 73.0,
            sections_included: 14,
            sections_total: 14,
            hanja_total: None,
            eojeol_total: None,
            cpm: 380.0,
            est_reading_secs: (94_120.0 / 380.0) * 60.0,
            style_score: Some(5.78),
            style_label: Some("Typical".to_owned()),
            style_adjusted: false,
            has_knowledge: true,
            difficulty: Some(Difficulty::Moderate),
            running_words_known_pct: Some(97.5),
            running_chars_known_pct: Some(99.6),
            unique_words_known: Some((4_102, 4_995)),
            unique_chars_known: Some((2_305, 2_342)),
            status_counts: Some([41_200, 3_410, 12_800, 420, 890, 2_717]),
            name_tokens_excluded: 1_240,
            hapax_excluded: true,
            vocab_source: Some("Anki + HSK 1–6".to_owned()),
            folded_scripts: true,
            word_milestones: [
                (80, 412),
                (90, 1_190),
                (95, 2_480),
                (98, 4_890),
                (99, 5_504),
            ],
            char_milestones: vec![(95, 1_042), (98, 1_488)],
            curve_pts,
            word_length_tokens: [27_646, 30_104, 2_396, 1_044, 247],
            top_unknown_words: vec![
                ("隧道".to_owned(), 64),
                ("浦岛".to_owned(), 49),
                ("蝉鸣".to_owned(), 38),
                ("凉鞋".to_owned(), 31),
                ("眩晕".to_owned(), 27),
                ("走廊".to_owned(), 24),
                ("抽屉".to_owned(), 21),
                ("徘徊".to_owned(), 19),
                ("潮湿".to_owned(), 17),
                ("铁轨".to_owned(), 16),
                ("暮色".to_owned(), 14),
                ("轮廓".to_owned(), 13),
            ],
            top_frequent_words: vec![
                ("的".to_owned(), 3_120),
                ("我".to_owned(), 2_410),
                ("了".to_owned(), 1_980),
            ],
            proper_names: vec![
                "塔野薰".to_owned(),
                "花城杏子".to_owned(),
                "浦岛隧道".to_owned(),
                "加贺".to_owned(),
            ],
            proper_names_total: 12,
        }
    }

    #[test]
    fn book_report_renders_dark_and_light_and_no_knowledge() {
        let data = sample_report_data();
        let dark_img = render_book_report_rgba(&data, &YeduTheme::mocha());
        assert_eq!(dark_img.width(), 1600);
        assert!(dark_img.height() > 1200);

        let light_img = render_book_report_rgba(&data, &YeduTheme::latte());
        assert_eq!(light_img.dimensions(), dark_img.dimensions());

        let mut no_know = data.clone();
        no_know.has_knowledge = false;
        no_know.status_counts = None;
        no_know.difficulty = None;
        no_know.running_words_known_pct = None;
        no_know.unique_words_known = None;
        no_know.unique_chars_known = None;
        no_know.vocab_source = None;
        no_know.top_unknown_words.clear();
        let nk_img = render_book_report_rgba(&no_know, &YeduTheme::mocha());
        assert_eq!(nk_img.width(), 1600);
        assert!(nk_img.height() < dark_img.height());

        // Also exercise real cover image compositing + aura extraction
        let mut syn_cover = RgbaImage::new(240, 340);
        fill_vertical_gradient(&mut syn_cover, 0x1a3a6b, 0xe87b58);
        fill_circle_aa(&mut syn_cover, 120.0, 130.0, 54.0, rgba(0xf9e2af, 235));
        let mut png_bytes = Vec::new();
        let mut cursor = std::io::Cursor::new(&mut png_bytes);
        syn_cover
            .write_to(&mut cursor, image::ImageFormat::Png)
            .expect("encode cover");
        let mut with_cover = data.clone();
        with_cover.cover_bytes = Some(png_bytes);
        let cover_img = render_book_report_rgba(&with_cover, &YeduTheme::mocha());
        assert_eq!(cover_img.dimensions(), dark_img.dimensions());

        // Optional preview dump when HANSTAT_DUMP_REPORT_PNG_DIR is set
        if let Ok(dir) = std::env::var("HANSTAT_DUMP_REPORT_PNG_DIR") {
            let p = Path::new(&dir);
            let _ = std::fs::create_dir_all(p);
            let _ = dark_img.save(p.join("report_mocha.png"));
            let _ = light_img.save(p.join("report_latte.png"));
            let _ = nk_img.save(p.join("report_no_anki.png"));
            let _ = cover_img.save(p.join("report_with_cover.png"));
        }
    }
}

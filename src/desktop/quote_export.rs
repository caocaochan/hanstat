//! Pure-Rust offscreen PNG renderer (`ab_glyph` + `image`, zero egui!) for:
//! 1. Shareable Literary Quote Cards (`Square 1024×1024`, `Horizontal 1024×640`,
//!    `Vertical 640×1024`) styled in any of the 11 Reader Themes.
//! 2. Book Analysis Summary Reports (implemented in `crate::book_report_export`).

use crate::theme::ReaderTheme;
use ab_glyph::{Font, FontArc, FontRef, GlyphId, PxScale, ScaleFont};
use gpui::RenderImage;
use image::{Frame, Rgba, RgbaImage};
use std::path::Path;
use std::sync::{Arc, OnceLock};

pub(crate) fn wenkai() -> &'static FontRef<'static> {
    static F: OnceLock<FontRef<'static>> = OnceLock::new();
    F.get_or_init(|| {
        crate::icons::literary_font()
            .and_then(|font| FontRef::try_from_slice(font).ok())
            .unwrap_or_else(|| inter_reg().clone())
    })
}

fn inter_reg() -> &'static FontRef<'static> {
    static F: OnceLock<FontRef<'static>> = OnceLock::new();
    F.get_or_init(|| {
        FontRef::try_from_slice(crate::icons::INTER_REGULAR).expect("bundled Inter Regular")
    })
}

/// Optional on-demand CJK sans-serif font loaded from standard system font paths
/// so the Quote Card `Sans` font toggle visibly switches Chinese & Korean typography.
fn cjk_sans() -> Option<&'static FontArc> {
    static F: OnceLock<Option<FontArc>> = OnceLock::new();
    F.get_or_init(|| {
        let candidates: &[&str] = &[
            // Windows
            r"C:\Windows\Fonts\msyh.ttc",
            r"C:\Windows\Fonts\msjh.ttc",
            r"C:\Windows\Fonts\malgun.ttf",
            r"C:\Windows\Fonts\simhei.ttf",
            // macOS
            "/System/Library/Fonts/PingFang.ttc",
            "/System/Library/Fonts/Hiragino Sans GB.ttc",
            "/System/Library/Fonts/AppleSDGothicNeo.ttc",
            // Linux
            "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
            "/usr/share/fonts/truetype/noto/NotoSansCJK-Regular.ttc",
            "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
            "/usr/share/fonts/truetype/wqy/wqy-microhei.ttc",
        ];
        for path in candidates {
            if let Ok(bytes) = std::fs::read(path)
                && let Ok(font) = FontArc::try_from_vec(bytes)
                && font.glyph_id('中') != GlyphId(0)
            {
                return Some(font);
            }
        }
        None
    })
    .as_ref()
}

fn draw_text_font<F: Font>(
    img: &mut RgbaImage,
    font: &F,
    scale_px: f32,
    x: f32,
    y_baseline: f32,
    text: &str,
    col: Rgba<u8>,
) -> f32 {
    let scale = PxScale::from(scale_px);
    let scaled = font.as_scaled(scale);
    let mut caret = x;
    let mut prev = None;
    let iw = img.width() as i32;
    let ih = img.height() as i32;

    for ch in text.chars() {
        let gid = font.glyph_id(ch);
        if let Some(p) = prev {
            caret += scaled.kern(p, gid);
        }
        prev = Some(gid);
        let glyph = gid.with_scale_and_position(scale, ab_glyph::point(caret, y_baseline));
        if let Some(outlined) = font.outline_glyph(glyph) {
            let bounds = outlined.px_bounds();
            outlined.draw(|gx, gy, cov| {
                let px = bounds.min.x.floor() as i32 + gx as i32;
                let py = bounds.min.y.floor() as i32 + gy as i32;
                if px >= 0 && px < iw && py >= 0 && py < ih {
                    blend_px(img.get_pixel_mut(px as u32, py as u32), col, cov);
                }
            });
        }
        caret += scaled.h_advance(gid);
    }
    caret - x
}

fn measure_text_font<F: Font>(font: &F, scale_px: f32, text: &str) -> f32 {
    let scale = PxScale::from(scale_px);
    let scaled = font.as_scaled(scale);
    let mut caret = 0.0f32;
    let mut prev = None;
    for ch in text.chars() {
        let gid = font.glyph_id(ch);
        if let Some(p) = prev {
            caret += scaled.kern(p, gid);
        }
        prev = Some(gid);
        caret += scaled.h_advance(gid);
    }
    caret
}

pub use hanstat_reading_core::quote::QuoteAspect;

fn hex_rgba(rgb: u32, a: u8) -> Rgba<u8> {
    Rgba([
        ((rgb >> 16) & 0xff) as u8,
        ((rgb >> 8) & 0xff) as u8,
        (rgb & 0xff) as u8,
        a,
    ])
}

fn blend_px(dst: &mut Rgba<u8>, src: Rgba<u8>, alpha: f32) {
    let a = (alpha * (src[3] as f32 / 255.0)).clamp(0.0, 1.0);
    if a <= 0.0 {
        return;
    }
    let inv = 1.0 - a;
    dst[0] = (src[0] as f32 * a + dst[0] as f32 * inv).round() as u8;
    dst[1] = (src[1] as f32 * a + dst[1] as f32 * inv).round() as u8;
    dst[2] = (src[2] as f32 * a + dst[2] as f32 * inv).round() as u8;
    dst[3] = 255;
}

fn fill_rect(img: &mut RgbaImage, x0: i32, y0: i32, w: i32, h: i32, col: Rgba<u8>) {
    let iw = img.width() as i32;
    let ih = img.height() as i32;
    let xs = x0.max(0);
    let ys = y0.max(0);
    let xe = (x0 + w).min(iw);
    let ye = (y0 + h).min(ih);
    for y in ys..ye {
        for x in xs..xe {
            let p = img.get_pixel_mut(x as u32, y as u32);
            blend_px(p, col, 1.0);
        }
    }
}

fn stroke_rect(img: &mut RgbaImage, x: i32, y: i32, w: i32, h: i32, thick: i32, col: Rgba<u8>) {
    fill_rect(img, x, y, w, thick, col);
    fill_rect(img, x, y + h - thick, w, thick, col);
    fill_rect(img, x, y, thick, h, col);
    fill_rect(img, x + w - thick, y, thick, h, col);
}

fn draw_text(
    img: &mut RgbaImage,
    font: &FontRef<'static>,
    scale_px: f32,
    x: f32,
    y_baseline: f32,
    text: &str,
    col: Rgba<u8>,
) -> f32 {
    let scale = PxScale::from(scale_px);
    let scaled = font.as_scaled(scale);
    let mut caret = x;
    let mut prev = None;
    let iw = img.width() as i32;
    let ih = img.height() as i32;

    for ch in text.chars() {
        let gid = font.glyph_id(ch);
        if let Some(p) = prev {
            caret += scaled.kern(p, gid);
        }
        prev = Some(gid);
        let glyph = gid.with_scale_and_position(scale, ab_glyph::point(caret, y_baseline));
        if let Some(outlined) = font.outline_glyph(glyph) {
            let bb = outlined.px_bounds();
            outlined.draw(|gx, gy, cov| {
                let px = bb.min.x as i32 + gx as i32;
                let py = bb.min.y as i32 + gy as i32;
                if px >= 0 && px < iw && py >= 0 && py < ih && cov > 0.004 {
                    let p = img.get_pixel_mut(px as u32, py as u32);
                    blend_px(p, col, cov);
                }
            });
        }
        caret += scaled.h_advance(gid);
    }
    caret - x
}

fn measure_text(font: &FontRef<'static>, scale_px: f32, text: &str) -> f32 {
    let scaled = font.as_scaled(PxScale::from(scale_px));
    let mut w = 0.0;
    let mut prev = None;
    for ch in text.chars() {
        let gid = font.glyph_id(ch);
        if let Some(p) = prev {
            w += scaled.kern(p, gid);
        }
        prev = Some(gid);
        w += scaled.h_advance(gid);
    }
    w
}

fn wrap_text_with<F: Fn(&str) -> f32>(
    measure: F,
    scale_px: f32,
    text: &str,
    max_w: f32,
) -> Vec<String> {
    use hanstat_reading_core::typeset::{self as ts, Align, Cell, Opts};
    let mut lines = Vec::new();
    for para in text.lines() {
        let chars: Vec<char> = para.chars().collect();
        if chars.is_empty() {
            continue;
        }
        let cells: Vec<Cell> = chars
            .iter()
            .map(|&ch| {
                let s = ch.to_string();
                let w = measure(&s);
                Cell {
                    ch,
                    w,
                    em: scale_px,
                    punct: None,
                }
            })
            .collect();
        let composed = ts::compose(
            &cells,
            max_w,
            0.0,
            scale_px,
            Opts {
                korean: None,
                japanese: false,
                latin: None,
                squeeze_punct: false,
                latin_gap: true,
                justify: false,
                align: Align::Start,
            },
            &[],
        );
        for l in composed.lines {
            lines.push(chars[l.start..l.end].iter().collect());
        }
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    lines
}

#[derive(Clone, Copy)]
enum QuoteBodyFont<'a> {
    Ref(&'static FontRef<'static>),
    Arc(&'a FontArc),
}

impl<'a> QuoteBodyFont<'a> {
    fn measure(self, scale_px: f32, text: &str) -> f32 {
        match self {
            Self::Ref(f) => measure_text(f, scale_px, text),
            Self::Arc(f) => measure_text_font(f, scale_px, text),
        }
    }

    fn draw(
        self,
        img: &mut RgbaImage,
        scale_px: f32,
        x: f32,
        y: f32,
        text: &str,
        col: Rgba<u8>,
    ) -> f32 {
        match self {
            Self::Ref(f) => draw_text(img, f, scale_px, x, y, text, col),
            Self::Arc(f) => draw_text_font(img, f, scale_px, x, y, text, col),
        }
    }

    fn wrap(self, scale_px: f32, text: &str, max_w: f32) -> Vec<String> {
        wrap_text_with(|s| self.measure(scale_px, s), scale_px, text, max_w)
    }

    fn has_glyph(self, ch: char) -> bool {
        match self {
            Self::Ref(f) => f.glyph_id(ch).0 != 0,
            Self::Arc(f) => f.glyph_id(ch).0 != 0,
        }
    }

    /// Draws a single glyph rotated 90° clockwise, centred on `(cx, cy)` (UAX #50 `R`/`Tr` fallback).
    fn draw_rotated_cw(
        self,
        img: &mut RgbaImage,
        scale_px: f32,
        cx: f32,
        cy: f32,
        ch: char,
        col: Rgba<u8>,
    ) {
        fn paint<F: ab_glyph::Font>(
            img: &mut RgbaImage,
            font: &F,
            scale_px: f32,
            cx: f32,
            cy: f32,
            ch: char,
            col: Rgba<u8>,
        ) {
            let scale = PxScale::from(scale_px);
            let scaled = font.as_scaled(scale);
            let gid = font.glyph_id(ch);
            let adv = scaled.h_advance(gid);
            let mid_y = -(scaled.ascent() + scaled.descent()) * 0.5;
            let glyph = gid.with_scale_and_position(scale, ab_glyph::point(0.0, 0.0));
            if let Some(outlined) = font.outline_glyph(glyph) {
                let bb = outlined.px_bounds();
                let iw = img.width() as i32;
                let ih = img.height() as i32;
                outlined.draw(|gx, gy, cov| {
                    if cov <= 0.004 {
                        return;
                    }
                    // Local coordinates relative to em-box centre (adv/2, -mid_y).
                    let lx = bb.min.x + gx as f32 - adv * 0.5;
                    let ly = bb.min.y + gy as f32 + mid_y;
                    // 90° CW in screen coordinates (x right, y down): (lx, ly) -> (-ly, lx).
                    let px = (cx - ly).round() as i32;
                    let py = (cy + lx).round() as i32;
                    if px >= 0 && px < iw && py >= 0 && py < ih {
                        let p = img.get_pixel_mut(px as u32, py as u32);
                        blend_px(p, col, cov);
                    }
                });
            }
        }
        match self {
            Self::Ref(f) => paint(img, f, scale_px, cx, cy, ch, col),
            Self::Arc(f) => paint(img, f, scale_px, cx, cy, ch, col),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuoteOptions {
    pub vertical: bool,
    pub author: String,
    pub date: String,
    pub use_sans: bool,
    /// Optional explicit font file path for the quote body (independent of title font).
    pub quote_font_path: Option<std::path::PathBuf>,
    /// Optional explicit font file path for the book title / attribution.
    pub title_font_path: Option<std::path::PathBuf>,
    pub show_chapter: bool,
    pub show_date: bool,
    pub show_seal: bool,
}

impl Default for QuoteOptions {
    fn default() -> Self {
        Self {
            vertical: false,
            author: String::new(),
            date: String::new(),
            use_sans: false,
            quote_font_path: None,
            title_font_path: None,
            show_chapter: true,
            show_date: true,
            show_seal: true,
        }
    }
}

fn load_font_arc_cached(path: &Path) -> Option<FontArc> {
    use std::collections::HashMap;
    use std::sync::Mutex;
    static CACHE: OnceLock<Mutex<HashMap<std::path::PathBuf, Option<FontArc>>>> = OnceLock::new();
    let map = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(guard) = map.lock()
        && let Some(cached) = guard.get(path)
    {
        return cached.clone();
    }
    let loaded = std::fs::read(path)
        .ok()
        .and_then(|bytes| FontArc::try_from_vec(bytes).ok());
    if let Ok(mut guard) = map.lock() {
        guard.insert(path.to_path_buf(), loaded.clone());
    }
    loaded
}

fn vertical_punct(ch: char, lang: hanstat_reading_core::typeset::ScriptLang) -> Option<char> {
    hanstat_reading_core::typeset::vertical_punct_form_for(ch, lang, true)
}

/// Render a literary quote card as an RGBA image (supports Horizontal & Vertical `vertical-rl`).
pub fn render_quote_card_rgba(
    quote: &str,
    book_title: &str,
    chapter_label: &str,
    aspect: QuoteAspect,
    opts: &QuoteOptions,
    rth: &ReaderTheme,
) -> RgbaImage {
    render_quote_card_rgba_ex(quote, book_title, chapter_label, aspect, opts, rth).0
}

/// Render a quote card and also report whether the text still overflowed at the minimum font size.
pub fn render_quote_card_rgba_ex(
    quote: &str,
    book_title: &str,
    chapter_label: &str,
    aspect: QuoteAspect,
    opts: &QuoteOptions,
    rth: &ReaderTheme,
) -> (RgbaImage, bool) {
    let (w, h) = aspect.dims();
    let mut img = RgbaImage::from_pixel(w, h, hex_rgba(rth.desk, 255));

    // Outer bookplate sheet
    let pad = (w.min(h) as i32) / 16;
    let sheet_w = w as i32 - pad * 2;
    let sheet_h = h as i32 - pad * 2;
    fill_rect(
        &mut img,
        pad,
        pad,
        sheet_w,
        sheet_h,
        hex_rgba(rth.page, 255),
    );

    // Double bookplate hairline border
    let border_col = hex_rgba(rth.muted, 95);
    let accent_col = hex_rgba(rth.accent, 210);
    stroke_rect(&mut img, pad, pad, sheet_w, sheet_h, 2, border_col);
    stroke_rect(
        &mut img,
        pad + 14,
        pad + 14,
        sheet_w - 28,
        sheet_h - 28,
        1,
        hex_rgba(rth.muted, 55),
    );

    // Subtle corner accent ticks
    let inner_x = pad + 14;
    let inner_y = pad + 14;
    let inner_w = sheet_w - 28;
    let inner_h = sheet_h - 28;
    let tick = 22;
    fill_rect(&mut img, inner_x, inner_y, tick, 3, accent_col);
    fill_rect(&mut img, inner_x, inner_y, 3, tick, accent_col);
    fill_rect(
        &mut img,
        inner_x + inner_w - tick,
        inner_y + inner_h - 3,
        tick,
        3,
        accent_col,
    );
    fill_rect(
        &mut img,
        inner_x + inner_w - 3,
        inner_y + inner_h - tick,
        3,
        tick,
        accent_col,
    );

    let wk = wenkai();
    let custom_body_arc = opts
        .quote_font_path
        .as_deref()
        .and_then(load_font_arc_cached);
    let custom_title_arc = opts
        .title_font_path
        .as_deref()
        .and_then(load_font_arc_cached);
    let body_font = if let Some(ref f) = custom_body_arc {
        QuoteBodyFont::Arc(f)
    } else if opts.use_sans {
        if quote.is_ascii() {
            QuoteBodyFont::Ref(inter_reg())
        } else if let Some(sans) = cjk_sans() {
            QuoteBodyFont::Arc(sans)
        } else {
            QuoteBodyFont::Ref(wk)
        }
    } else {
        QuoteBodyFont::Ref(wk)
    };
    let title_font = if let Some(ref f) = custom_title_arc {
        QuoteBodyFont::Arc(f)
    } else {
        QuoteBodyFont::Ref(wk)
    };
    let ink = hex_rgba(rth.ink, 255);
    let text_margin = pad as f32 + 64.0;

    if opts.vertical {
        // Traditional right-to-left, top-to-bottom literary columns with binary-search auto-sizing
        // and proportional sideways Latin advances.
        let top_y = pad as f32 + 78.0;
        let bot_y = h as f32 - pad as f32 - 74.0;
        let col_avail_h = (bot_y - top_y).max(160.0);
        let avail_w = (w as f32 - pad as f32 * 2.0 - 220.0).max(120.0);
        let q_lang = if quote.chars().any(hanstat_reading_core::hangul::is_hangul) {
            hanstat_reading_core::typeset::ScriptLang::Ko
        } else if quote.chars().any(hanstat_reading_core::chars::is_kana) {
            hanstat_reading_core::typeset::ScriptLang::Ja
        } else {
            hanstat_reading_core::typeset::ScriptLang::ZhHans
        };

        type VertLayout = (Vec<Vec<(char, bool, f32)>>, usize);
        let layout_vert = |fpx: f32| -> VertLayout {
            let char_step = fpx * 1.18;
            let col_step = fpx * 1.62;
            let max_cols = ((avail_w / col_step).floor() as usize).max(2);
            let mut cols: Vec<Vec<(char, bool, f32)>> = Vec::new();
            for para in quote.lines() {
                let chars: Vec<char> = para.chars().collect();
                if chars.is_empty() {
                    continue;
                }
                let runs = hanstat_reading_core::typeset::vertical_runs(&chars);
                let mut sideways = vec![false; chars.len()];
                for (r, kind) in runs {
                    if kind == hanstat_reading_core::typeset::VerticalRun::Sideways {
                        for slot in &mut sideways[r] {
                            *slot = true;
                        }
                    }
                }
                let mut cur_col: Vec<(char, bool, f32)> = Vec::new();
                let mut cur_y = 0.0_f32;
                for i in 0..chars.len() {
                    let ch = chars[i];
                    let is_sw = sideways[i];
                    // Proportional advance along the vertical column for sideways Latin glyphs.
                    let step = if is_sw {
                        body_font
                            .measure(fpx, &ch.to_string())
                            .clamp(fpx * 0.34, fpx * 1.05)
                    } else {
                        char_step
                    };
                    if !cur_col.is_empty() && cur_y + step > col_avail_h {
                        cols.push(std::mem::take(&mut cur_col));
                        cur_y = 0.0;
                    }
                    cur_col.push((ch, is_sw, step));
                    cur_y += step;
                }
                if !cur_col.is_empty() {
                    cols.push(cur_col);
                }
            }
            (cols, max_cols)
        };

        // Binary-search largest font size in 18..=46 px that fits without truncating columns.
        let mut lo = 18.0_f32;
        let mut hi = 46.0_f32;
        for _ in 0..9 {
            let mid = (lo + hi) * 0.5;
            let (cols, max_cols) = layout_vert(mid);
            if cols.len() <= max_cols {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        let font_px = lo.round();
        let col_step = font_px * 1.62;
        let (mut cols, max_cols) = layout_vert(font_px);
        let overflowed = cols.len() > max_cols;
        cols.truncate(max_cols);

        let right_start = w as f32 - text_margin - font_px;
        for (ci, col) in cols.iter().enumerate() {
            let cx = right_start - ci as f32 * col_step;
            let mut cursor_y = top_y;
            for &(ch, is_sideways, step) in col.iter() {
                let y = cursor_y + step;
                let cy = cursor_y + step * 0.5;
                if is_sideways {
                    body_font.draw_rotated_cw(&mut img, font_px, cx + font_px * 0.5, cy, ch, ink);
                } else if let Some(pf) =
                    vertical_punct(ch, q_lang).filter(|&p| body_font.has_glyph(p))
                {
                    let s = pf.to_string();
                    let cw = body_font.measure(font_px, &s);
                    let x = cx + ((font_px - cw) * 0.5).max(0.0);
                    body_font.draw(&mut img, font_px, x, y, &s, ink);
                } else if hanstat_reading_core::uax50::vo(ch).rotates_without_vert() {
                    body_font.draw_rotated_cw(&mut img, font_px, cx + font_px * 0.5, cy, ch, ink);
                } else {
                    let s = ch.to_string();
                    let cw = body_font.measure(font_px, &s);
                    let x = cx + ((font_px - cw) * 0.5).max(0.0);
                    body_font.draw(&mut img, font_px, x, y, &s, ink);
                }
                cursor_y += step;
            }
        }

        // Left-side vertical attribution colophon
        let attr_x = text_margin + 10.0;
        fill_rect(
            &mut img,
            (attr_x + 48.0) as i32,
            top_y as i32,
            2,
            96,
            accent_col,
        );
        let mut meta_str = format!("︽{book_title}︾");
        if !opts.author.trim().is_empty() {
            meta_str.push('　');
            meta_str.push_str(opts.author.trim());
        }
        let meta_px = 22.0;
        for (i, ch) in meta_str.chars().take(24).enumerate() {
            let mapped = vertical_punct(ch, q_lang).unwrap_or(ch);
            let s = mapped.to_string();
            title_font.draw(
                &mut img,
                meta_px,
                attr_x,
                top_y + 18.0 + i as f32 * (meta_px * 1.15),
                &s,
                hex_rgba(rth.text, 235),
            );
        }
        let sub_line = hanstat_reading_core::quote::format_meta_line(
            None,
            opts.show_chapter.then_some(chapter_label),
            opts.show_date.then_some(opts.date.as_str()),
        )
        .unwrap_or_default();
        if !sub_line.is_empty() {
            draw_text(
                &mut img,
                inter_reg(),
                15.0,
                attr_x,
                bot_y - 42.0,
                &sub_line,
                hex_rgba(rth.muted, 210),
            );
        }
        // Seal stamp bottom-left
        if opts.show_seal {
            stroke_rect(
                &mut img,
                attr_x as i32,
                (bot_y - 26.0) as i32,
                48,
                28,
                2,
                accent_col,
            );
            draw_text(
                &mut img,
                wk,
                18.0,
                attr_x + 6.0,
                bot_y - 5.0,
                "夜读",
                accent_col,
            );
        }
        return (img, overflowed);
    }

    // Horizontal layout with binary-search auto-sizing
    let max_text_w = (w as f32) - text_margin * 2.0;
    let avail_h = (h as f32 - pad as f32 * 2.0 - 240.0).max(160.0);
    let max_px: f32 = match aspect {
        QuoteAspect::Square => 50.0,
        QuoteAspect::Horizontal => 46.0,
        QuoteAspect::Vertical => 44.0,
    };
    let mut lo = 18.0_f32;
    let mut hi = max_px;
    for _ in 0..9 {
        let mid = (lo + hi) * 0.5;
        let wrapped = body_font.wrap(mid, quote, max_text_w);
        if wrapped.len() as f32 * (mid * 1.65) <= avail_h {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    let font_px = lo.round();
    let mut lines = body_font.wrap(font_px, quote, max_text_w);
    let max_lines = (avail_h / (font_px * 1.65)).floor().max(2.0) as usize;
    let overflowed = lines.len() > max_lines;
    lines.truncate(max_lines);

    // Opening quotation mark ornament
    let line_h = font_px * 1.65;
    let block_h = lines.len() as f32 * line_h;
    let top_area = pad as f32 + 70.0;
    let bottom_area = h as f32 - pad as f32 - 140.0;
    let start_y = (top_area + ((bottom_area - top_area - block_h).max(0.0) * 0.45)) + font_px;

    draw_text(
        &mut img,
        wk,
        74.0,
        text_margin - 12.0,
        (start_y - font_px * 0.55).max(pad as f32 + 76.0),
        "「",
        hex_rgba(rth.accent, 90),
    );

    for (i, line) in lines.iter().enumerate() {
        body_font.draw(
            &mut img,
            font_px,
            text_margin,
            start_y + i as f32 * line_h,
            line,
            ink,
        );
    }

    // Attribution divider + title + author + chapter/date + colophon
    let footer_y = h as i32 - pad - 108;
    fill_rect(&mut img, text_margin as i32, footer_y, 72, 2, accent_col);

    let title_str = if opts.author.trim().is_empty() {
        format!("《{book_title}》")
    } else {
        format!("《{book_title}》 · {}", opts.author.trim())
    };
    title_font.draw(
        &mut img,
        25.0,
        text_margin,
        footer_y as f32 + 38.0,
        &title_str,
        hex_rgba(rth.text, 240),
    );
    if let Some(meta) = hanstat_reading_core::quote::format_meta_line(
        None,
        opts.show_chapter.then_some(chapter_label),
        opts.show_date.then_some(opts.date.as_str()),
    ) {
        title_font.draw(
            &mut img,
            19.0,
            text_margin,
            footer_y as f32 + 68.0,
            &meta,
            hex_rgba(rth.muted, 220),
        );
    }

    // Subtle 夜读 colophon seal bottom-right
    if opts.show_seal {
        let seal = "夜读";
        let seal_w = measure_text(wk, 22.0, seal);
        let seal_x = (w as f32) - text_margin - seal_w;
        draw_text(
            &mut img,
            wk,
            22.0,
            seal_x,
            footer_y as f32 + 52.0,
            seal,
            hex_rgba(rth.accent, 180),
        );
    }

    (img, overflowed)
}

/// Encode a literary quote card directly into PNG bytes (for clipboard copy or sharing).
pub fn encode_quote_card_png_bytes(
    quote: &str,
    book_title: &str,
    chapter_label: &str,
    aspect: QuoteAspect,
    opts: &QuoteOptions,
    rth: &ReaderTheme,
) -> Result<Vec<u8>, String> {
    let img = render_quote_card_rgba(quote, book_title, chapter_label, aspect, opts, rth);
    let mut cursor = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(img)
        .write_to(&mut cursor, image::ImageFormat::Png)
        .map_err(|e| format!("PNG encode failed: {e}"))?;
    Ok(cursor.into_inner())
}

/// Convert an RGBA image into a GPUI `RenderImage` (BGRA byte order).
pub fn rgba_to_render_image(mut rgba: RgbaImage) -> Arc<RenderImage> {
    for px in rgba.as_chunks_mut::<4>().0 {
        px.swap(0, 2);
    }
    Arc::new(RenderImage::new(vec![Frame::new(rgba)]))
}

/// Save a literary quote card PNG to `path`.
pub fn save_quote_card_png(
    path: &Path,
    quote: &str,
    book_title: &str,
    chapter_label: &str,
    aspect: QuoteAspect,
    opts: &QuoteOptions,
    rth: &ReaderTheme,
) -> Result<(), String> {
    let img = render_quote_card_rgba(quote, book_title, chapter_label, aspect, opts, rth);
    img.save(path).map_err(|e| format!("PNG save failed: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::READER_THEMES;

    #[test]
    fn quote_cards_render_at_exact_aspect_dimensions() {
        let rth = &READER_THEMES[0];
        for aspect in [
            QuoteAspect::Square,
            QuoteAspect::Horizontal,
            QuoteAspect::Vertical,
        ] {
            let img = render_quote_card_rgba(
                "囊萤夜读，字里行间。",
                "夜读测试",
                "第一章",
                aspect,
                &QuoteOptions::default(),
                rth,
            );
            assert_eq!(img.dimensions(), aspect.dims());
        }
    }
}

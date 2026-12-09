//! Pure-Rust offscreen PNG renderer (`ab_glyph` + `image`, zero egui!) for:
//! 1. Shareable Literary Quote Cards (`Square 1024×1024`, `Horizontal 1024×640`,
//!    `Vertical 640×1024`) styled in any of the 11 Reader Themes.
//! 2. Book Analysis Summary Cards (`1024×640`) styled in Catppuccin Mocha/Latte.

use crate::theme::{ReaderTheme, YeduTheme};
use ab_glyph::{Font, FontRef, PxScale, ScaleFont};
use gpui::RenderImage;
use image::{Frame, Rgba, RgbaImage};
use std::path::Path;
use std::sync::{Arc, OnceLock};

const WENKAI_TTF: &[u8] = include_bytes!("../../assets/fonts/LXGWWenKai-Medium.ttf");
const INTER_SEMIBOLD_TTF: &[u8] = include_bytes!("../../assets/fonts/Inter-SemiBold.ttf");
const INTER_REGULAR_TTF: &[u8] = include_bytes!("../../assets/fonts/Inter-Regular.ttf");

fn wenkai() -> &'static FontRef<'static> {
    static F: OnceLock<FontRef<'static>> = OnceLock::new();
    F.get_or_init(|| FontRef::try_from_slice(WENKAI_TTF).expect("bundled WenKai font"))
}

fn inter_sb() -> &'static FontRef<'static> {
    static F: OnceLock<FontRef<'static>> = OnceLock::new();
    F.get_or_init(|| FontRef::try_from_slice(INTER_SEMIBOLD_TTF).expect("bundled Inter SemiBold"))
}

fn inter_reg() -> &'static FontRef<'static> {
    static F: OnceLock<FontRef<'static>> = OnceLock::new();
    F.get_or_init(|| FontRef::try_from_slice(INTER_REGULAR_TTF).expect("bundled Inter Regular"))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum QuoteAspect {
    #[default]
    Square,
    Horizontal,
    Vertical,
}

impl QuoteAspect {
    pub fn dims(self) -> (u32, u32) {
        match self {
            Self::Square => (1024, 1024),
            Self::Horizontal => (1024, 640),
            Self::Vertical => (640, 1024),
        }
    }
}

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

fn wrap_text(font: &FontRef<'static>, scale_px: f32, text: &str, max_w: f32) -> Vec<String> {
    let mut lines = Vec::new();
    for para in text.lines() {
        let mut cur = String::new();
        for ch in para.chars() {
            let mut next = cur.clone();
            next.push(ch);
            if !cur.is_empty() && measure_text(font, scale_px, &next) > max_w {
                lines.push(cur);
                cur = ch.to_string();
            } else {
                cur = next;
            }
        }
        if !cur.is_empty() {
            lines.push(cur);
        }
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    lines
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct QuoteOptions {
    pub vertical: bool,
    pub author: String,
    pub date: String,
    pub use_sans: bool,
}

fn vertical_punct(ch: char) -> char {
    match ch {
        '「' => '﹁',
        '」' => '﹂',
        '『' => '﹃',
        '』' => '﹄',
        '《' => '︽',
        '》' => '︾',
        '〈' => '︿',
        '〉' => '﹀',
        '（' | '(' => '︵',
        '）' | ')' => '︶',
        '【' | '[' => '︻',
        '】' | ']' => '︼',
        '—' | '─' => '│',
        '…' => '⋮',
        other => other,
    }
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
    let body_font = if opts.use_sans && quote.is_ascii() {
        inter_reg()
    } else {
        wk
    };
    let ink = hex_rgba(rth.ink, 255);
    let text_margin = pad as f32 + 64.0;

    if opts.vertical {
        // Traditional right-to-left, top-to-bottom literary columns
        let q_len = quote.chars().count();
        let font_px: f32 = if q_len < 45 {
            42.0
        } else if q_len < 110 {
            34.0
        } else {
            27.0
        };
        let char_step = font_px * 1.18;
        let col_step = font_px * 1.62;
        let top_y = pad as f32 + 78.0;
        let bot_y = h as f32 - pad as f32 - 74.0;
        let chars_per_col = (((bot_y - top_y) / char_step).floor() as usize).max(5);

        let mut cols: Vec<Vec<char>> = Vec::new();
        for para in quote.lines() {
            let mut cur = Vec::new();
            for ch in para.chars() {
                if cur.len() >= chars_per_col {
                    cols.push(cur);
                    cur = Vec::new();
                }
                cur.push(vertical_punct(ch));
            }
            if !cur.is_empty() {
                cols.push(cur);
            }
        }
        let max_cols = (((w as f32 - pad as f32 * 2.0 - 220.0) / col_step).floor() as usize).max(2);
        cols.truncate(max_cols);

        let right_start = w as f32 - text_margin - font_px;
        for (ci, col) in cols.iter().enumerate() {
            let cx = right_start - ci as f32 * col_step;
            for (ri, &ch) in col.iter().enumerate() {
                let s = ch.to_string();
                let cw = measure_text(body_font, font_px, &s);
                let x = cx + ((font_px - cw) * 0.5).max(0.0);
                let y = top_y + (ri as f32 + 1.0) * char_step;
                draw_text(&mut img, body_font, font_px, x, y, &s, ink);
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
            let s = vertical_punct(ch).to_string();
            draw_text(
                &mut img,
                wk,
                meta_px,
                attr_x,
                top_y + 18.0 + i as f32 * (meta_px * 1.15),
                &s,
                hex_rgba(rth.text, 235),
            );
        }
        let sub_line = if !opts.date.trim().is_empty() {
            opts.date.trim().to_owned()
        } else {
            chapter_label.to_owned()
        };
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
        return img;
    }

    // Horizontal layout
    let max_text_w = (w as f32) - text_margin * 2.0;
    let q_len = quote.chars().count();
    let mut font_px: f32 = match aspect {
        QuoteAspect::Horizontal => {
            if q_len < 45 {
                46.0
            } else if q_len < 110 {
                38.0
            } else {
                31.0
            }
        }
        QuoteAspect::Square => {
            if q_len < 50 {
                50.0
            } else if q_len < 130 {
                40.0
            } else {
                32.0
            }
        }
        QuoteAspect::Vertical => {
            if q_len < 60 {
                44.0
            } else if q_len < 150 {
                36.0
            } else {
                29.0
            }
        }
    };

    let mut lines = wrap_text(body_font, font_px, quote, max_text_w);
    let max_lines = ((h as f32 - pad as f32 * 2.0 - 250.0) / (font_px * 1.65)).max(4.0) as usize;
    if lines.len() > max_lines {
        font_px = (font_px * 0.82).max(22.0);
        lines = wrap_text(body_font, font_px, quote, max_text_w);
        lines.truncate(max_lines + 2);
    }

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
        draw_text(
            &mut img,
            body_font,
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
    draw_text(
        &mut img,
        wk,
        25.0,
        text_margin,
        footer_y as f32 + 38.0,
        &title_str,
        hex_rgba(rth.text, 240),
    );
    let mut sub_parts = Vec::new();
    if !chapter_label.trim().is_empty() {
        sub_parts.push(chapter_label.trim().to_owned());
    }
    if !opts.date.trim().is_empty() {
        sub_parts.push(opts.date.trim().to_owned());
    }
    if !sub_parts.is_empty() {
        draw_text(
            &mut img,
            wk,
            19.0,
            text_margin,
            footer_y as f32 + 68.0,
            &sub_parts.join(" · "),
            hex_rgba(rth.muted, 220),
        );
    }

    // Subtle 夜读 colophon seal bottom-right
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

    img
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

/// Pure-Rust offscreen Book Analysis Summary Card (`1024×640`) PNG export.
#[allow(clippy::too_many_arguments)]
pub fn save_book_report_png(
    path: &Path,
    title: &str,
    difficulty_label: &str,
    known_pct: f64,
    total_words: u64,
    unique_words: u64,
    unique_chars: u64,
    words_98: u64,
    segments: &[(f32, u32)],
    th: &YeduTheme,
) -> Result<(), String> {
    let (w, h) = (1024u32, 640u32);
    let bg_hex = if th.dark { 0x181825 } else { 0xe6e9ef };
    let card_hex = if th.dark { 0x1e1e2e } else { 0xeff1f5 };
    let border_hex = if th.dark { 0x45475a } else { 0xbcc0cc };
    let text_hex = if th.dark { 0xcdd6f4 } else { 0x4c4f69 };
    let muted_hex = if th.dark { 0xa6adc8 } else { 0x6c6f85 };
    let mauve_hex = if th.dark { 0xcba6f7 } else { 0x8839ef };

    let mut img = RgbaImage::from_pixel(w, h, hex_rgba(bg_hex, 255));
    fill_rect(&mut img, 40, 40, 944, 560, hex_rgba(card_hex, 255));
    stroke_rect(&mut img, 40, 40, 944, 560, 2, hex_rgba(border_hex, 255));
    fill_rect(&mut img, 40, 40, 944, 5, hex_rgba(mauve_hex, 230));

    let wk = wenkai();
    let isb = inter_sb();
    let ireg = inter_reg();

    draw_text(
        &mut img,
        isb,
        16.0,
        84.0,
        96.0,
        "BOOK VOCABULARY ANALYSIS",
        hex_rgba(mauve_hex, 255),
    );
    draw_text(
        &mut img,
        wk,
        40.0,
        84.0,
        152.0,
        title,
        hex_rgba(text_hex, 255),
    );
    draw_text(
        &mut img,
        isb,
        20.0,
        84.0,
        192.0,
        &format!("Difficulty: {difficulty_label}"),
        hex_rgba(muted_hex, 255),
    );

    // 4 KPI tiles
    let kpis = [
        ("KNOWN COVERAGE", format!("{known_pct:.1}%")),
        ("TOTAL WORDS", crate::store::fmt_int(total_words)),
        ("UNIQUE WORDS", crate::store::fmt_int(unique_words)),
        ("WORDS FOR 98%", crate::store::fmt_int(words_98)),
    ];
    for (i, (lbl, val)) in kpis.iter().enumerate() {
        let kx = 84 + i as i32 * 222;
        let ky = 236;
        fill_rect(&mut img, kx, ky, 204, 118, hex_rgba(bg_hex, 255));
        stroke_rect(&mut img, kx, ky, 204, 118, 1, hex_rgba(border_hex, 180));
        draw_text(
            &mut img,
            isb,
            13.0,
            kx as f32 + 18.0,
            ky as f32 + 34.0,
            lbl,
            hex_rgba(muted_hex, 255),
        );
        draw_text(
            &mut img,
            isb,
            32.0,
            kx as f32 + 18.0,
            ky as f32 + 86.0,
            val,
            hex_rgba(text_hex, 255),
        );
    }

    // Stacked comprehension bar
    draw_text(
        &mut img,
        isb,
        15.0,
        84.0,
        412.0,
        "COMPREHENSION BREAKDOWN",
        hex_rgba(muted_hex, 255),
    );
    let bar_x = 84;
    let bar_y = 430;
    let bar_w = 856;
    let bar_h = 30;
    fill_rect(&mut img, bar_x, bar_y, bar_w, bar_h, hex_rgba(bg_hex, 255));
    let sum: f32 = segments.iter().map(|(v, _)| *v).sum::<f32>().max(0.001);
    let mut cx = bar_x as f32;
    for &(v, rgb) in segments {
        let seg_w = (v / sum) * bar_w as f32;
        if seg_w >= 1.0 {
            fill_rect(
                &mut img,
                cx.round() as i32,
                bar_y,
                seg_w.round() as i32,
                bar_h,
                hex_rgba(rgb, 255),
            );
            cx += seg_w;
        }
    }

    draw_text(
        &mut img,
        ireg,
        18.0,
        84.0,
        544.0,
        &format!(
            "Unique characters: {}  ·  Generated with 夜读",
            crate::store::fmt_int(unique_chars)
        ),
        hex_rgba(muted_hex, 230),
    );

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

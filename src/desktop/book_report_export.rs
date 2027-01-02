//! Book analysis print and preview. Both use the same 1200-unit layout.
//! The general edition uses a separate, vocabulary-independent analysis.

use crate::quote_export::wenkai;
use crate::stats_engine::FullBookAnalysis;
use crate::store::{fmt_duration, fmt_int};
use crate::theme::{ReaderTheme, reader_theme_by_id};
use ab_glyph::{Font, FontArc, FontRef, GlyphId, PxScale, ScaleFont};
use hanstat::analyze::{self, Report};
use hanstat::anki::{BookCoverage, Difficulty};
use image::{Rgba, RgbaImage};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, OnceLock};

pub const PRINT_SCALE: u32 = 3;
pub const WIDTH: u32 = 1200;
pub const THEMES: [&str; 4] = [
    "catppuccin-mocha",
    "catppuccin-macchiato",
    "catppuccin-frappe",
    "catppuccin-latte",
];

pub struct Personal {
    pub cpm: f64,
    pub style_offset: f64,
    pub status_counts: Option<[u64; 6]>,
}

pub struct BookReportData {
    pub title: String,
    pub report: Arc<Report>,
    pub style: Option<f32>,
    pub personal: Option<Personal>,
    pub cover: Option<image::DynamicImage>,
    pub date: String,
}

// Word lists, forced names and script folding can all change the text statistics.
// Reuse the prepared counts only if their segmentation was already independent.
// Never attach coverage, write a history entry or replace the active book report.
fn general_report(
    book: &hanstat::extract::Book,
    prep: &analyze::Prepared,
    included: &[bool],
    cancel: &AtomicBool,
) -> Result<Report, String> {
    let clean;
    let prep = if prep.user_words == 0
        && prep.known_words.is_empty()
        && !hanstat::seg_llm::was_reviewed(prep.llm_note.as_deref())
    {
        prep
    } else {
        clean = analyze::analyze_book_cancellable(
            book,
            prep.segmenter_kind,
            &[],
            &[],
            hanstat::cache::Cache::open().as_ref(),
            &|_, _| {},
            cancel,
        )?;
        &clean
    };
    Ok(analyze::build_report(book, prep, included, false))
}

impl BookReportData {
    pub fn prepare(
        a: &FullBookAnalysis,
        title: String,
        personal: Option<Personal>,
        cancel: &AtomicBool,
    ) -> Result<Self, String> {
        let report = if personal.is_some() {
            a.report.clone()
        } else {
            Arc::new(general_report(&a.book, &a.prep, &a.included, cancel)?)
        };
        let cover = a
            .book
            .cover
            .as_deref()
            .and_then(|b| image::load_from_memory(b).ok())
            .or_else(|| {
                [
                    hanstat::history::large_cover_path(&a.id),
                    hanstat::history::cover_path(&a.id),
                ]
                .into_iter()
                .find_map(|p| image::open(p).ok())
            })
            .map(|src| src.resize(468, 666, image::imageops::FilterType::Lanczos3));
        Ok(Self {
            title,
            report,
            style: a.style_score,
            personal,
            cover,
            date: hanstat::reading_stats::local_now()
                .strftime("%Y-%m-%d")
                .to_string(),
        })
    }

    fn coverage(&self) -> Option<&BookCoverage> {
        self.personal.as_ref().and(self.report.anki.as_ref())
    }

    fn reader_height(&self) -> u32 {
        match (&self.personal, self.coverage()) {
            (None, _) => 0,
            (Some(_), None) => 112,
            (Some(_), Some(_)) => 322,
        }
    }

    pub fn height(&self) -> u32 {
        1300 + self.reader_height()
            + if self.report.proper_names.is_empty() {
                0
            } else {
                46
            }
    }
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

use FontRole::{Literary, UiRegular as Regular, UiSemiBold as Bold};

#[derive(Clone, Copy)]
struct Ink {
    page: u32,
    text: u32,
    sub: u32,
    rule: u32,
    panel: u32,
    violet: u32,
    mint: u32,
    blue: u32,
    apricot: u32,
}

impl Ink {
    fn new(t: &ReaderTheme) -> Self {
        let violet = match t.id {
            "catppuccin-latte" => 0x8438e9,
            "catppuccin-macchiato" => 0xc6a0f6,
            "catppuccin-frappe" => 0xca9ee6,
            _ => 0xcba6f7,
        };
        let page = if t.dark { t.page } else { 0xfafaff };
        Self {
            page,
            text: t.text,
            sub: lerp_rgb(t.subtle, t.muted, 0.28),
            rule: lerp_rgb(page, t.muted, 0.36),
            panel: lerp_rgb(page, violet, if t.dark { 0.083 } else { 0.064 }),
            violet,
            mint: if t.dark { t.cyan } else { 0x16727a },
            blue: if t.dark { t.accent } else { 0x1d5ee1 },
            apricot: if t.dark { t.orange } else { 0xad4810 },
        }
    }
}

struct Page {
    img: RgbaImage,
    scale: f32,
    theme: &'static ReaderTheme,
    ink: Ink,
}

impl Page {
    fn text(&mut self, x: f32, y: f32, size: f32, role: FontRole, color: u32, label: &str) {
        let s = self.scale;
        draw_text_mixed(
            &mut self.img,
            role,
            size * s,
            x * s,
            y * s,
            0.,
            label,
            rgba(color, 255),
        );
    }
    fn right(&mut self, x: f32, y: f32, size: f32, role: FontRole, color: u32, label: &str) {
        self.text(
            x - measure_text_mixed(role, size, 0., label),
            y,
            size,
            role,
            color,
            label,
        );
    }
    fn caption(&mut self, x: f32, y: f32, color: u32, label: &str) {
        let s = self.scale;
        draw_text_mixed(
            &mut self.img,
            Bold,
            18. * s,
            x * s,
            y * s,
            1.8 * s,
            label,
            rgba(color, 255),
        );
    }
    fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, color: u32) {
        let s = self.scale;
        fill_rounded_rect_aa(
            &mut self.img,
            x * s,
            y * s,
            w * s,
            h * s,
            r * s,
            rgba(color, 255),
        );
    }
    fn dot(&mut self, x: f32, y: f32, r: f32, color: u32) {
        let s = self.scale;
        fill_circle_aa(&mut self.img, x * s, y * s, r * s, rgba(color, 255));
    }
    fn line(&mut self, a: (f32, f32), b: (f32, f32), width: f32, color: u32) {
        let s = self.scale;
        draw_line_aa(
            &mut self.img,
            a.0 * s,
            a.1 * s,
            b.0 * s,
            b.1 * s,
            width * s,
            rgba(color, 255),
        );
    }
    fn rule(&mut self, y: f32) {
        self.line((60., y), (1140., y), 1., self.ink.rule);
    }

    // Sun or moon above ridges fading into mist. Evaluate the same contours at
    // display and print scale so fine edges are rasterized at native resolution.
    fn landscape(&mut self) {
        let t = self.theme;
        let p = self.ink;
        let sky = if t.dark { t.bar } else { 0xe9efff };
        let haze = if t.dark {
            lerp_rgb(p.violet, t.orange, 0.46)
        } else {
            0xffe6d3
        };
        let s = self.scale;
        let center_y = if t.dark { 113. } else { 108. };
        const SUN_RADIUS: f32 = 40.;
        let ridges = [
            (174., 53., 1.7, lerp_rgb(sky, p.violet, 0.54)),
            (216., 41., 3.8, lerp_rgb(sky, p.blue, 0.52)),
            (245., 32., 0.9, lerp_rgb(sky, p.blue, 0.30)),
            (277., 21., 3.3, lerp_rgb(sky, p.violet, 0.18)),
        ];
        for ix in 0..self.img.width() {
            let x = (ix as f32 + 0.5) / s;
            let strength = ((x - 690.) / 285.).clamp(0., 1.);
            let peaks = ridges.map(|(base, amp, phase, color)| {
                let v = x / 52. + phase;
                let noise = (v * 2.7 + phase).sin() * 0.32
                    + (v * 6.3).sin() * 0.124
                    + (v * 16.2 + phase).sin() * 0.07
                    + (v * 38.).sin() * 0.027
                    + (v * 87.).cos() * 0.014;
                let ridge = base + amp * (v.sin() + noise);
                (ridge + (300. - ridge) * (1. - strength) * 0.82, color, base)
            });
            for iy in 0..(298. * s) as u32 {
                let y = (iy as f32 + 0.5) / s;
                let dist = ((x - 983.).powi(2) + (y - center_y).powi(2)).sqrt();
                let mut color = lerp_rgb(sky, haze, (1. - dist / 410.).max(0.).powi(2) * 0.65);
                if t.dark {
                    color = lerp_rgb(color, t.yellow, (64. - dist) * s + 0.5);
                } else {
                    let sun =
                        lerp_rgb(0xffdfa8, 0xf6b693, 0.5 + (y - center_y) / (2. * SUN_RADIUS));
                    color = lerp_rgb(color, sun, (SUN_RADIUS - dist) * s + 0.5);
                }
                for (ridge, ink, base) in peaks {
                    if y > ridge - 1. {
                        let mist = lerp_rgb(ink, sky, ((y - base + 30.) / 174.).min(0.58));
                        color = lerp_rgb(
                            color,
                            mist,
                            ((y - ridge) * s + 0.5).clamp(0., 1.) * (0.25 + strength * 0.75),
                        );
                    }
                }
                self.img.put_pixel(ix, iy, rgba(color, 255));
            }
        }
        if t.dark {
            for i in 1..37 {
                let x = 810. + ((i * 179) % 390) as f32;
                let y = 14. + ((i * i * 23) % 148) as f32;
                if y < 111. && (x - 983.).hypot(y - center_y) > 77. {
                    let c = lerp_rgb(sky, t.yellow, 0.34 + (i % 5) as f32 * 0.12);
                    self.dot(x, y, 0.7 + (i % 3) as f32 * 0.25, c);
                    if i % 7 == 0 {
                        self.line((x - 3.5, y), (x + 3.5, y), 1., c);
                        self.line((x, y - 5.), (x, y + 5.), 1., c);
                    }
                }
            }
        } else {
            for i in 0..12 {
                let (dy, dx) = (std::f32::consts::TAU * i as f32 / 12.).sin_cos();
                let point = |r: f32| (983. + dx * r, center_y + dy * r);
                self.line(
                    point(SUN_RADIUS + 7.),
                    point(SUN_RADIUS + 16.),
                    1.6,
                    0xebbf93,
                );
            }
        }
        let birds = if t.dark {
            [(944., 108., 1.), (977., 91., 0.65), (996., 112., 0.48)]
        } else {
            [(843., 134., 1.), (872., 115., 0.65), (889., 136., 0.48)]
        };
        for (x, y, k) in birds {
            let c = if t.dark { t.page } else { p.text };
            for side in [-1., 1.] {
                let wing = (x + side * 7. * k, y - 5. * k);
                self.line((x, y), wing, 2.4 * k, c);
                self.line(wing, (x + side * 15. * k, y - 6. * k), 1.6 * k, c);
            }
        }
        // A small pavilion on the foreground ridge, with lit windows at night.
        let silhouette = if t.dark { t.desk } else { 0x756fa7 };
        let window = if t.dark { t.yellow } else { sky };
        let cx = 1116.;
        let ground = 251.;
        for i in 0..=166 {
            let x = 1034. + i as f32;
            let y = ground
                + ((x - cx) * 0.073).sin() * 3.
                + ((x - cx) * 0.23).cos() * 1.2
                + (x - cx).abs() * 0.43
                + (cx - x).max(0.) * 0.24;
            if y < 298. {
                self.rect(x, y, 1., 298. - y, 0., silhouette);
            }
        }
        self.line((cx, 174.), (cx, 193.), 1.6, silhouette);
        self.dot(cx, 181., 2., silhouette);
        for i in 0..3 {
            let eaves = 199. + i as f32 * 19.;
            let half = 9. + i as f32 * 2.5;
            self.rect(cx - half, eaves - 2., half * 2., 21., 0., silhouette);
            for dx in [-0.62, 0., 0.62] {
                self.rect(cx + dx * half - 1.3, eaves + 3., 2.6, 5., 0., window);
            }
            for side in [-1., 1.] {
                for j in 0..=32 {
                    let f = j as f32 / 32.;
                    let x = cx + side * f * half * 2.1;
                    let top = eaves - 13. * (1. - f).powi(2) - 4. * f.powi(6);
                    self.line((x, top), (x, eaves + 1. - 4. * f.powi(6)), 1.6, silhouette);
                }
            }
        }
    }

    fn header(&mut self, d: &BookReportData) {
        let p = self.ink;
        self.landscape();
        let mut x = 60.;
        if let Some(cover) = &d.cover {
            let s = self.scale;
            let art = cover
                .resize(
                    (156. * s) as u32,
                    (222. * s) as u32,
                    image::imageops::FilterType::Lanczos3,
                )
                .into_rgba8();
            let w = art.width() as f32 / s;
            let h = art.height() as f32 / s;
            let top = (298. - h) * 0.5;
            self.rect(x + 4., top + 6., w, h, 3., self.theme.desk);
            image::imageops::overlay(&mut self.img, &art, (x * s) as i64, (top * s) as i64);
            x += w + 36.;
        }
        let r = &d.report;
        let title = d.title.split_whitespace().collect::<Vec<_>>().join(" ");
        let width = 800. - x;
        let size = ((width - 1.) / measure_text_mixed(Bold, 1., 0., &title)).clamp(41., 72.);
        let lines = wrap_text_mixed(Bold, size, &title, width, 2);
        let offset = if lines.len() == 1 { 0. } else { 17. };
        self.text(x, 82. - offset, 36., Literary, p.violet, "夜读");
        self.line(
            (x + 78., 60. - offset),
            (x + 78., 83. - offset),
            1.5,
            p.rule,
        );
        self.caption(
            x + 96.,
            77. - offset,
            p.violet,
            if d.personal.is_some() {
                "PERSONAL ANALYSIS"
            } else {
                "BOOK ANALYSIS"
            },
        );
        let y = if lines.len() == 1 {
            152. + size * 0.24
        } else {
            134.
        };
        for (i, line) in lines.iter().enumerate() {
            self.text(x, y + i as f32 * 54., size, Bold, p.text, line);
        }
        let lang = header_language_label(r);
        let sections = r.sections.iter().filter(|s| s.included).count();
        let scope = if sections == r.sections.len() {
            fmt_int(sections as u64)
        } else {
            format!("{sections} of {}", r.sections.len())
        };
        let noun = if r.sections.len() == 1 {
            "section"
        } else {
            "sections"
        };
        let meta = format!(
            "{}    /    {lang}    /    {scope} {noun}",
            r.format.to_uppercase()
        );
        self.text(
            x,
            229. + offset,
            fit_regular(&meta, 24., width - 28.),
            Regular,
            p.sub,
            &meta,
        );
    }

    fn totals(&mut self, r: &Report) {
        let p = self.ink;
        let unit = match r.lang.spec().count_unit {
            hanstat_reading_core::lang::CountUnit::Syllables => "syllables",
            hanstat_reading_core::lang::CountUnit::Words => "words",
            _ => "chars",
        };
        let char_heading = char_heading_label(r.lang);
        let latin = r.lang.is_latin();
        let stats = [
            (
                char_heading,
                if latin { r.letters } else { r.han_total },
                if latin {
                    format!("{:.1} per word", r.avg_word_len)
                } else {
                    format!("{} unique", fmt_int(r.han_unique as u64))
                },
                p.mint,
            ),
            (
                "WORDS",
                r.words_total,
                format!("{} unique", fmt_int(r.words_unique as u64)),
                p.violet,
            ),
            (
                "SENTENCES",
                r.sentences,
                format!("{:.1} {unit} on average", r.avg_sentence_han),
                p.blue,
            ),
            (
                "PARAGRAPHS",
                r.paragraphs,
                format!("{:.1} {unit} on average", r.avg_paragraph_han),
                p.apricot,
            ),
        ];
        for (i, (label, n, detail, color)) in stats.into_iter().enumerate() {
            let x = 60. + i as f32 * 280.;
            if i > 0 {
                self.line((x - 30., 333.), (x - 30., 423.), 1., p.rule);
            }
            self.caption(x, 345., p.sub, label);
            let value = fmt_int(n);
            self.text(x, 396., fit(&value, 54., 235.), Bold, color, &value);
            self.text(
                x,
                427.,
                fit_regular(&detail, 22., 232.),
                Regular,
                p.sub,
                &detail,
            );
        }
        self.rule(458.);
    }

    fn reader(&mut self, d: &BookReportData, personal: &Personal) {
        let p = self.ink;
        let r = &d.report;
        let time = fmt_duration(r.han_total as f64 * 60. / personal.cpm);
        let unit = r.lang.spec().count_unit.plural();
        let pace = format!("{:.0} {unit}/min", personal.cpm);
        let Some(k) = d.coverage() else {
            self.text(60., 525., 32., Bold, p.text, "Estimated reading time");
            self.right(845., 525., 24., Regular, p.sub, &pace);
            self.right(1140., 528., 40., Bold, p.violet, &time);
            self.rule(570.);
            return;
        };
        let known = |n: hanstat::anki::KnownCount| {
            format!("{} / {} unique", fmt_int(n.known), fmt_int(n.total))
        };
        let diff = Difficulty::from_percent(k.running_words.percent() - personal.style_offset);
        let adjusted = personal.style_offset.abs() > 0.05;
        let stats = [
            (
                "WORDS KNOWN",
                format!("{:.1}%", k.running_words.percent()),
                known(k.unique_words),
                p.mint,
            ),
            (
                match r.lang.spec().count_unit {
                    hanstat_reading_core::lang::CountUnit::Syllables => "SYLLABLES KNOWN",
                    hanstat_reading_core::lang::CountUnit::Words => "LETTERS KNOWN",
                    _ => "CHARS KNOWN",
                },
                format!("{:.1}%", k.running_chars.percent()),
                known(k.unique_chars),
                p.blue,
            ),
            ("READING TIME", time, pace, p.violet),
            (
                "DIFFICULTY",
                diff.label().to_owned(),
                if adjusted {
                    "Style adjusted"
                } else {
                    "By word coverage"
                }
                .to_owned(),
                p.apricot,
            ),
        ];
        self.rect(40., 482., 1120., 274., 20., p.panel);
        for (i, (label, value, detail, color)) in stats.into_iter().enumerate() {
            let x = 72. + i as f32 * 272.;
            self.caption(x, 524., p.sub, label);
            self.text(x, 569., fit(&value, 43., 234.), Bold, color, &value);
            self.text(
                x,
                598.,
                fit_regular(&detail, 21., 236.),
                Regular,
                p.sub,
                &detail,
            );
        }
        let counts = personal.status_counts.unwrap_or_default();
        let colors = [
            self.theme.words[4],
            self.theme.cyan,
            p.violet,
            self.theme.yellow,
            p.blue,
            self.theme.red,
        ];
        let total = counts.iter().sum::<u64>().max(1) as f32;
        let mut left = 72.;
        for (i, name) in ["Mature", "Young", "Listed", "Learning", "New", "Unknown"]
            .iter()
            .enumerate()
        {
            let w = 1056. * counts[i] as f32 / total;
            self.rect(left, 623., w, 13., 0., colors[i]);
            left += w;
            let x = 72. + i as f32 * 179.;
            self.dot(x + 5., 663., 5.5, colors[i]);
            self.text(x + 20., 670., 21., Regular, p.sub, name);
            let detail = format!(
                "{}  ·  {:.1}%",
                fmt_int(counts[i]),
                100. * counts[i] as f32 / total
            );
            self.text(
                x + 20.,
                698.,
                fit(&detail, 21., 145.),
                Bold,
                p.text,
                &detail,
            );
        }
        let mut sources = Vec::new();
        if k.from_anki {
            sources.push("Anki");
        }
        if !k.listed.source.trim().is_empty() {
            sources.push(k.listed.source.trim());
        }
        let source = sources.join(" + ");
        self.text(
            72.,
            735.,
            19.,
            Regular,
            p.sub,
            &truncate_text(Regular, 19., 0., &source, 410.),
        );
        let mut excluded = Vec::new();
        if k.name_tokens > 0 {
            excluded.push(format!("{} name tokens", fmt_int(k.name_tokens)));
        }
        if k.hapax_left_out > 0 {
            excluded.push(format!("{} singletons", fmt_int(k.hapax_left_out)));
        }
        if !excluded.is_empty() {
            self.right(
                1128.,
                735.,
                19.,
                Regular,
                p.sub,
                &format!("Word coverage excludes {}", excluded.join(" and ")),
            );
        }
        self.rule(780.);
    }

    fn coverage_chart(&mut self, r: &Report, y: f32) {
        let p = self.ink;
        self.text(60., y + 56., 34., Bold, p.text, "Word coverage");
        self.text(
            60.,
            y + 90.,
            22.,
            Regular,
            p.sub,
            "Share of the text covered by the most frequent words",
        );
        let (x, w, h) = (124., 497., 160.);
        let bottom = y + 292.;
        for i in 0..=4 {
            let yy = bottom - i as f32 * h / 4.;
            self.right(
                x - 13.,
                yy + 6.,
                19.,
                Regular,
                p.sub,
                &format!("{}%", i * 25),
            );
            self.line((x, yy), (x + w, yy), 1., p.rule);
        }
        if r.words_unique > 0 && r.words_total > 0 {
            let n = r.words_unique;
            let ticks = n.min(4);
            for i in 0..=ticks {
                let rank = i * n / ticks;
                let tx = x + w * rank as f32 / n as f32;
                let num = fmt_int(rank as u64);
                self.text(
                    tx - measure_text_mixed(Regular, 19., 0., &num) * 0.5,
                    bottom + 30.,
                    19.,
                    Regular,
                    p.sub,
                    &num,
                );
            }
            // Sample by column, retaining the steep left edge even on long books.
            let mut last = (x, bottom);
            let mut sum = 0u64;
            for (i, (_, count)) in r.word_freq.iter().enumerate() {
                sum += *count as u64;
                let t = (i + 1) as f32 / n as f32;
                let next = (x + t * w, bottom - h * sum as f32 / r.words_total as f32);
                if (next.0 - last.0) < 1. && (last.1 - next.1) < 1. && i + 1 < n {
                    continue;
                }
                let color = lerp_rgb(p.violet, p.mint, t);
                let s = self.scale;
                for col in (last.0 * s).round() as u32..(next.0 * s).round() as u32 {
                    let f = ((col as f32 + 0.5) / s - last.0) / (next.0 - last.0);
                    let top = last.1 + f * (next.1 - last.1);
                    for row in (top * s).ceil() as u32..(bottom * s) as u32 {
                        let alpha = 0.28 * (bottom - row as f32 / s) / h;
                        blend_px(self.img.get_pixel_mut(col, row), rgba(color, 255), alpha);
                    }
                }
                self.line(last, next, 3.8, color);
                last = next;
            }
        }
        self.line((673., y + 43.), (673., y + 318.), 1., p.rule);
        self.text(716., y + 56., 34., Bold, p.text, "Coverage targets");
        self.text(
            716.,
            y + 90.,
            22.,
            Regular,
            p.sub,
            "Distinct items needed to reach each share",
        );
        for (tx, label) in [
            (780., "SHARE"),
            (955., "WORDS"),
            (
                1140.,
                match r.lang.spec().count_unit {
                    hanstat_reading_core::lang::CountUnit::Syllables => "SYLLABLES",
                    hanstat_reading_core::lang::CountUnit::Words => "LETTERS",
                    _ => "CHARS",
                },
            ),
        ] {
            self.right(tx, y + 134., 18., Bold, p.sub, label);
        }
        for (i, target) in [80, 90, 95, 98, 99].into_iter().enumerate() {
            let base = y + 171. + i as f32 * 36.;
            let color = match target {
                95 => p.violet,
                98 => p.mint,
                _ => p.text,
            };
            if target == 95 || target == 98 {
                let bg = lerp_rgb(p.page, color, 0.10);
                self.rect(702., base - 24., 451., 34., 7., bg);
            }
            let at = |items: &[analyze::Coverage]| {
                items
                    .iter()
                    .find(|c| c.percent == target as f64)
                    .map(|c| c.items)
            };
            let words = at(&r.word_coverage);
            if let Some(rank) = words
                && (target == 95 || target == 98)
                && r.words_unique > 0
            {
                let tx = x + w * rank as f32 / r.words_unique as f32;
                let reached = r
                    .word_freq
                    .iter()
                    .take(rank)
                    .map(|(_, n)| *n as u64)
                    .sum::<u64>();
                let ty = bottom - h * reached as f32 / r.words_total.max(1) as f32;
                let mut dash = ty + 8.;
                while dash < bottom - 4. {
                    self.line((tx, dash), (tx, dash + 4.), 1.4, color);
                    dash += 9.;
                }
                self.dot(tx, ty, 7., p.page);
                self.dot(tx, ty, 5., color);
            }
            self.right(780., base, 23., Bold, color, &format!("{target}%"));
            for (tx, n) in [(955., words), (1140., at(&r.char_coverage))] {
                self.right(
                    tx,
                    base,
                    23.,
                    Bold,
                    color,
                    &n.map_or_else(|| "—".into(), |n| fmt_int(n as u64)),
                );
            }
        }
        self.rule(y + 354.);
    }

    fn vocabulary(&mut self, d: &BookReportData, y: f32) {
        let p = self.ink;
        let r = &d.report;
        self.text(60., y + 56., 34., Bold, p.text, "Word length");
        let avg = format!(
            "{:.2} {} per word",
            r.avg_word_len,
            match r.lang.spec().count_unit {
                hanstat_reading_core::lang::CountUnit::Syllables => "syllables",
                hanstat_reading_core::lang::CountUnit::Words => "letters",
                _ => "characters",
            }
        );
        self.text(60., y + 91., 22., Regular, p.sub, &avg);
        let max = r
            .word_length_tokens
            .iter()
            .copied()
            .max()
            .unwrap_or(0)
            .max(1);
        for (i, n) in r.word_length_tokens.into_iter().enumerate() {
            let base = y + 139. + i as f32 * 41.;
            let color = lerp_rgb(p.blue, p.mint, i as f32 / 4.);
            self.text(60., base, 23., Bold, p.text, r.lang.word_length_labels()[i]);
            self.rect(104., base - 12., 182., 10., 5., p.rule);
            self.rect(
                104.,
                base - 12.,
                182. * n as f32 / max as f32,
                10.,
                5.,
                color,
            );
            let count = fmt_int(n);
            self.right(400., base, fit(&count, 22., 100.), Bold, p.text, &count);
            self.right(
                488.,
                base,
                21.,
                Regular,
                p.sub,
                &format!("{:.1}%", percent(n, r.words_total)),
            );
        }
        self.line((531., y + 43.), (531., y + 305.), 1., p.rule);
        let unknown = d
            .coverage()
            .map(|k| &k.top_unknown_words)
            .filter(|v| !v.is_empty());
        let words = unknown.unwrap_or(&r.word_freq);
        self.text(
            575.,
            y + 56.,
            34.,
            Bold,
            p.text,
            if unknown.is_some() {
                "Most frequent unknown words"
            } else {
                "Most frequent words"
            },
        );
        if words.is_empty() {
            self.text(
                575.,
                y + 110.,
                23.,
                Regular,
                p.sub,
                "No words in these sections",
            );
        }
        let cols = if words.len() > 6 { 2 } else { 1 };
        let w = if cols == 2 { 258. } else { 565. };
        for (i, (word, count)) in words.iter().take(12).enumerate() {
            let x = 575. + 307. * (i / 6) as f32;
            let base = y + 107. + (i % 6) as f32 * 40.;
            self.text(x, base, 18., Bold, p.violet, &format!("{:02}", i + 1));
            let count = fmt_int(*count as u64);
            let room = w - 52. - measure_text_mixed(Regular, 22., 0., &count);
            let size = fit_regular(word, 29., room).max(21.);
            self.text(
                x + 38.,
                base,
                size,
                Regular,
                p.text,
                &truncate_text(Regular, size, 0., word, room),
            );
            self.right(x + w, base, 22., Regular, p.sub, &count);
        }
        self.rule(y + 342.);
    }

    fn footer(&mut self, d: &BookReportData, mut y: f32) {
        let r = &d.report;
        let p = self.ink;
        let unit = match r.lang.spec().count_unit {
            hanstat_reading_core::lang::CountUnit::Syllables => "syllables",
            _ => "chars",
        };
        let mut once = format!(
            "{} words ({:.1}%)",
            fmt_int(r.words_hapax as u64),
            percent(r.words_hapax as u64, r.words_unique as u64),
        );
        if !r.lang.is_latin() {
            once += &format!(
                "    ·    {} {unit} ({:.1}%)",
                fmt_int(r.han_hapax as u64),
                percent(r.han_hapax as u64, r.han_unique as u64)
            );
        }
        self.text(60., y + 42., 22., Bold, p.text, "Used once");
        self.text(203., y + 42., 22., Regular, p.sub, &once);
        let diversity = percent(r.words_unique as u64, r.words_total);
        self.right(
            1140.,
            y + 42.,
            22.,
            Bold,
            p.mint,
            &format!("{diversity:.1}% lexical diversity"),
        );
        let script = script_summary_label(r);
        self.text(60., y + 78., 22., Bold, p.text, "Text");
        self.text(203., y + 78., 22., Regular, p.sub, &script);
        if let Some(score) = d.style {
            let label = match r.lang {
                hanstat_reading_core::lang::Lang::Ko => "Korean prose",
                hanstat_reading_core::lang::Lang::Ja => "Japanese prose",
                hanstat_reading_core::lang::Lang::Zh => hanstat::style::label(score),
                _ => "Prose style",
            };
            self.right(
                1140.,
                y + 78.,
                22.,
                Bold,
                p.violet,
                &format!("{label}    ·    Style {score:.2} / 10"),
            );
        }
        if !r.proper_names.is_empty() {
            let names = r
                .proper_names
                .iter()
                .take(6)
                .map(|(name, _)| name.as_str())
                .collect::<Vec<_>>()
                .join("   ·   ");
            self.text(60., y + 119., 22., Bold, p.text, "Names");
            self.text(
                203.,
                y + 119.,
                23.,
                Regular,
                p.sub,
                &truncate_text(Regular, 23., 0., &names, 735.),
            );
            self.right(
                1140.,
                y + 119.,
                22.,
                Regular,
                p.sub,
                &format!("{} distinct", fmt_int(r.proper_names.len() as u64)),
            );
            y += 46.;
        }
        self.caption(60., y + 123., p.sub, "YEDU");
        self.line((138., y + 117.), (796., y + 117.), 1., p.rule);
        self.right(
            1140.,
            y + 123.,
            20.,
            Regular,
            p.sub,
            &format!("{}    /    {}", r.segmenter.label(), d.date),
        );
    }
}

fn header_language_label(r: &Report) -> String {
    if r.lang.is_zh() {
        if r.variant == hanstat::script::Variant::Unknown {
            "Chinese".to_owned()
        } else {
            format!("{:?} Chinese", r.variant)
        }
    } else {
        r.lang.name().to_owned()
    }
}

fn char_heading_label(lang: hanstat_reading_core::lang::Lang) -> &'static str {
    match lang {
        hanstat_reading_core::lang::Lang::Ko => "HANGUL SYLLABLES",
        hanstat_reading_core::lang::Lang::Ja => "KANA & KANJI",
        hanstat_reading_core::lang::Lang::Zh => "HAN CHARACTERS",
        _ => "LETTERS",
    }
}

fn script_summary_label(r: &Report) -> String {
    let counted = if r.lang.is_latin() {
        r.letters
    } else {
        r.han_total
    };
    let share = percent(counted, r.nonspace_total);
    match r.lang {
        hanstat_reading_core::lang::Lang::Ko => format!(
            "{share:.1}% Hangul    ·    {} Hanja    ·    {} eojeol",
            fmt_int(r.hanja.unwrap_or(0)),
            fmt_int(r.eojeol.unwrap_or(0))
        ),
        hanstat_reading_core::lang::Lang::Ja => format!("{share:.1}% Kana & Kanji"),
        hanstat_reading_core::lang::Lang::Zh => format!(
            "{share:.1}% Han characters{}",
            if r.chars_folded {
                "    ·    Scripts folded"
            } else {
                ""
            }
        ),
        _ => format!("{share:.1}% {} letters", r.lang.name()),
    }
}

fn percent(part: u64, total: u64) -> f64 {
    100. * part as f64 / total.max(1) as f64
}

fn fit(label: &str, size: f32, width: f32) -> f32 {
    size.min(width / measure_text_mixed(Bold, 1., 0., label))
}
fn fit_regular(label: &str, size: f32, width: f32) -> f32 {
    size.min(width / measure_text_mixed(Regular, 1., 0., label))
}

pub fn render(d: &BookReportData, theme_id: &str, scale: u32) -> RgbaImage {
    let theme = reader_theme_by_id(theme_id);
    let ink = Ink::new(theme);
    let mut page = Page {
        img: RgbaImage::from_pixel(WIDTH * scale, d.height() * scale, rgba(ink.page, 255)),
        scale: scale as f32,
        theme,
        ink,
    };
    page.header(d);
    page.totals(&d.report);
    if let Some(personal) = &d.personal {
        page.reader(d, personal);
    }
    let y = 458. + d.reader_height() as f32;
    page.coverage_chart(&d.report, y);
    page.vocabulary(d, y + 354.);
    page.footer(d, y + 696.);
    page.img
}

/// Paint a picture the shared core laid out. It holds the same shapes on every
/// device. Anything it leaves out is not known here either.
pub fn render_card(card: &serde_json::Value) -> RgbaImage {
    let n = |v: &serde_json::Value| v.as_f64().unwrap_or(0.) as f32;
    let color = |v: &serde_json::Value| {
        v.as_str()
            .and_then(crate::theme::parse_hex_u32)
            .unwrap_or(0)
    };
    // A picture never grows past what was planned for it.
    let side = |k: &str| (n(&card[k]) as u32).clamp(1, 2400);
    let mut img = RgbaImage::from_pixel(side("w"), side("h"), rgba(color(&card["back"]), 255));
    for d in card["draw"].as_array().into_iter().flatten() {
        let fill = |a: f32| rgba(color(&d["fill"]), (a.clamp(0., 1.) * 255.).round() as u8);
        if let Some(r) = d["rect"].as_array() {
            let [x, y, w, h] = [0, 1, 2, 3].map(|i| r.get(i).map_or(0., n));
            let round = n(&d["round"]);
            fill_rounded_rect_aa(&mut img, x, y, w, h, round, fill(n(&d["alpha"])));
            let art = d["cover"].as_str().and_then(|id| {
                [
                    hanstat::history::large_cover_path(id),
                    hanstat::history::cover_path(id),
                ]
                .into_iter()
                .find_map(|p| image::open(p).ok())
            });
            if let Some(art) = art {
                let art = art
                    .resize_to_fill(w as u32, h as u32, image::imageops::FilterType::Lanczos3)
                    .to_rgba8();
                let (bx, by) = (w / 2., h / 2.);
                for (px, py, c) in art.enumerate_pixels() {
                    let edge =
                        sd_rounded_box(px as f32 + 0.5 - bx, py as f32 + 0.5 - by, bx, by, round);
                    let (gx, gy) = (x as u32 + px, y as u32 + py);
                    if gx < img.width() && gy < img.height() {
                        blend_px(img.get_pixel_mut(gx, gy), *c, (0.5 - edge).clamp(0., 1.))
                    }
                }
            }
        } else if let Some(text) = d["text"].as_str() {
            let role = if d["bold"] == true { Bold } else { Regular };
            let (size, w) = (n(&d["size"]), n(&d["w"]));
            let text = truncate_text(role, size, 0., text, w);
            let mut x = n(&d["x"]);
            if d["end"] == true {
                x += w - measure_text_mixed(role, size, 0., &text)
            }
            draw_text_mixed(
                &mut img,
                role,
                size,
                x,
                n(&d["y"]) + size * 0.86,
                0.,
                &text,
                fill(1.),
            );
        }
    }
    img
}

pub struct CollectionExportBook {
    pub id: String,
    pub title: String,
    pub format: String,
    pub chars: u64,
    pub known_pct: Option<f64>,
    pub style_offset: f64,
    pub progress_pct: u8,
    pub marked_read: bool,
    pub cover: Option<image::DynamicImage>,
}

pub struct CollectionExportData {
    pub language_label: String,
    pub date: String,
    pub total_books: usize,
    pub finished_books: usize,
    pub total_chars: u64,
    /// What `total_chars` and a book's `chars` count.
    pub counted_in: hanstat_reading_core::lang::CountUnit,
    pub unique_words: u64,
    pub weighted_known_pct: Option<f64>,
    pub books: Vec<CollectionExportBook>,
}

/// Render a high-DPI PNG summary card of the user's library collection, matching
/// Android's `CollectionImageExport.kt` layout and metrics.
pub fn render_collection_png(data: &CollectionExportData, theme_id: &str) -> RgbaImage {
    let th = reader_theme_by_id(theme_id);
    let width: u32 = 1024;
    let margin = 52.0_f32;
    let body_w = width as f32 - 2.0 * margin;
    let row_h = 84.0_f32;
    let has_diff_bar = data.books.iter().any(|b| b.known_pct.is_some());
    let rows_top = if has_diff_bar { 318.0_f32 } else { 264.0_f32 };
    let included: Vec<&CollectionExportBook> = data.books.iter().take(36).collect();
    let remaining = data.total_books.saturating_sub(included.len());
    let height =
        (rows_top + included.len() as f32 * row_h + if remaining > 0 { 88.0 } else { 48.0 }).ceil()
            as u32;

    let bg_rgb = th.desk;
    let card_rgb = th.page;
    let surface_rgb = th.bar;
    let mut img = RgbaImage::from_pixel(width, height, rgba(bg_rgb, 255));

    // Header
    draw_text_mixed(
        &mut img,
        FontRole::UiSemiBold,
        44.0,
        margin,
        78.0,
        -0.4,
        &format!("{} library", data.language_label),
        rgba(th.text, 255),
    );
    let book_word = if data.total_books == 1 {
        "book"
    } else {
        "books"
    };
    let subtitle = format!(
        "夜读 · {} {} · {} finished · {}",
        data.total_books, book_word, data.finished_books, data.date
    );
    draw_text_mixed(
        &mut img,
        FontRole::UiRegular,
        24.0,
        margin,
        126.0,
        0.0,
        &subtitle,
        rgba(th.muted, 255),
    );

    // 4-KPI summary bar
    fill_rounded_rect_aa(
        &mut img,
        margin,
        156.0,
        body_w,
        82.0,
        16.0,
        rgba(card_rgb, 255),
    );
    let kpis: [(String, &str); 4] = [
        (fmt_int(data.total_books as u64), "Books"),
        (fmt_int(data.total_chars), data.counted_in.plural_title()),
        (
            if data.unique_words > 0 {
                fmt_int(data.unique_words)
            } else {
                "—".to_owned()
            },
            "Unique words",
        ),
        (
            data.weighted_known_pct
                .map(|p| format!("{p:.1}%"))
                .unwrap_or_else(|| "—".to_owned()),
            "Coverage",
        ),
    ];
    let cell_w = body_w / 4.0;
    for (idx, (val, lbl)) in kpis.iter().enumerate() {
        let left = margin + 18.0 + idx as f32 * cell_w;
        draw_text_mixed(
            &mut img,
            FontRole::UiSemiBold,
            30.0,
            left,
            195.0,
            -0.2,
            val,
            rgba(th.text, 255),
        );
        draw_text_mixed(
            &mut img,
            FontRole::UiRegular,
            19.0,
            left,
            224.0,
            0.0,
            lbl,
            rgba(th.muted, 255),
        );
    }

    // 5-band difficulty distribution stacked bar
    if has_diff_bar {
        let mut counts = [0u32; 5];
        for b in &data.books {
            if let Some(p) = b.known_pct {
                let d = Difficulty::from_percent(p - b.style_offset);
                counts[(d as usize).min(4)] += 1;
            }
        }
        let total = counts.iter().sum::<u32>().max(1) as f32;
        let band_rgbs = [th.words[4], th.cyan, th.yellow, th.orange, th.red];
        let mut x = margin;
        for (i, &c) in counts.iter().enumerate() {
            if c > 0 {
                let seg_w = body_w * (c as f32 / total);
                fill_rounded_rect_aa(
                    &mut img,
                    x,
                    260.0,
                    seg_w,
                    14.0,
                    3.0,
                    rgba(band_rgbs[i], 255),
                );
                x += seg_w;
            }
        }
        draw_text_mixed(
            &mut img,
            FontRole::UiRegular,
            18.0,
            margin,
            298.0,
            0.0,
            "Difficulty mix · Easy (green) → Very hard (red)",
            rgba(th.muted, 255),
        );
    }

    // Book rows
    for (idx, book) in included.iter().enumerate() {
        let top = rows_top + idx as f32 * row_h;
        let cov_x = margin;
        let cov_y = top + 4.0;
        let cov_w = 46.0_f32;
        let cov_h = 64.0_f32;
        fill_rounded_rect_aa(
            &mut img,
            cov_x,
            cov_y,
            cov_w,
            cov_h,
            6.0,
            rgba(surface_rgb, 255),
        );
        if let Some(cov) = &book.cover {
            let thumb = cov
                .resize_to_fill(
                    cov_w as u32,
                    cov_h as u32,
                    image::imageops::FilterType::Lanczos3,
                )
                .to_rgba8();
            for ty in 0..thumb.height() {
                for tx in 0..thumb.width() {
                    let fx = tx as f32 + 0.5 - cov_w * 0.5;
                    let fy = ty as f32 + 0.5 - cov_h * 0.5;
                    let d = sd_rounded_box(fx, fy, cov_w * 0.5, cov_h * 0.5, 6.0);
                    let a = (0.5 - d).clamp(0.0, 1.0);
                    if a > 0.001 {
                        let px = cov_x as u32 + tx;
                        let py = cov_y as u32 + ty;
                        if px < img.width() && py < img.height() {
                            blend_px(img.get_pixel_mut(px, py), *thumb.get_pixel(tx, ty), a);
                        }
                    }
                }
            }
        }

        let text_left = margin + 60.0;
        let text_max_w = body_w - 60.0 - 150.0;
        let title_str = truncate_text(FontRole::Literary, 26.0, 0.0, &book.title, text_max_w);
        draw_text_mixed(
            &mut img,
            FontRole::Literary,
            26.0,
            text_left,
            top + 30.0,
            0.0,
            &title_str,
            rgba(th.text, 255),
        );

        let mut parts: Vec<String> = Vec::new();
        if !book.format.is_empty() {
            parts.push(book.format.clone());
        }
        if book.chars > 0 {
            parts.push(format!(
                "{} {}",
                fmt_int(book.chars),
                data.counted_in.plural_short()
            ));
        }
        if let Some(p) = book.known_pct {
            parts.push(format!("{p:.1}% known"));
        }
        let detail = truncate_text(
            FontRole::UiRegular,
            19.0,
            0.0,
            &parts.join(" · "),
            text_max_w,
        );
        draw_text_mixed(
            &mut img,
            FontRole::UiRegular,
            19.0,
            text_left,
            top + 58.0,
            0.0,
            &detail,
            rgba(th.muted, 255),
        );

        // Right-aligned status badge
        let (badge_txt, badge_rgb) = if book.marked_read {
            ("Finished".to_owned(), th.words[4])
        } else if book.progress_pct > 0 {
            (format!("{}%", book.progress_pct), th.accent)
        } else {
            ("Unread".to_owned(), th.muted)
        };
        let bw = measure_text_mixed(FontRole::UiSemiBold, 18.0, 0.0, &badge_txt) + 24.0;
        let bx = margin + body_w - bw;
        let by = top + 20.0;
        let pill_bg = lerp_rgb(bg_rgb, badge_rgb, if th.dark { 0.22 } else { 0.14 });
        fill_rounded_rect_aa(&mut img, bx, by, bw, 30.0, 15.0, rgba(pill_bg, 255));
        draw_text_mixed(
            &mut img,
            FontRole::UiSemiBold,
            18.0,
            bx + 12.0,
            by + 21.0,
            0.0,
            &badge_txt,
            rgba(badge_rgb, 255),
        );
    }

    if remaining > 0 {
        let foot_y = rows_top + included.len() as f32 * row_h + 44.0;
        draw_text_mixed(
            &mut img,
            FontRole::UiRegular,
            21.0,
            margin,
            foot_y,
            0.0,
            &format!("+{remaining} more books in collection"),
            rgba(th.muted, 255),
        );
    }

    img
}

pub fn save_collection_png(
    data: &CollectionExportData,
    theme_id: &str,
    path: &std::path::Path,
) -> Result<(), String> {
    let img = render_collection_png(data, theme_id);
    img.save(path)
        .map_err(|e| format!("Failed to save collection PNG: {e}"))
}

fn hsla_to_rgba(c: gpui::Hsla, alpha_scale: f32) -> Rgba<u8> {
    let r: gpui::Rgba = c.into();
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    Rgba([byte(r.r), byte(r.g), byte(r.b), byte(r.a * alpha_scale)])
}

/// Render the desktop Title Card cover (`800×1200`, 2:3) as JPEG bytes so an
/// exported EPUB whose chosen cover is "Title card" embeds the drawn cover.
pub fn render_title_card_jpeg(
    id: &str,
    title: &str,
    th: &crate::theme::YeduTheme,
) -> Result<Vec<u8>, String> {
    const W: u32 = 800;
    const H: u32 = 1200;
    let accent = crate::store::book_fallback_accent(id, th);
    let top_c: gpui::Rgba =
        crate::theme::mix(accent, th.crust, if th.dark { 0.36 } else { 0.24 }).into();
    let bot_c: gpui::Rgba =
        crate::theme::mix(accent, th.mantle, if th.dark { 0.14 } else { 0.10 }).into();

    // 155° CSS linear gradient matching `components::book_cover`.
    let rad = 155.0_f32.to_radians();
    let (dx, dy) = (rad.sin(), -rad.cos());
    let corners = [
        (0.0_f32, 0.0_f32),
        (W as f32, 0.0),
        (0.0, H as f32),
        (W as f32, H as f32),
    ];
    let mut min_p = f32::INFINITY;
    let mut max_p = f32::NEG_INFINITY;
    for (cx, cy) in corners {
        let p = cx * dx + cy * dy;
        min_p = min_p.min(p);
        max_p = max_p.max(p);
    }
    let span = (max_p - min_p).max(1.0);

    let mut img = RgbaImage::new(W, H);
    for y in 0..H {
        let fy = y as f32;
        for x in 0..W {
            let t = (((x as f32) * dx + fy * dy) - min_p) / span;
            let t = t.clamp(0.0, 1.0);
            let ch = |a: f32, b: f32| ((a + (b - a) * t).clamp(0.0, 1.0) * 255.0).round() as u8;
            img.put_pixel(
                x,
                y,
                Rgba([
                    ch(top_c.r, bot_c.r),
                    ch(top_c.g, bot_c.g),
                    ch(top_c.b, bot_c.b),
                    255,
                ]),
            );
        }
    }

    // Subtle bound-book left spine crease.
    let crease_w = 28u32;
    for x in 0..crease_w {
        let frac = x as f32 / crease_w as f32;
        let col = if frac < 0.45 {
            Rgba([0, 0, 0, ((1.0 - frac / 0.45) * 0.24 * 255.0).round() as u8])
        } else {
            let f = 1.0 - (frac - 0.45) / 0.55;
            Rgba([255, 255, 255, (f * 0.10 * 255.0).round() as u8])
        };
        for y in 0..H {
            blend_px(img.get_pixel_mut(x, y), col, 1.0);
        }
    }

    let pad = 88.0_f32;
    let max_w = W as f32 - pad * 2.0;

    // Top accent rule.
    fill_rounded_rect_aa(
        &mut img,
        pad,
        pad,
        W as f32 * 0.24,
        12.0,
        6.0,
        hsla_to_rgba(accent, 0.85),
    );

    // Book title: match `components::book_cover` (WenKai for CJK, Inter for Latin).
    let clean_title = title.trim();
    let has_cjk = clean_title.chars().any(|c| (c as u32) >= 0x2E80);
    let title_role = if has_cjk {
        FontRole::Literary
    } else {
        FontRole::UiSemiBold
    };
    let mut title_size = 104.0_f32;
    if !has_cjk && !clean_title.is_empty() {
        let longest_w = clean_title
            .split([' ', '-'])
            .filter(|w| !w.is_empty())
            .map(|w| measure_text_mixed(title_role, 1.0, 0.0, w))
            .fold(1.0_f32, f32::max);
        title_size = title_size.min(max_w / longest_w);
    }
    title_size = title_size.clamp(40.0, 104.0);
    let mut lines = wrap_text_mixed(title_role, title_size, clean_title, max_w, 6);
    while lines.len() > 4 && title_size > 48.0 {
        title_size -= 6.0;
        lines = wrap_text_mixed(title_role, title_size, clean_title, max_w, 6);
    }

    let line_h = title_size * 1.32;
    let block_h = lines.len() as f32 * line_h;
    let top_bound = pad + 72.0;
    let bottom_bound = H as f32 - pad - 100.0;
    let start_y =
        top_bound + ((bottom_bound - top_bound) - block_h).max(0.0) * 0.5 + title_size * 0.82;
    let text_col = hsla_to_rgba(th.text, 1.0);
    for (i, line) in lines.iter().enumerate() {
        draw_text_mixed(
            &mut img,
            title_role,
            title_size,
            pad,
            start_y + i as f32 * line_h,
            0.0,
            line,
            text_col,
        );
    }

    // Bottom 夜读 mark.
    let mark_size = (title_size * 0.56).clamp(38.0, 56.0);
    draw_text_mixed(
        &mut img,
        FontRole::Literary,
        mark_size,
        pad,
        H as f32 - pad,
        0.0,
        "夜读",
        hsla_to_rgba(th.subtext1, 0.72),
    );

    hanstat::covers::jpeg(&img)
}

#[cfg(test)]
mod tests {
    use super::*;
    use hanstat::anki::{Knowledge, Status};
    use hanstat::extract::{Book, Section, SectionKind};
    use hanstat::segment::SegmenterKind;
    use hanstat_reading_core::lang::Lang;

    fn book() -> Book {
        Book {
            title: Some("通往夏天的隧道，再见的出口".to_owned()),
            lang: Lang::Zh,
            locale: None,
            format: "EPUB",
            notes: vec![],
            cover: None,
            sections: vec![Section {
                label: "One".into(),
                kind: SectionKind::Body,
                paragraphs: vec!["小明走进隧道，回头看了看美丽的夏天。".into()],
                href: None,
            }],
        }
    }

    #[test]
    fn general_counts_ignore_both_dictionaries() {
        let b = book();
        let kind = SegmenterKind::Jieba;
        let clean = analyze::analyze_book(&b, kind, &[], &[], &|_, _| {}).unwrap();
        let expected = analyze::build_report(&b, &clean, &[true], false);
        for (forced, known) in [
            (vec!["小明走进隧道".into()], vec![]),
            (vec![], vec!["美丽的夏天".into()]),
        ] {
            let prep = analyze::analyze_book(&b, kind, &forced, &known, &|_, _| {}).unwrap();
            let report = general_report(&b, &prep, &[true], &AtomicBool::new(false)).unwrap();
            assert_eq!(report.word_freq, expected.word_freq);
            assert_eq!((report.user_words, report.known_words), (0, 0));
            assert!(!report.chars_folded && report.anki.is_none());
        }
    }

    fn sample() -> BookReportData {
        let mut b = book();
        b.sections.resize(14, b.sections[0].clone());
        let mut stats = analyze::SectionStats::default();
        for (i, w) in [
            "的", "我", "了", "是", "在", "他", "不", "你", "有", "就", "她", "也", "隧道", "浦岛",
            "蝉鸣", "凉鞋", "眩晕", "走廊", "抽屉", "徘徊", "潮湿", "铁轨", "暮色", "轮廓",
        ]
        .iter()
        .enumerate()
        {
            stats.words.insert(w.to_string(), (3800 / (1 + i)) as u32);
        }
        let mut knowledge = Knowledge::empty(false);
        knowledge.from_anki = true;
        knowledge.listed.source = "HSK 1–6".to_owned();
        for word in stats.words.keys().filter(|w| w.chars().count() == 1) {
            knowledge.words.insert(word.clone(), Status::Mature);
        }
        for i in 0..6100 {
            let ch = char::from_u32(0x6000 + i).unwrap();
            let w = match i % 100 {
                0..=23 => ch.to_string(),
                24..=29 => format!("向{ch}来"),
                30..=32 => format!("一{ch}一夜"),
                33 => format!("在{ch}的身边"),
                _ => format!("天{ch}"),
            };
            if i % 7 != 0 {
                let status = match i % 36 {
                    0 => Status::Learning,
                    1 => Status::New,
                    _ => [Status::Listed, Status::Mature, Status::Young][i as usize % 3],
                };
                knowledge.words.insert(w.clone(), status);
            }
            stats
                .words
                .insert(w, if i < 3610 { 12500 / (100 + i) } else { 1 });
        }
        for i in 0..2350 {
            let ch = char::from_u32(0x5000 + i).unwrap();
            let n = 27000 / (i + 20) / 7 + if i < 450 { 182 } else { 0 };
            stats.han.insert(ch, n);
            if i < 2140 {
                knowledge.chars.insert(ch, Status::Mature);
            }
        }
        stats.class_counts[0] = stats.han.values().map(|&n| n as u64).sum();
        stats.class_counts[3] = 16590;
        stats.sentences = 3021;
        stats.paragraphs = 1094;
        let mut prep = analyze::Prepared {
            segmenter_kind: SegmenterKind::Ltp,
            variant: hanstat::script::Variant::Simplified,
            folding_note: None,
            stats: vec![stats],
            user_words: 0,
            auto_names: vec![],
            known_words: vec![],
            cached: false,
            llm_note: None,
        };
        prep.stats.resize(14, Default::default());
        let mut r = analyze::build_report(&b, &prep, &[true; 14], false);
        r.anki = Some(BookCoverage::compute(
            &knowledge,
            &r.char_freq,
            &r.word_freq,
            &Default::default(),
            false,
        ));
        let status_counts =
            crate::stats_engine::BookOverviewPrecomputed::compute(&b, &r).status_counts;
        BookReportData {
            title: b.title.unwrap(),
            report: Arc::new(r),
            style: Some(5.78),
            personal: Some(Personal {
                cpm: 380.,
                style_offset: 0.,
                status_counts,
            }),
            cover: None,
            date: "2026-12-13".into(),
        }
    }

    fn dump(name: &str, img: &RgbaImage) {
        if let Some(dir) = std::env::var_os("HANSTAT_DUMP_REPORT_PNG_DIR") {
            std::fs::create_dir_all(&dir).unwrap();
            img.save(std::path::Path::new(&dir).join(format!("{name}.png")))
                .unwrap();
        }
    }

    #[test]
    fn general_pixels_are_independent_of_reader_coverage() {
        let mut d = sample();
        d.personal = None;
        let general = render(&d, THEMES[0], 1);
        dump("general", &general);
        Arc::make_mut(&mut d.report).anki = None;
        assert!(general == render(&d, THEMES[0], 1));
        let light = render(&d, THEMES[3], 1);
        dump("latte", &light);
        assert_ne!(light.get_pixel(0, 0), general.get_pixel(0, 0));
        if std::env::var_os("HANSTAT_DUMP_REPORT_PNG_DIR").is_some() {
            dump("general-print", &render(&d, THEMES[0], PRINT_SCALE));
            dump("latte-print", &render(&d, THEMES[3], PRINT_SCALE));
        }
    }

    #[test]
    fn empty_selection_is_renderable() {
        let b = book();
        let prep = analyze::analyze_book(&b, SegmenterKind::Jieba, &[], &[], &|_, _| {}).unwrap();
        let r = general_report(&b, &prep, &[false], &AtomicBool::new(false)).unwrap();
        assert_eq!(r.words_total, 0);
        let mut d = sample();
        d.report = Arc::new(r);
        d.personal = None;
        d.style = None;
        assert_eq!(render(&d, THEMES[0], 1).dimensions(), (WIDTH, 1300));
    }

    #[test]
    fn personal_png_and_cover() {
        let mut d = sample();
        let print = render(&d, THEMES[1], PRINT_SCALE);
        assert_eq!(print.dimensions(), (3600, d.height() * 3));
        dump("personal-print", &print);
        dump(
            "personal",
            &image::imageops::thumbnail(&print, WIDTH, d.height()),
        );
        Arc::make_mut(&mut d.report).anki = None;
        d.cover = Some(image::DynamicImage::ImageRgba8(RgbaImage::from_pixel(
            220,
            320,
            rgba(0x7087a1, 255),
        )));
        d.title="여름날의 터널  —  An exceptionally long bilingual book title for checking line breaks and truncation".into();
        let r = Arc::make_mut(&mut d.report);
        r.segmenter = SegmenterKind::Kiwi;
        r.proper_names.push(("서울".into(), 35));
        let pace = render(&d, THEMES[2], 1);
        dump("pace", &pace);
        assert!(pace.height() * 3 < print.height());
    }

    #[test]
    fn progress_recap_card_paints_only_what_it_was_given() {
        let card = serde_json::json!({"w":300,"h":200,"back":"#101020","draw":[
            {"rect":[10,10,80,120],"round":10,"fill":"#ff0000","alpha":1.0,"cover":"no such book"},
            {"rect":[280,180,60,60],"round":0,"fill":"#00ff00","alpha":0.5},
            {"text":"一个非常长的书名一个非常长的书名","x":100,"y":20,"w":120,"size":30,"bold":true,"fill":"#ffffff"},
            {"text":"12","x":100,"y":100,"w":120,"size":30,"bold":false,"fill":"#ffffff","end":true}
        ]});
        let img = render_card(&card);
        assert_eq!(img.dimensions(), (300, 200));
        assert_eq!(
            img.get_pixel(50, 60).0,
            [255, 0, 0, 255],
            "a missing cover keeps its plain book"
        );
        assert_eq!(img.get_pixel(10, 10).0[0], 16, "the corner is round");
        assert!(
            img.get_pixel(299, 199).0[1] > 100,
            "a shape past the edge is cut"
        );
        let inked = |x: std::ops::Range<u32>, y: std::ops::Range<u32>| {
            y.flat_map(|y| x.clone().map(move |x| (x, y)))
                .any(|(x, y)| img.get_pixel(x, y).0[2] > 150)
        };
        assert!(
            inked(100..222, 15..60) && !inked(224..280, 15..60),
            "a long title ends with its width"
        );
        assert!(
            !inked(100..170, 95..140) && inked(180..222, 95..140),
            "the number stands at the right"
        );
    }

    #[test]
    fn collection_png_renders_summary_and_books() {
        let data = CollectionExportData {
            language_label: "Chinese".into(),
            date: "2026-12-16".into(),
            total_books: 2,
            finished_books: 1,
            total_chars: 185_000,
            counted_in: hanstat_reading_core::lang::CountUnit::Han,
            unique_words: 9_420,
            weighted_known_pct: Some(94.6),
            books: vec![
                CollectionExportBook {
                    id: "a".into(),
                    title: "三体".into(),
                    format: "EPUB".into(),
                    chars: 120_000,
                    known_pct: Some(96.2),
                    style_offset: 0.0,
                    progress_pct: 100,
                    marked_read: true,
                    cover: None,
                },
                CollectionExportBook {
                    id: "b".into(),
                    title: "여름날의 터널".into(),
                    format: "EPUB".into(),
                    chars: 65_000,
                    known_pct: Some(91.5),
                    style_offset: 0.0,
                    progress_pct: 42,
                    marked_read: false,
                    cover: None,
                },
            ],
        };
        let dark = render_collection_png(&data, THEMES[0]);
        let light = render_collection_png(&data, THEMES[3]);
        assert_eq!(dark.width(), 1024);
        assert!(dark.height() >= 480);
        assert_ne!(dark.get_pixel(0, 0), light.get_pixel(0, 0));
    }

    #[test]
    fn report_labels_and_render_support_ja_en_de_fr() {
        use hanstat_reading_core::lang::Lang;
        for (lang, expected_header, expected_char_heading, expected_script_fragment) in [
            (Lang::Ja, "Japanese", "KANA & KANJI", "Kana & Kanji"),
            (Lang::En, "English", "LETTERS", "English letters"),
            (Lang::De, "German", "LETTERS", "German letters"),
            (Lang::Fr, "French", "LETTERS", "French letters"),
            (Lang::Es, "Spanish", "LETTERS", "Spanish letters"),
        ] {
            let mut d = sample();
            let r = Arc::make_mut(&mut d.report);
            r.lang = lang;
            r.language = lang.name();
            r.segmenter = match lang {
                Lang::Ja => SegmenterKind::Sudachi,
                _ => SegmenterKind::European,
            };
            assert_eq!(header_language_label(r), expected_header);
            assert_ne!(header_language_label(r), "Chinese");
            assert_eq!(char_heading_label(r.lang), expected_char_heading);
            assert_ne!(char_heading_label(r.lang), "HAN CHARACTERS");
            let summary = script_summary_label(r);
            assert!(
                summary.contains(expected_script_fragment),
                "unexpected summary for {lang:?}: {summary}"
            );
            assert!(!summary.contains("Han characters"));
            let img = render(&d, THEMES[0], 1);
            assert_eq!(img.width(), WIDTH);
        }
    }

    #[test]
    fn title_card_jpeg_renders_dark_and_light() {
        let dump_dir = std::env::var_os("YEDU_DUMP_TITLE_CARDS").map(std::path::PathBuf::from);
        if let Some(dir) = &dump_dir {
            let _ = std::fs::create_dir_all(dir);
        }
        for (tag, id, title, th) in [
            (
                "zh-mocha",
                "0123456789abcdef",
                "三体 · 地球往事",
                crate::theme::YeduTheme::mocha(),
            ),
            (
                "en-latte",
                "fedcba9876543210",
                "A Very Long English Novel Title",
                crate::theme::YeduTheme::latte(),
            ),
            (
                "ko-mocha",
                "1122334455667788",
                "여름날의 터널",
                crate::theme::YeduTheme::mocha(),
            ),
        ] {
            let bytes = render_title_card_jpeg(id, title, &th).unwrap();
            let decoded = image::load_from_memory(&bytes).unwrap();
            assert_eq!((decoded.width(), decoded.height()), (800, 1200));
            if let Some(dir) = &dump_dir {
                std::fs::write(dir.join(format!("desktop-card-{tag}.jpg")), &bytes).unwrap();
            }
        }
    }
}

//! Blurred translations.

use super::*;

pub(super) fn erf_approx(x: f32) -> f32 {
    let sign = x.signum();
    let x = x.abs();
    let t = 1.0 / (1.0 + 0.3275911 * x);
    let y = 1.0
        - (((((1.0614054 * t - 1.453152) * t) + 1.4214137) * t - 0.28449674) * t + 0.2548296)
            * t
            * (-x * x).exp();
    sign * y
}

pub(super) fn gaussian_box(t: f32, a: f32, sigma: f32) -> f32 {
    let s = sigma * std::f32::consts::SQRT_2;
    let raw = 0.5 * (erf_approx((t - a) / s) - erf_approx((t - (1.0 - a)) / s));
    let edge = (t.min(1.0 - t) / 0.08).clamp(0.0, 1.0);
    let smooth_edge = edge * edge * (3.0 - 2.0 * edge);
    (raw * smooth_edge).max(0.0)
}

pub(super) const SPOILER_WEIGHT_LEVELS: [f32; 5] = [0.68, 0.76, 0.84, 0.92, 1.00];

pub(super) fn is_spoiler_space(ch: char) -> bool {
    ch == ' ' || ch == '\u{3000}' || ch.is_whitespace()
}

/// Deterministic per-word visual density weight in `[0.68, 1.00]` (matches Android `SpoilerBlur.wordWeight`).
pub(super) fn spoiler_word_weight_chars(chars: impl IntoIterator<Item = char>) -> f32 {
    let mut h = 0u32;
    let mut dense = 0usize;
    for ch in chars {
        h = h.wrapping_mul(31).wrapping_add(ch as u32);
        if ch.is_alphanumeric() {
            dense += 1;
        }
    }
    let len_bias = (dense.min(7) as f32 / 7.0) * 0.14;
    let jitter = ((h % 11) as f32 / 10.0) * 0.18;
    (0.68 + len_bias + jitter).min(1.0)
}

pub(super) fn spoiler_weight_bucket_chars(chars: impl IntoIterator<Item = char>) -> u8 {
    let w = spoiler_word_weight_chars(chars);
    let t = ((w - 0.68) / 0.32).clamp(0.0, 1.0);
    (t * (SPOILER_WEIGHT_LEVELS.len() - 1) as f32).round() as u8
}

/// Cached Gaussian-feathered blur cloud (`RenderImage` in BGRA byte order) tinted to the
/// active reader theme's muted ink colour. Horizontal clouds are 64×32 (tighter vertical
/// taper, wider horizontal core); vertical clouds are transposed 32×64.
pub(super) fn spoiler_blur_image(
    rgb: u32,
    dark: bool,
    vertical: bool,
    bucket: u8,
) -> Arc<gpui::RenderImage> {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};

    let bucket = bucket.min((SPOILER_WEIGHT_LEVELS.len() - 1) as u8);
    type BlurMap = HashMap<(u32, bool, bool, u8), Arc<gpui::RenderImage>>;
    static CACHE: OnceLock<Mutex<BlurMap>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(g) = cache.lock()
        && let Some(hit) = g.get(&(rgb, dark, vertical, bucket))
    {
        return hit.clone();
    }

    let (w, h) = if vertical {
        (32usize, 64usize)
    } else {
        (64usize, 32usize)
    };
    let (ax, sx, ay, sy) = if vertical {
        (0.30, 0.145, 0.24, 0.11)
    } else {
        (0.24, 0.11, 0.30, 0.145)
    };
    let mut vals = vec![0.0f32; w * h];
    let mut peak = 0.0f32;
    for y in 0..h {
        let v = (y as f32 + 0.5) / h as f32;
        let gy = gaussian_box(v, ay, sy);
        for x in 0..w {
            let u = (x as f32 + 0.5) / w as f32;
            let gx = gaussian_box(u, ax, sx);
            let val = gx * gy;
            vals[y * w + x] = val;
            peak = peak.max(val);
        }
    }
    let scale = if peak > 0.0 { 1.0 / peak } else { 1.0 };
    let base_alpha = if dark { 0.44 } else { 0.38 };
    let max_alpha = (base_alpha * SPOILER_WEIGHT_LEVELS[bucket as usize]).clamp(0.12, 0.72);
    let r = ((rgb >> 16) & 0xff) as u8;
    let g = ((rgb >> 8) & 0xff) as u8;
    let b = (rgb & 0xff) as u8;

    let mut rgba = image::RgbaImage::new(w as u32, h as u32);
    for y in 0..h {
        for x in 0..w {
            let a = (vals[y * w + x] * scale * max_alpha * 255.0)
                .round()
                .clamp(0.0, 255.0) as u8;
            // GPUI RenderImage expects BGRA byte order
            rgba.put_pixel(x as u32, y as u32, image::Rgba([b, g, r, a]));
        }
    }
    let render_img = Arc::new(gpui::RenderImage::new(vec![image::Frame::new(rgba)]));
    if let Ok(mut guard) = cache.lock() {
        guard.insert((rgb, dark, vertical, bucket), render_img.clone());
    }
    render_img
}

#[derive(Clone, Copy, Debug)]
pub(super) struct SpoilerBlob {
    pub(super) rect: Bounds<Pixels>,
    pub(super) bucket: u8,
}

/// Compute exact word-aligned Gaussian cloud rectangles for one horizontal wrapped visual line,
/// using the shaped line's actual glyph X positions so the blurred silhouette matches the
/// revealed text's exact words, ascenders, descenders, and line lengths.
pub(super) fn spoiler_horizontal_blobs(
    line_text: &str,
    mut x_at: impl FnMut(usize) -> f32,
    origin_x: f32,
    max_x: f32,
    baseline_y: f32,
    font_size: f32,
) -> Vec<SpoilerBlob> {
    let mut out = Vec::new();
    let len = line_text.len();
    if len == 0 || font_size <= 0.5 {
        return out;
    }
    let pad_x = font_size * 0.45;
    let pad_y = font_size * 0.42;
    let mut i = 0usize;
    while i < len {
        while i < len {
            let ch = line_text[i..].chars().next().unwrap();
            if !is_spoiler_space(ch) {
                break;
            }
            i += ch.len_utf8();
        }
        if i >= len {
            break;
        }
        let word_start = i;
        while i < len {
            let ch = line_text[i..].chars().next().unwrap();
            if is_spoiler_space(ch) {
                break;
            }
            i += ch.len_utf8();
        }
        let word_end = i;

        let mut s = word_start;
        while s < word_end {
            let first_ch = line_text[s..].chars().next().unwrap();
            let mut e = s + first_ch.len_utf8();
            let xs = x_at(s);
            while e < word_end && (x_at(e) - xs) < font_size * 1.9 {
                let next_ch = line_text[e..].chars().next().unwrap();
                e += next_ch.len_utf8();
            }
            if e < word_end {
                let tail_ch = line_text[e..].chars().next().unwrap();
                if e + tail_ch.len_utf8() >= word_end {
                    e = word_end;
                }
            }
            let x0 = origin_x + xs;
            let x1 = (origin_x + x_at(e)).min(max_x);
            if x1 > x0 {
                let chunk = &line_text[s..e];
                let mut has_tall = false;
                let mut has_desc = false;
                for ch in chunk.chars() {
                    if !has_tall
                        && (ch.is_uppercase()
                            || matches!(ch, 'b' | 'd' | 'f' | 'h' | 'k' | 'l' | 't'))
                    {
                        has_tall = true;
                    }
                    if !has_desc && matches!(ch, 'g' | 'j' | 'p' | 'q' | 'y') {
                        has_desc = true;
                    }
                    if has_tall && has_desc {
                        break;
                    }
                }
                let y0 = baseline_y - font_size * if has_tall { 0.68 } else { 0.54 };
                let y1 = baseline_y + font_size * if has_desc { 0.14 } else { 0.02 };
                out.push(SpoilerBlob {
                    rect: Bounds::new(
                        point(px(x0 - pad_x), px(y0 - pad_y)),
                        size(px((x1 - x0) + pad_x * 2.0), px((y1 - y0) + pad_y * 2.0)),
                    ),
                    bucket: spoiler_weight_bucket_chars(chunk.chars()),
                });
            }
            s = e;
        }
    }
    out
}

/// Compute exact word-aligned vertical Gaussian cloud rectangles for unrevealed spoiler runs
/// inside a single vertical column.
#[allow(clippy::too_many_arguments)]
pub(super) fn spoiler_vertical_blobs(
    col: &[VCellBase],
    col_x: f32,
    top_edge: f32,
    cell_w: f32,
    cell_h: f32,
    row_step: f32,
    font_size: f32,
    revealed: &std::collections::HashSet<usize>,
) -> Vec<SpoilerBlob> {
    let mut out = Vec::new();
    if col.is_empty() || font_size <= 0.5 {
        return out;
    }
    let is_hidden = |c: &VCellBase| c.spoiler && !revealed.contains(&c.para_idx);
    let center_x = col_x + cell_w * 0.5;
    let vertical_half = font_size * 0.30;
    let pad_x = font_size * 0.42;
    let pad_y = font_size * 0.45;
    let n = col.len();
    let mut i = 0usize;
    while i < n {
        while i < n && (!is_hidden(&col[i]) || is_spoiler_space(col[i].ch)) {
            i += 1;
        }
        if i >= n {
            break;
        }
        let para_idx = col[i].para_idx;
        let word_start = i;
        while i < n
            && col[i].para_idx == para_idx
            && is_hidden(&col[i])
            && !is_spoiler_space(col[i].ch)
        {
            i += 1;
        }
        let word_end = i;

        let mut s = word_start;
        while s < word_end {
            let y0 = top_edge + col[s].pos * row_step;
            let mut e = s + 1;
            while e < word_end {
                let prev_bottom =
                    top_edge + col[e - 1].pos * row_step + col[e - 1].box_h(row_step, cell_h);
                if prev_bottom - y0 >= font_size * 1.9 {
                    break;
                }
                e += 1;
            }
            if e + 1 == word_end {
                e = word_end;
            }
            let y1 = top_edge + col[e - 1].pos * row_step + col[e - 1].box_h(row_step, cell_h);
            if y1 > y0 {
                out.push(SpoilerBlob {
                    rect: Bounds::new(
                        point(px(center_x - vertical_half - pad_x), px(y0 - pad_y)),
                        size(
                            px((vertical_half + pad_x) * 2.0),
                            px((y1 - y0) + pad_y * 2.0),
                        ),
                    ),
                    bucket: spoiler_weight_bucket_chars(col[s..e].iter().map(|c| c.ch)),
                });
            }
            s = e;
        }
    }
    out
}

/// Custom GPUI element for spoiler translation paragraphs (e.g. DuChinese English).
/// Shapes and wraps the actual text once so the hidden Gaussian blur silhouette occupies
/// the exact same height, line count, and word bounds as the revealed text (zero layout shift).
pub(super) struct SpoilerTranslationElement {
    pub(super) text: SharedString,
    pub(super) revealed: bool,
    pub(super) font_size: f32,
    pub(super) line_height: f32,
    pub(super) lang: Lang,
    pub(super) text_color: Hsla,
    pub(super) blur_rgb: u32,
    pub(super) dark: bool,
}

impl SpoilerTranslationElement {
    pub(super) fn shape_lines(
        text: &SharedString,
        font_size: f32,
        lang: Lang,
        color: Hsla,
        wrap_width: Pixels,
        window: &mut Window,
    ) -> Vec<gpui::WrappedLine> {
        if text.is_empty() {
            return Vec::new();
        }
        let mut f = font(SharedString::from(FONT_UI));
        f.fallbacks = Some(crate::icons::cjk_fallbacks(lang));
        let run = gpui::TextRun {
            len: text.len(),
            font: f,
            color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        window
            .text_system()
            .shape_text(text.clone(), px(font_size), &[run], Some(wrap_width), None)
            .map(|sv| sv.into_vec())
            .unwrap_or_default()
    }
}

impl IntoElement for SpoilerTranslationElement {
    type Element = Self;
    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for SpoilerTranslationElement {
    type RequestLayoutState = ();
    type PrepaintState = Vec<gpui::WrappedLine>;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        _cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let text = self.text.clone();
        let font_size = self.font_size;
        let line_height = self.line_height;
        let lang = self.lang;
        let color = self.text_color;
        let mut style = Style::default();
        style.size.width = gpui::relative(1.0).into();
        let layout_id =
            window.request_measured_layout(style, move |known, available, window, _| {
                let wrap_w = match known.width {
                    Some(w) => w,
                    None => match available.width {
                        AvailableSpace::Definite(w) => w,
                        AvailableSpace::MinContent => px(120.0),
                        AvailableSpace::MaxContent => px(640.0),
                    },
                }
                .max(px(40.0));
                let lh = px(line_height);
                let lines = Self::shape_lines(&text, font_size, lang, color, wrap_w, window);
                let total_h = lines
                    .iter()
                    .fold(px(0.0), |acc, wl| acc + wl.size(lh).height)
                    .max(lh);
                size(wrap_w, total_h)
            });
        (layout_id, ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _req: &mut Self::RequestLayoutState,
        window: &mut Window,
        _cx: &mut App,
    ) -> Self::PrepaintState {
        Self::shape_lines(
            &self.text,
            self.font_size,
            self.lang,
            self.text_color,
            bounds.size.width.max(px(40.0)),
            window,
        )
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _req: &mut Self::RequestLayoutState,
        lines: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let lh = px(self.line_height);
        let mut y = bounds.origin.y;
        for wl in lines.iter() {
            if self.revealed {
                let _ = wl.paint(
                    point(bounds.origin.x, y),
                    lh,
                    gpui::TextAlign::Left,
                    Some(bounds),
                    window,
                    cx,
                );
            } else {
                let padding_top =
                    (self.line_height - f32::from(wl.ascent()) - f32::from(wl.descent())) * 0.5;
                let baseline_offset = padding_top + f32::from(wl.ascent());
                let origin_x = f32::from(bounds.origin.x);
                let max_x = f32::from(bounds.right());
                let text = wl.text.as_ref();
                let wrap_count = wl.wrap_boundaries.len();
                for vi in 0..=wrap_count {
                    let (seg_start, seg_start_x) = if vi == 0 {
                        (0usize, 0.0f32)
                    } else {
                        let b = wl.wrap_boundaries[vi - 1];
                        let g = &wl.unwrapped_layout.runs[b.run_ix].glyphs[b.glyph_ix];
                        (g.index.min(text.len()), f32::from(g.position.x))
                    };
                    let seg_end = if vi < wrap_count {
                        let b = wl.wrap_boundaries[vi];
                        let g = &wl.unwrapped_layout.runs[b.run_ix].glyphs[b.glyph_ix];
                        g.index.clamp(seg_start, text.len())
                    } else {
                        text.len()
                    };
                    if seg_end <= seg_start
                        || !text.is_char_boundary(seg_start)
                        || !text.is_char_boundary(seg_end)
                    {
                        continue;
                    }
                    let line_baseline_y =
                        f32::from(y) + vi as f32 * self.line_height + baseline_offset;
                    for blob in spoiler_horizontal_blobs(
                        &text[seg_start..seg_end],
                        |local_idx| {
                            f32::from(wl.unwrapped_layout.x_for_index(seg_start + local_idx))
                                - seg_start_x
                        },
                        origin_x,
                        max_x,
                        line_baseline_y,
                        self.font_size,
                    ) {
                        let tex = spoiler_blur_image(self.blur_rgb, self.dark, false, blob.bucket);
                        let _ =
                            window.paint_image(blob.rect, gpui::Corners::default(), tex, 0, false);
                    }
                }
            }
            y += wl.size(lh).height;
        }
    }
}

/// Render a spoiler translation paragraph (e.g. DuChinese English translations):
/// blurred soft Gaussian clouds matching the exact shaped text geometry when hidden,
/// clean regular sans-serif when revealed, toggling cleanly on click with zero layout shift.
#[allow(clippy::too_many_arguments)]
pub(super) fn render_spoiler_translation(
    id: impl Into<ElementId>,
    text: &str,
    revealed: bool,
    trans_size: f32,
    lang: Lang,
    stop_prop: bool,
    ch_idx: usize,
    p_idx: usize,
    rth: &ReaderTheme,
    entity: Entity<YeduApp>,
) -> Stateful<Div> {
    let trans_lh = (trans_size * 1.52).round();
    let mut el = div()
        .id(id)
        .w_full()
        .py(px(2.0))
        .cursor(CursorStyle::PointingHand)
        .tooltip(tip(
            if revealed {
                "Click to hide translation"
            } else {
                "Click to reveal translation"
            },
            rth.dark,
        ))
        .on_click(move |_, _, cx| {
            entity.update(cx, |this, cx| {
                let key = (ch_idx, p_idx);
                if !this.reader_revealed_spoilers.remove(&key) {
                    this.reader_revealed_spoilers.insert(key);
                }
                cx.notify();
            });
        });

    if stop_prop {
        el = el
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_up(MouseButton::Left, |_, _, cx| cx.stop_propagation());
    }

    let body = SpoilerTranslationElement {
        text: SharedString::from(text.to_owned()),
        revealed,
        font_size: trans_size,
        line_height: trans_lh,
        lang,
        text_color: rth.subtle(),
        blur_rgb: rth.muted,
        dark: rth.dark,
    };

    if revealed {
        el.child(body)
    } else {
        el.child(
            div()
                .w_full()
                .opacity(0.92)
                .hover(|s| s.opacity(1.0))
                .child(body),
        )
    }
}

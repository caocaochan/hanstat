//! Custom GPU-painted charts and visualizations built on GPUI `canvas` + `PathBuilder`.
//!
//! Includes:
//! - Anti-aliased circular Today progress ring with rounded arc caps
//! - 5-level Catppuccin Reading Activity heatmap calendar
//! - Rounded vertical Bar / Column chart
//! - Smooth Coverage Curve with translucent area fill & 95%/98% threshold guides
//! - Difficulty Scatter Plot with translucent horizontal bands & haloed dots

use crate::components::{rich_tip, tip};
use crate::store::{fmt_duration, fmt_int};
use crate::theme::{YeduTheme, with_alpha};
use gpui::{
    Bounds, Context, CursorStyle, Div, FontWeight, Hsla, PathBuilder, Pixels, Point, SharedString,
    Window, canvas, div, fill, linear_color_stop, linear_gradient, point, prelude::*, px, relative,
    size,
};

/// Anti-aliased GPU circular progress ring (`diameter_px`) with centered content slot.
pub fn progress_ring(
    fraction: f32,
    diameter_px: f32,
    stroke_px: f32,
    arc_color: Hsla,
    track_color: Hsla,
    center: Div,
) -> Div {
    let frac = fraction.clamp(0.0, 1.0);
    div()
        .relative()
        .flex()
        .items_center()
        .justify_center()
        .w(px(diameter_px))
        .h(px(diameter_px))
        .child(
            canvas(
                move |bounds, _, _| bounds,
                move |bounds: Bounds<Pixels>, _, window: &mut Window, _| {
                    let cx: f32 = bounds.origin.x.into();
                    let cy: f32 = bounds.origin.y.into();
                    let w: f32 = bounds.size.width.into();
                    let h: f32 = bounds.size.height.into();
                    let center_x = cx + w * 0.5;
                    let center_y = cy + h * 0.5;
                    let radius = (w.min(h) - stroke_px) * 0.5;
                    if radius <= 1.0 {
                        return;
                    }

                    // Full circular track
                    let track = arc_path(center_x, center_y, radius, 0.0, 1.0, stroke_px, 64);
                    if let Some(p) = track {
                        window.paint_path(p, track_color);
                    }

                    // Active progress arc (starts at 12 o'clock)
                    if frac > 0.005 {
                        let segs = ((frac * 72.0).ceil() as usize).max(8);
                        if let Some(p) =
                            arc_path(center_x, center_y, radius, 0.0, frac, stroke_px, segs)
                        {
                            window.paint_path(p, arc_color);
                        }
                        // Soft rounded caps at start & end of arc
                        let cap_r = stroke_px * 0.5;
                        for angle in [
                            -std::f32::consts::FRAC_PI_2,
                            -std::f32::consts::FRAC_PI_2 + frac * std::f32::consts::TAU,
                        ] {
                            let cap_x = center_x + radius * angle.cos();
                            let cap_y = center_y + radius * angle.sin();
                            window.paint_quad(
                                fill(
                                    Bounds::new(
                                        point(px(cap_x - cap_r), px(cap_y - cap_r)),
                                        size(px(stroke_px), px(stroke_px)),
                                    ),
                                    arc_color,
                                )
                                .corner_radii(px(cap_r)),
                            );
                        }
                    }
                },
            )
            .absolute()
            .inset_0(),
        )
        .child(center)
}

fn arc_path(
    cx: f32,
    cy: f32,
    radius: f32,
    start_frac: f32,
    end_frac: f32,
    stroke_px: f32,
    steps: usize,
) -> Option<gpui::Path<Pixels>> {
    let mut b = PathBuilder::stroke(px(stroke_px));
    let a0 = -std::f32::consts::FRAC_PI_2 + start_frac * std::f32::consts::TAU;
    let a1 = -std::f32::consts::FRAC_PI_2 + end_frac * std::f32::consts::TAU;
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let a = a0 + (a1 - a0) * t;
        let pt = point(px(cx + radius * a.cos()), px(cy + radius * a.sin()));
        if i == 0 {
            b.move_to(pt);
        } else {
            b.line_to(pt);
        }
    }
    b.build().ok()
}

/// A single cell in the reading activity heatmap.
#[derive(Clone, Debug)]
pub struct HeatmapDay {
    pub level: u8,
    pub is_today: bool,
    pub day_num: i32,
    pub date_label: String,
    pub secs: f64,
    pub chars: u64,
    pub goal_met: bool,
    /// `(book_title, secs, chars)` read on this day, sorted longest first.
    pub books: Vec<(String, f64, u64)>,
}

/// Interactive GitHub-style reading activity calendar (`weeks` columns × 7 rows).
/// Hover any day to see the date, total reading time/chars, goal status, and every book read;
/// click any day to jump directly to that day in Library → Statistics → Reading Activity.
pub fn activity_heatmap_interactive(
    id_prefix: &'static str,
    days: &[HeatmapDay],
    cell_px: f32,
    gap_px: f32,
    th: &YeduTheme,
    cx: &mut Context<crate::app::YeduApp>,
) -> Div {
    let weeks = days.len().div_ceil(7);
    let mut grid = div().flex().items_start().gap(px(gap_px));

    for w in 0..weeks {
        let mut col = div().flex().flex_col().gap(px(gap_px));
        for d in 0..7 {
            let idx = w * 7 + d;
            if let Some(day) = days.get(idx) {
                let mut title = day.date_label.clone();
                if day.is_today {
                    title.push_str(" · Today");
                }
                if day.goal_met {
                    title.push_str(" · ✓ Goal met");
                }
                let mut lines = Vec::new();
                if day.secs >= 1.0 || day.chars > 0 {
                    lines.push(format!(
                        "{} · {} chars",
                        fmt_duration(day.secs),
                        fmt_int(day.chars)
                    ));
                    for (btitle, bsecs, bchars) in day.books.iter().take(6) {
                        lines.push(format!(
                            "• {btitle} — {} · {} chars",
                            fmt_duration(*bsecs),
                            fmt_int(*bchars)
                        ));
                    }
                    if day.books.len() > 6 {
                        lines.push(format!("… and {} more book(s)", day.books.len() - 6));
                    }
                } else {
                    lines.push("No reading recorded".to_owned());
                }
                let day_num = day.day_num;
                let border_hov = th.text;
                let mut cell = div()
                    .id((id_prefix, idx))
                    .w(px(cell_px))
                    .h(px(cell_px))
                    .rounded(px(3.0))
                    .bg(th.heatmap_cell(day.level))
                    .cursor(CursorStyle::PointingHand)
                    .hover(move |s| s.border_1().border_color(border_hov))
                    .tooltip(rich_tip(
                        title,
                        lines,
                        Some("Click to inspect this day in Reading Activity".to_owned()),
                        th.dark,
                    ))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.open_reading_day(day_num, cx);
                    }));
                if day.is_today {
                    cell = cell.border_1().border_color(th.lavender);
                }
                col = col.child(cell);
            } else {
                col = col.child(div().w(px(cell_px)).h(px(cell_px)));
            }
        }
        grid = grid.child(col);
    }

    // Legend row beneath calendar
    let mut legend = div()
        .flex()
        .items_center()
        .gap(px(4.0))
        .text_size(px(11.0))
        .text_color(th.muted)
        .child("Less");
    let level_tips = [
        "0 min read",
        "1–14 min read",
        "15–34 min read",
        "35–74 min read",
        "75+ min read",
    ];
    for (lv, ltip) in level_tips.iter().enumerate() {
        legend = legend.child(
            div()
                .id((id_prefix, 10_000 + lv))
                .w(px(10.0))
                .h(px(10.0))
                .rounded(px(2.5))
                .bg(th.heatmap_cell(lv as u8))
                .tooltip(tip(*ltip, th.dark)),
        );
    }
    legend = legend.child("More");

    div()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(grid)
        .child(div().flex().justify_end().child(legend))
}

/// Static GitHub-style reading activity calendar (for UI Gallery preview).
pub fn activity_heatmap(days: &[HeatmapDay], cell_px: f32, gap_px: f32, th: &YeduTheme) -> Div {
    let weeks = days.len().div_ceil(7);
    let mut grid = div().flex().items_start().gap(px(gap_px));

    for w in 0..weeks {
        let mut col = div().flex().flex_col().gap(px(gap_px));
        for d in 0..7 {
            let idx = w * 7 + d;
            if let Some(day) = days.get(idx) {
                let mut cell = div()
                    .w(px(cell_px))
                    .h(px(cell_px))
                    .rounded(px(3.0))
                    .bg(th.heatmap_cell(day.level));
                if day.is_today {
                    cell = cell.border_1().border_color(th.lavender);
                }
                col = col.child(cell);
            } else {
                col = col.child(div().w(px(cell_px)).h(px(cell_px)));
            }
        }
        grid = grid.child(col);
    }

    // Legend row beneath calendar
    let mut legend = div()
        .flex()
        .items_center()
        .gap(px(4.0))
        .text_size(px(11.0))
        .text_color(th.muted)
        .child("Less");
    for lv in 0..=4 {
        legend = legend.child(
            div()
                .w(px(10.0))
                .h(px(10.0))
                .rounded(px(2.5))
                .bg(th.heatmap_cell(lv)),
        );
    }
    legend = legend.child("More");

    div()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(grid)
        .child(div().flex().justify_end().child(legend))
}

/// Rounded bar/column item for [`bar_chart`] and [`bar_chart_interactive`].
#[derive(Clone, Debug)]
pub struct BarItem {
    pub label: SharedString,
    pub value: f32,
    pub color: Hsla,
    pub tooltip_title: Option<String>,
    pub tooltip_detail: Option<String>,
    pub book_id: Option<String>,
    /// Optional drill-down target `(ReadingUnit, anchor_day)` in Reading Activity.
    pub drill_day: Option<(crate::app::ReadingUnit, i32)>,
}

/// Clean rounded vertical column chart (static wrapper for gallery/previews).
pub fn bar_chart(items: &[BarItem], height_px: f32, th: &YeduTheme) -> Div {
    let max_val = items
        .iter()
        .map(|b| b.value)
        .fold(0.0_f32, f32::max)
        .max(1.0);

    let mut cols = div()
        .flex()
        .items_end()
        .gap(px(8.0))
        .w_full()
        .h(px(height_px))
        .pt(px(12.0));

    for item in items {
        let frac = (item.value / max_val).clamp(0.0, 1.0);
        let bar_h = (frac * (height_px - 36.0)).max(if item.value > 0.0 { 4.0 } else { 2.0 });
        let top_c = item.color;
        let bot_c = with_alpha(item.color, 0.55);

        cols = cols.child(
            div()
                .flex_1()
                .flex()
                .flex_col()
                .items_center()
                .justify_end()
                .h_full()
                .gap(px(6.0))
                .child(
                    div()
                        .w_full()
                        .max_w(px(34.0))
                        .h(px(bar_h))
                        .rounded_t(px(5.0))
                        .rounded_b(px(2.0))
                        .bg(linear_gradient(
                            180.0,
                            linear_color_stop(top_c, 0.0),
                            linear_color_stop(bot_c, 1.0),
                        )),
                )
                .child(
                    div()
                        .text_size(px(10.5))
                        .text_color(th.muted)
                        .child(item.label.clone()),
                ),
        );
    }

    cols
}

/// Interactive vertical column chart with instant hover tooltips and optional click-to-open-book.
pub fn bar_chart_interactive(
    chart_id: &'static str,
    items: &[BarItem],
    height_px: f32,
    hovered_idx: Option<usize>,
    th: &YeduTheme,
    cx: &mut Context<crate::app::YeduApp>,
) -> Div {
    let max_val = items
        .iter()
        .map(|b| b.value)
        .fold(0.0_f32, f32::max)
        .max(1.0);

    let mut cols = div()
        .flex()
        .items_end()
        .gap(px(6.0))
        .w_full()
        .h(px(height_px))
        .pt(px(16.0));

    for (idx, item) in items.iter().enumerate() {
        let frac = (item.value / max_val).clamp(0.0, 1.0);
        let bar_h = (frac * (height_px - 42.0)).max(if item.value > 0.0 { 5.0 } else { 2.0 });
        let is_hov = hovered_idx == Some(idx);
        let top_c = item.color;
        let bot_c = with_alpha(item.color, if is_hov { 0.85 } else { 0.55 });
        let clickable = item.book_id.is_some() || item.drill_day.is_some();
        let bid_click = item.book_id.clone();
        let drill_click = item.drill_day;

        let mut col = div()
            .id((chart_id, idx))
            .flex_1()
            .flex()
            .flex_col()
            .items_center()
            .justify_end()
            .h_full()
            .gap(px(6.0))
            .cursor(if clickable {
                CursorStyle::PointingHand
            } else {
                CursorStyle::Arrow
            })
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                let target = if *hovered {
                    Some((chart_id, idx))
                } else if this.chart_hovered_bar == Some((chart_id, idx)) {
                    None
                } else {
                    return;
                };
                if this.chart_hovered_bar != target {
                    this.chart_hovered_bar = target;
                    cx.notify();
                }
            }));

        if let Some(title) = &item.tooltip_title {
            let mut lines = Vec::new();
            if let Some(d) = &item.tooltip_detail {
                lines.push(d.clone());
            }
            let hint = if item.book_id.is_some() {
                Some("Click bar to open book analysis".to_owned())
            } else if item.drill_day.is_some() {
                Some("Click bar to zoom into this period".to_owned())
            } else {
                None
            };
            col = col.tooltip(rich_tip(title.clone(), lines, hint, th.dark));
        }

        if let Some(bid) = bid_click {
            col = col.on_click(cx.listener(move |this, _, _, cx| {
                this.open_book_in_analysis(&bid, cx);
            }));
        } else if let Some((unit, anchor)) = drill_click {
            col = col.on_click(cx.listener(move |this, _, _, cx| {
                this.reading_unit = unit;
                this.reading_anchor_day = Some(anchor);
                this.chart_hovered_bar = None;
                cx.notify();
            }));
        }

        let mut bar_el = div()
            .w_full()
            .max_w(px(34.0))
            .h(px(bar_h))
            .rounded_t(px(5.0))
            .rounded_b(px(2.0))
            .bg(linear_gradient(
                180.0,
                linear_color_stop(top_c, 0.0),
                linear_color_stop(bot_c, 1.0),
            ));
        if is_hov {
            bar_el = bar_el.border_1().border_color(th.text);
        }

        col = col.child(bar_el).child(
            div()
                .text_size(px(10.5))
                .font_weight(if is_hov {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::NORMAL
                })
                .text_color(if is_hov { th.text } else { th.muted })
                .child(item.label.clone()),
        );
        cols = cols.child(col);
    }

    let mut wrapper = div().relative().w_full().child(cols);
    let _ = &mut wrapper;

    wrapper
}

/// GPU-painted smooth coverage curve (`points` in normalized `(0..1, 0..1)` coordinates)
/// with translucent area fill and 95% / 98% guide hairlines.
pub fn coverage_curve(
    points: Vec<(f32, f32)>,
    height_px: f32,
    line_color: Hsla,
    th: &YeduTheme,
) -> Div {
    let grid_c = with_alpha(th.surface1, 0.55);
    let target95 = with_alpha(th.teal, 0.48);
    let target98 = with_alpha(th.green, 0.48);
    let fill_c = with_alpha(line_color, if th.dark { 0.18 } else { 0.14 });

    div()
        .relative()
        .w_full()
        .h(px(height_px))
        .child(
            canvas(
                move |bounds, _, _| bounds,
                move |bounds: Bounds<Pixels>, _, window: &mut Window, _| {
                    let ox: f32 = bounds.origin.x.into();
                    let oy: f32 = bounds.origin.y.into();
                    let w: f32 = bounds.size.width.into();
                    let h: f32 = bounds.size.height.into();
                    let pad_l = 36.0;
                    let pad_r = 12.0;
                    let pad_t = 12.0;
                    let pad_b = 22.0;
                    let pw = (w - pad_l - pad_r).max(10.0);
                    let ph = (h - pad_t - pad_b).max(10.0);

                    // Horizontal reference lines (50%, 80%, 95%, 98%)
                    for (pct, col) in [
                        (0.50_f32, grid_c),
                        (0.80_f32, grid_c),
                        (0.95_f32, target95),
                        (0.98_f32, target98),
                    ] {
                        let y = oy + pad_t + ph * (1.0 - pct);
                        window.paint_quad(fill(
                            Bounds::new(point(px(ox + pad_l), px(y)), size(px(pw), px(1.0))),
                            col,
                        ));
                    }

                    if points.len() < 2 {
                        return;
                    }

                    let screen_pts: Vec<Point<Pixels>> = points
                        .iter()
                        .map(|&(nx, ny)| {
                            point(
                                px(ox + pad_l + nx.clamp(0.0, 1.0) * pw),
                                px(oy + pad_t + (1.0 - ny.clamp(0.0, 1.0)) * ph),
                            )
                        })
                        .collect();

                    // Translucent area under curve
                    let mut area = PathBuilder::fill();
                    let base_y = px(oy + pad_t + ph);
                    area.move_to(point(screen_pts[0].x, base_y));
                    for &pt in &screen_pts {
                        area.line_to(pt);
                    }
                    area.line_to(point(screen_pts[screen_pts.len() - 1].x, base_y));
                    area.close();
                    if let Ok(path) = area.build() {
                        window.paint_path(path, fill_c);
                    }

                    // Crisp curve stroke
                    let mut stroke = PathBuilder::stroke(px(2.4));
                    for (i, &pt) in screen_pts.iter().enumerate() {
                        if i == 0 {
                            stroke.move_to(pt);
                        } else {
                            stroke.line_to(pt);
                        }
                    }
                    if let Ok(path) = stroke.build() {
                        window.paint_path(path, line_color);
                    }
                },
            )
            .size_full(),
        )
        .child(
            div()
                .absolute()
                .top(px(8.0))
                .left(px(4.0))
                .text_size(px(10.0))
                .text_color(th.muted)
                .child("100%"),
        )
        .child(
            div()
                .absolute()
                .bottom(px(22.0))
                .left(px(8.0))
                .text_size(px(10.0))
                .text_color(th.muted)
                .child("0%"),
        )
        .child(
            div()
                .id("cov-legend-tip")
                .absolute()
                .top(px(12.0))
                .right(px(14.0))
                .flex()
                .gap(px(10.0))
                .text_size(px(10.5))
                .font_weight(FontWeight::MEDIUM)
                .tooltip(rich_tip(
                    "Reading comprehension thresholds",
                    vec![
                        "98% (Easy): ~1 unknown word every 50 words — effortless flow".to_owned(),
                        "95% (Moderate / Comfort): ~1 unknown word per sentence — ideal extensive reading".to_owned(),
                    ],
                    None,
                    th.dark,
                ))
                .child(div().text_color(th.green_ink).child("— 98% Easy"))
                .child(div().text_color(th.teal_ink).child("— 95% Comfort")),
        )
}

/// Scatter plot dot (`x` normalized length `0..1`, `y` coverage `0..100`).
#[derive(Clone, Debug)]
pub struct ScatterDot {
    pub x: f32,
    pub y_pct: f32,
    pub color: Hsla,
    pub label: String,
    pub detail: String,
    pub book_id: Option<String>,
}

/// Interactive GPU scatter plot with translucent difficulty bands, hoverable/clickable book dots,
/// and instant Catppuccin tooltip card.
pub fn scatter_plot_interactive(
    dots: &[ScatterDot],
    height_px: f32,
    hovered_idx: Option<usize>,
    th: &YeduTheme,
    cx: &mut Context<crate::app::YeduApp>,
) -> Div {
    let bands = [
        (98.0_f32, 100.0_f32, with_alpha(th.green, 0.09)),
        (95.0, 98.0, with_alpha(th.teal, 0.08)),
        (90.0, 95.0, with_alpha(th.blue, 0.07)),
        (80.0, 90.0, with_alpha(th.peach, 0.07)),
        (60.0, 80.0, with_alpha(th.red, 0.06)),
    ];
    let grid = with_alpha(th.surface1, 0.45);
    let pad_l = 32.0_f32;
    let pad_r = 10.0_f32;
    let pad_t = 10.0_f32;
    let pad_b = 18.0_f32;

    let mut dot_layer = div()
        .absolute()
        .left(px(pad_l))
        .right(px(pad_r))
        .top(px(pad_t))
        .bottom(px(pad_b));

    for (idx, d) in dots.iter().enumerate() {
        let is_hov = hovered_idx == Some(idx);
        let nx = d.x.clamp(0.02, 0.98);
        let ny = 1.0 - ((d.y_pct.clamp(60.0, 100.0) - 60.0) / 40.0).clamp(0.0, 1.0);
        let r = if is_hov { 7.0 } else { 5.0 };
        let sz = r * 2.0;
        let clickable = d.book_id.is_some();
        let bid_click = d.book_id.clone();

        let mut hit = div()
            .id(("scatter-dot", idx))
            .absolute()
            .left(relative(nx))
            .top(relative(ny))
            .ml(px(-(r + 4.0)))
            .mt(px(-(r + 4.0)))
            .w(px(sz + 8.0))
            .h(px(sz + 8.0))
            .flex()
            .items_center()
            .justify_center()
            .cursor(if clickable {
                CursorStyle::PointingHand
            } else {
                CursorStyle::Arrow
            })
            .tooltip(rich_tip(
                d.label.clone(),
                vec![d.detail.clone()],
                if clickable {
                    Some("Click dot to open book analysis".to_owned())
                } else {
                    None
                },
                th.dark,
            ))
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                let target = if *hovered {
                    Some(idx)
                } else if this.chart_hovered_dot == Some(idx) {
                    None
                } else {
                    return;
                };
                if this.chart_hovered_dot != target {
                    this.chart_hovered_dot = target;
                    cx.notify();
                }
            }))
            .child(
                div()
                    .w(px(sz))
                    .h(px(sz))
                    .rounded_full()
                    .bg(d.color)
                    .border_2()
                    .border_color(if is_hov { th.text } else { th.card_bg }),
            );

        if let Some(bid) = bid_click {
            hit = hit.on_click(cx.listener(move |this, _, _, cx| {
                this.open_book_in_analysis(&bid, cx);
            }));
        }
        dot_layer = dot_layer.child(hit);
    }

    let mut root = div()
        .relative()
        .w_full()
        .h(px(height_px))
        .child(
            canvas(
                move |bounds, _, _| bounds,
                move |bounds: Bounds<Pixels>, _, window: &mut Window, _| {
                    let ox: f32 = bounds.origin.x.into();
                    let oy: f32 = bounds.origin.y.into();
                    let w: f32 = bounds.size.width.into();
                    let h: f32 = bounds.size.height.into();
                    let pw = (w - pad_l - pad_r).max(10.0);
                    let ph = (h - pad_t - pad_b).max(10.0);
                    let y_for = |pct: f32| {
                        let norm = ((pct.clamp(60.0, 100.0) - 60.0) / 40.0).clamp(0.0, 1.0);
                        oy + pad_t + (1.0 - norm) * ph
                    };

                    for (lo, hi, col) in bands {
                        let y_top = y_for(hi);
                        let y_bot = y_for(lo);
                        window.paint_quad(fill(
                            Bounds::new(
                                point(px(ox + pad_l), px(y_top)),
                                size(px(pw), px((y_bot - y_top).max(1.0))),
                            ),
                            col,
                        ));
                        window.paint_quad(fill(
                            Bounds::new(point(px(ox + pad_l), px(y_bot)), size(px(pw), px(1.0))),
                            grid,
                        ));
                    }
                },
            )
            .size_full(),
        )
        .child(dot_layer)
        .child(
            div()
                .absolute()
                .top(px(8.0))
                .left(px(4.0))
                .text_size(px(10.0))
                .text_color(th.muted)
                .child("100%"),
        )
        .child(
            div()
                .absolute()
                .bottom(px(16.0))
                .left(px(6.0))
                .text_size(px(10.0))
                .text_color(th.muted)
                .child("60%"),
        );

    let _ = &mut root;
    root
}

/// Static GPU scatter plot (used by UI Gallery preview).
pub fn scatter_plot(dots: Vec<ScatterDot>, height_px: f32, th: &YeduTheme) -> Div {
    let bands = [
        (98.0_f32, 100.0_f32, with_alpha(th.green, 0.09)),
        (95.0, 98.0, with_alpha(th.teal, 0.08)),
        (90.0, 95.0, with_alpha(th.blue, 0.07)),
        (80.0, 90.0, with_alpha(th.peach, 0.07)),
        (60.0, 80.0, with_alpha(th.red, 0.06)),
    ];
    let halo = th.card_bg;
    let grid = with_alpha(th.surface1, 0.45);

    div()
        .relative()
        .w_full()
        .h(px(height_px))
        .child(
            canvas(
                move |bounds, _, _| bounds,
                move |bounds: Bounds<Pixels>, _, window: &mut Window, _| {
                    let ox: f32 = bounds.origin.x.into();
                    let oy: f32 = bounds.origin.y.into();
                    let w: f32 = bounds.size.width.into();
                    let h: f32 = bounds.size.height.into();
                    let pad_l = 32.0;
                    let pad_r = 10.0;
                    let pad_t = 10.0;
                    let pad_b = 18.0;
                    let pw = (w - pad_l - pad_r).max(10.0);
                    let ph = (h - pad_t - pad_b).max(10.0);
                    let y_for = |pct: f32| {
                        let norm = ((pct.clamp(60.0, 100.0) - 60.0) / 40.0).clamp(0.0, 1.0);
                        oy + pad_t + (1.0 - norm) * ph
                    };

                    for (lo, hi, col) in bands {
                        let y_top = y_for(hi);
                        let y_bot = y_for(lo);
                        window.paint_quad(fill(
                            Bounds::new(
                                point(px(ox + pad_l), px(y_top)),
                                size(px(pw), px((y_bot - y_top).max(1.0))),
                            ),
                            col,
                        ));
                        window.paint_quad(fill(
                            Bounds::new(point(px(ox + pad_l), px(y_bot)), size(px(pw), px(1.0))),
                            grid,
                        ));
                    }

                    for d in &dots {
                        let x = ox + pad_l + d.x.clamp(0.02, 0.98) * pw;
                        let y = y_for(d.y_pct);
                        // Outer halo so clustered dots remain legible
                        window.paint_quad(
                            fill(
                                Bounds::new(
                                    point(px(x - 6.0), px(y - 6.0)),
                                    size(px(12.0), px(12.0)),
                                ),
                                halo,
                            )
                            .corner_radii(px(6.0)),
                        );
                        window.paint_quad(
                            fill(
                                Bounds::new(
                                    point(px(x - 4.5), px(y - 4.5)),
                                    size(px(9.0), px(9.0)),
                                ),
                                d.color,
                            )
                            .corner_radii(px(4.5)),
                        );
                    }
                },
            )
            .size_full(),
        )
        .child(
            div()
                .absolute()
                .top(px(8.0))
                .left(px(4.0))
                .text_size(px(10.0))
                .text_color(th.muted)
                .child("100%"),
        )
        .child(
            div()
                .absolute()
                .bottom(px(18.0))
                .left(px(8.0))
                .text_size(px(10.0))
                .text_color(th.muted)
                .child("60%"),
        )
}

/// Horizontal stacked proportion bar with clean legend and hover tooltips on every segment
/// (used for Difficulty distribution and Anki status breakdowns).
pub fn stacked_bar(segments: &[(String, u64, Hsla)], th: &YeduTheme) -> Div {
    let total: u64 = segments.iter().map(|s| s.1).sum();
    let mut bar = div()
        .w_full()
        .h(px(12.0))
        .rounded_full()
        .overflow_hidden()
        .bg(with_alpha(th.surface0, 0.75))
        .flex()
        .gap(px(1.5));

    let seg_explain = |lbl: &str| -> &'static str {
        match lbl {
            "Easy" => "98%+ known — smooth effortless reading",
            "Moderate" => "95–98% known — ideal extensive reading comfort zone",
            "Challenging" => "90–95% known — frequent lookups but readable",
            "Hard" => "80–90% known — intensive reading / pre-study recommended",
            "Very hard" => "Under 80% known — heavy unknown vocabulary",
            "Mature" => "Anki cards with interval ≥ 21 days",
            "Young" => "Anki review cards with interval < 21 days",
            "Listed" => "Known from HSK/TOCFL levels, imported lists, manual words, or books read",
            "Learning" => "Anki cards currently in learning steps",
            "New" => "In your Anki deck but not yet studied",
            "Unknown" => "Not yet known or in Anki",
            _ => "",
        }
    };

    if total > 0 {
        for (si, (label, count, color)) in segments.iter().enumerate() {
            if *count == 0 {
                continue;
            }
            let frac = (*count as f32 / total as f32).max(0.012);
            let pct = (*count as f64 / total as f64) * 100.0;
            let mut lines = vec![format!("{} ({pct:.1}%)", fmt_int(*count))];
            let ex = seg_explain(label);
            if !ex.is_empty() {
                lines.push(ex.to_owned());
            }
            bar = bar.child(
                div()
                    .id(("sbar-seg", si))
                    .h_full()
                    .w(gpui::relative(frac))
                    .bg(*color)
                    .tooltip(rich_tip(label.clone(), lines, None, th.dark)),
            );
        }
    }

    let mut legend = div().flex().flex_wrap().gap(px(14.0));
    for (si, (label, count, color)) in segments.iter().enumerate() {
        if *count == 0 {
            continue;
        }
        let pct = if total > 0 {
            (*count as f64 / total as f64) * 100.0
        } else {
            0.0
        };
        let mut lines = vec![format!("{} ({pct:.1}%)", fmt_int(*count))];
        let ex = seg_explain(label);
        if !ex.is_empty() {
            lines.push(ex.to_owned());
        }
        legend = legend.child(
            div()
                .id(("sbar-leg", si))
                .flex()
                .items_center()
                .gap(px(6.0))
                .text_size(px(12.0))
                .tooltip(rich_tip(label.clone(), lines, None, th.dark))
                .child(div().w(px(9.0)).h(px(9.0)).rounded_full().bg(*color))
                .child(
                    div()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(th.text)
                        .child(label.clone()),
                )
                .child(
                    div()
                        .text_color(th.muted)
                        .child(format!("{} ({pct:.0}%)", fmt_int(*count))),
                ),
        );
    }

    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(bar)
        .child(legend)
}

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
        .text_size(gpui::rems(11.0 / 16.0))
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

/// Rounded bar/column item for [`bar_chart_interactive`].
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

    let label_reserve = (22.0 * th.ui_scale).round();
    let max_bar_h = (height_px - 16.0 - 6.0 - label_reserve).max(24.0);
    let mut cols = div()
        .flex()
        .items_end()
        .gap(px(6.0))
        .w_full()
        .h(px(height_px))
        .pt(px(16.0));

    for (idx, item) in items.iter().enumerate() {
        let frac = (item.value / max_val).clamp(0.0, 1.0);
        let bar_h = (frac * max_bar_h).max(if item.value > 0.0 { 5.0 } else { 2.0 });
        let is_hov = hovered_idx == Some(idx);
        let top_c = item.color;
        let bot_c = with_alpha(item.color, if is_hov { 0.85 } else { 0.55 });
        let clickable = item.book_id.is_some() || item.drill_day.is_some();
        let bid_click = item.book_id.clone();
        let drill_click = item.drill_day;

        let mut col = div()
            .id((chart_id, idx))
            .flex_1()
            .min_w_0()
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
                .w_full()
                .text_center()
                .truncate()
                .text_size(gpui::rems(10.5 / 16.0))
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

/// Compact axis formatter for unique-word counts (e.g. `0`, `420`, `1.6k`, `12.4k`).
fn fmt_axis_words(n: u64) -> String {
    if n == 0 {
        "0".to_owned()
    } else if n >= 10_000 {
        format!("{:.1}k", n as f64 / 1000.0)
    } else if n >= 1_000 {
        let k = n as f64 / 1000.0;
        if ((k * 10.0).round() as u64).is_multiple_of(10) {
            format!("{k:.0}k")
        } else {
            format!("{k:.1}k")
        }
    } else {
        n.to_string()
    }
}

/// Configuration for the interactive cumulative word coverage curve.
pub struct CoverageCurveProps {
    pub chart_id: &'static str,
    /// Normalized `(unique_words_fraction, cumulative_coverage_fraction)` points in `0..=1`.
    pub points: Vec<(f32, f32)>,
    pub total_unique_words: u64,
    pub words_for_95: Option<u64>,
    pub words_for_98: Option<u64>,
    pub scope_label: &'static str,
    pub height_px: f32,
    pub line_color: Hsla,
}

/// Interactive GPU-painted cumulative word coverage curve with full X/Y axis labels,
/// non-overlapping 95%/98% threshold legend & curve markers, live hover crosshair,
/// and rich tooltips showing exact word count and comprehension coverage.
pub fn coverage_curve(
    props: CoverageCurveProps,
    hovered_idx: Option<usize>,
    th: &YeduTheme,
    cx: &mut Context<crate::app::YeduApp>,
) -> Div {
    let CoverageCurveProps {
        chart_id,
        points,
        total_unique_words,
        words_for_95,
        words_for_98,
        scope_label,
        height_px,
        line_color,
    } = props;

    let grid_c = with_alpha(th.surface1, 0.55);
    let vgrid_c = with_alpha(th.surface1, 0.32);
    let target95 = with_alpha(th.teal, 0.50);
    let target98 = with_alpha(th.green, 0.50);
    let drop95 = with_alpha(th.teal, 0.34);
    let drop98 = with_alpha(th.green, 0.34);
    let cross_v = with_alpha(line_color, 0.65);
    let cross_h = with_alpha(line_color, 0.42);
    let fill_c = with_alpha(line_color, if th.dark { 0.18 } else { 0.14 });

    let total_f = total_unique_words.max(1) as f64;
    let x95 = words_for_95
        .filter(|&w| w > 0 && total_unique_words > 0)
        .map(|w| (w as f64 / total_f).clamp(0.0, 1.0) as f32);
    let x98 = words_for_98
        .filter(|&w| w > 0 && total_unique_words > 0)
        .map(|w| (w as f64 / total_f).clamp(0.0, 1.0) as f32);

    let pad_l = (42.0 * th.ui_scale).round();
    let pad_r = 14.0_f32;
    let pad_t = 10.0_f32;
    let pad_b = (36.0 * th.ui_scale).round();

    let active_pt = hovered_idx.and_then(|i| points.get(i).copied());
    let legend_98 = match words_for_98.filter(|&w| w > 0) {
        Some(w) => format!("— 98% Easy ({})", fmt_int(w)),
        None => "— 98% Easy".to_owned(),
    };
    let legend_95 = match words_for_95.filter(|&w| w > 0) {
        Some(w) => format!("— 95% Comfort ({})", fmt_int(w)),
        None => "— 95% Comfort".to_owned(),
    };

    // Header bar above the canvas: threshold legend on the left, live hover readout on the right.
    let top_bar = div()
        .w_full()
        .flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .child(
            div()
                .id((chart_id, 99_999usize))
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(12.0))
                .text_size(gpui::rems(11.0 / 16.0))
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
                .child(div().text_color(th.green_ink).child(legend_98))
                .child(div().text_color(th.teal_ink).child(legend_95)),
        )
        .child(if let Some((nx, ny)) = active_pt {
            let words = (nx.clamp(0.0, 1.0) as f64 * total_unique_words as f64).round() as u64;
            let cov_pct = (ny.clamp(0.0, 1.0) as f64 * 100.0).clamp(0.0, 100.0);
            div()
                .px(px(8.0))
                .py(px(2.0))
                .rounded(px(6.0))
                .bg(with_alpha(line_color, if th.dark { 0.20 } else { 0.13 }))
                .border_1()
                .border_color(with_alpha(line_color, 0.45))
                .text_size(gpui::rems(11.0 / 16.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(th.text)
                .child(format!("Top {} words · {cov_pct:.1}%", fmt_int(words)))
        } else {
            div()
                .text_size(gpui::rems(10.5 / 16.0))
                .text_color(th.muted)
                .child("Hover curve to inspect")
        });

    // Plot-area overlay: milestone dots, active hover halo/dot, and Voronoi hover slices.
    let mut overlay = div()
        .absolute()
        .left(px(pad_l))
        .right(px(pad_r))
        .top(px(pad_t))
        .bottom(px(pad_b));

    if let Some(mx) = x95 {
        overlay = overlay.child(
            div()
                .absolute()
                .left(relative(mx))
                .top(relative(1.0 - 0.95))
                .ml(px(-3.5))
                .mt(px(-3.5))
                .w(px(7.0))
                .h(px(7.0))
                .rounded_full()
                .bg(th.teal)
                .border_1()
                .border_color(th.card_bg),
        );
    }
    if let Some(mx) = x98 {
        overlay = overlay.child(
            div()
                .absolute()
                .left(relative(mx))
                .top(relative(1.0 - 0.98))
                .ml(px(-3.5))
                .mt(px(-3.5))
                .w(px(7.0))
                .h(px(7.0))
                .rounded_full()
                .bg(th.green)
                .border_1()
                .border_color(th.card_bg),
        );
    }

    if let Some((nx, ny)) = active_pt {
        let hx = nx.clamp(0.0, 1.0);
        let hy = 1.0 - ny.clamp(0.0, 1.0);
        overlay = overlay
            .child(
                div()
                    .absolute()
                    .left(relative(hx))
                    .top(relative(hy))
                    .ml(px(-9.0))
                    .mt(px(-9.0))
                    .w(px(18.0))
                    .h(px(18.0))
                    .rounded_full()
                    .bg(with_alpha(line_color, 0.24)),
            )
            .child(
                div()
                    .absolute()
                    .left(relative(hx))
                    .top(relative(hy))
                    .ml(px(-4.5))
                    .mt(px(-4.5))
                    .w(px(9.0))
                    .h(px(9.0))
                    .rounded_full()
                    .bg(line_color)
                    .border_2()
                    .border_color(th.card_bg),
            );
    }

    // Interactive Voronoi vertical slices across the curve so hovering anywhere snaps cleanly.
    let n_pts = points.len();
    if n_pts >= 2 {
        for i in 0..n_pts {
            let (nx, ny) = points[i];
            let left_frac = if i == 0 {
                0.0
            } else {
                ((points[i - 1].0 + nx) * 0.5).clamp(0.0, 1.0)
            };
            let right_frac = if i + 1 == n_pts {
                1.0
            } else {
                ((nx + points[i + 1].0) * 0.5).clamp(0.0, 1.0)
            };
            let width_frac = (right_frac - left_frac).max(0.005);

            let words = (nx.clamp(0.0, 1.0) as f64 * total_unique_words as f64).round() as u64;
            let cov_pct = (ny.clamp(0.0, 1.0) as f64 * 100.0).clamp(0.0, 100.0);
            let vocab_pct = (nx.clamp(0.0, 1.0) as f64 * 100.0).clamp(0.0, 100.0);
            let mut tip_lines = Vec::new();
            if total_unique_words > 0 {
                tip_lines.push(format!(
                    "{vocab_pct:.1}% of unique words in {scope_label} ({} / {})",
                    fmt_int(words),
                    fmt_int(total_unique_words)
                ));
            }
            if cov_pct >= 99.95 {
                tip_lines.push("Covers virtually all running words".to_owned());
            } else if cov_pct > 0.0 {
                let gap = (100.0 / (100.0 - cov_pct)).round().max(1.0) as u64;
                tip_lines.push(format!(
                    "~1 unknown word every {} running words",
                    fmt_int(gap)
                ));
            }

            overlay = overlay.child(
                div()
                    .id((chart_id, i))
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(relative(left_frac))
                    .w(relative(width_frac))
                    .cursor(CursorStyle::Crosshair)
                    .tooltip(rich_tip(
                        format!("Top {} words → {cov_pct:.1}% coverage", fmt_int(words)),
                        tip_lines,
                        None,
                        th.dark,
                    ))
                    .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                        let target = if *hovered {
                            Some((chart_id, i))
                        } else if this.chart_hovered_cov == Some((chart_id, i)) {
                            None
                        } else {
                            return;
                        };
                        if this.chart_hovered_cov != target {
                            this.chart_hovered_cov = target;
                            cx.notify();
                        }
                    })),
            );
        }
    }

    // Y-axis tick labels aligned to exact percentage lines inside the plot vertical span.
    let y_axis = div()
        .absolute()
        .left_0()
        .w(px((pad_l - 6.0).max(24.0)))
        .top(px(pad_t))
        .bottom(px(pad_b))
        .children(
            [(1.0_f32, "100%"), (0.80, "80%"), (0.50, "50%"), (0.0, "0%")]
                .into_iter()
                .map(|(pct, lbl)| {
                    div()
                        .absolute()
                        .right_0()
                        .top(relative(1.0 - pct))
                        .mt(px(-6.0 * th.ui_scale))
                        .text_size(gpui::rems(10.0 / 16.0))
                        .text_color(th.muted)
                        .child(lbl)
                }),
        );

    // X-axis tick labels (0, 25%, 50%, 75%, 100% of unique words) + axis caption below.
    let x_ticks = if total_unique_words > 0 {
        let t25 = fmt_axis_words((total_unique_words as f64 * 0.25).round() as u64);
        let t50 = fmt_axis_words((total_unique_words as f64 * 0.50).round() as u64);
        let t75 = fmt_axis_words((total_unique_words as f64 * 0.75).round() as u64);
        let t100 = fmt_axis_words(total_unique_words);
        div()
            .absolute()
            .left(px(pad_l))
            .right(px(pad_r))
            .bottom(px((15.0 * th.ui_scale).round()))
            .flex()
            .items_center()
            .justify_between()
            .text_size(gpui::rems(10.0 / 16.0))
            .text_color(th.muted)
            .child("0")
            .child(t25)
            .child(t50)
            .child(t75)
            .child(t100)
    } else {
        div()
    };

    let x_caption = div()
        .absolute()
        .left(px(pad_l))
        .right(px(pad_r))
        .bottom_0()
        .flex()
        .justify_center()
        .text_size(gpui::rems(10.0 / 16.0))
        .text_color(th.muted)
        .child(if total_unique_words > 0 {
            format!(
                "Unique words ranked by frequency ({} total)",
                fmt_int(total_unique_words)
            )
        } else {
            "Unique words ranked by frequency".to_owned()
        });

    let points_canvas = points;
    let plot_box = div()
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
                    let base_y = oy + pad_t + ph;

                    // Vertical quarter gridlines (25%, 50%, 75%)
                    for frac in [0.25_f32, 0.50, 0.75] {
                        let x = ox + pad_l + frac * pw;
                        window.paint_quad(fill(
                            Bounds::new(point(px(x), px(oy + pad_t)), size(px(1.0), px(ph))),
                            vgrid_c,
                        ));
                    }

                    // Horizontal reference lines (0%, 50%, 80%, 95%, 98%, 100%)
                    for (pct, col) in [
                        (0.0_f32, grid_c),
                        (0.50, grid_c),
                        (0.80, grid_c),
                        (0.95, target95),
                        (0.98, target98),
                        (1.00, vgrid_c),
                    ] {
                        let y = oy + pad_t + ph * (1.0 - pct);
                        window.paint_quad(fill(
                            Bounds::new(point(px(ox + pad_l), px(y)), size(px(pw), px(1.0))),
                            col,
                        ));
                    }

                    // Vertical drop lines from 95% & 98% intersections to X-axis
                    if let Some(mx) = x95 {
                        let x = ox + pad_l + mx * pw;
                        let y = oy + pad_t + ph * (1.0 - 0.95);
                        window.paint_quad(fill(
                            Bounds::new(
                                point(px(x), px(y)),
                                size(px(1.0), px((base_y - y).max(1.0))),
                            ),
                            drop95,
                        ));
                    }
                    if let Some(mx) = x98 {
                        let x = ox + pad_l + mx * pw;
                        let y = oy + pad_t + ph * (1.0 - 0.98);
                        window.paint_quad(fill(
                            Bounds::new(
                                point(px(x), px(y)),
                                size(px(1.0), px((base_y - y).max(1.0))),
                            ),
                            drop98,
                        ));
                    }

                    if points_canvas.len() < 2 {
                        return;
                    }

                    let screen_pts: Vec<Point<Pixels>> = points_canvas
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
                    area.move_to(point(screen_pts[0].x, px(base_y)));
                    for &pt in &screen_pts {
                        area.line_to(pt);
                    }
                    area.line_to(point(screen_pts[screen_pts.len() - 1].x, px(base_y)));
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

                    // Active hover crosshair + horizontal guide to Y-axis
                    if let Some(hi) = hovered_idx
                        && let Some(&pt) = screen_pts.get(hi)
                    {
                        let hx: f32 = pt.x.into();
                        let hy: f32 = pt.y.into();
                        window.paint_quad(fill(
                            Bounds::new(point(px(hx - 0.5), px(oy + pad_t)), size(px(1.2), px(ph))),
                            cross_v,
                        ));
                        window.paint_quad(fill(
                            Bounds::new(
                                point(px(ox + pad_l), px(hy - 0.5)),
                                size(px((hx - (ox + pad_l)).max(0.0)), px(1.0)),
                            ),
                            cross_h,
                        ));
                    }
                },
            )
            .size_full(),
        )
        .child(y_axis)
        .child(x_ticks)
        .child(x_caption)
        .child(overlay);

    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(top_bar)
        .child(plot_box)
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
    let pad_l = (36.0 * th.ui_scale).round();
    let pad_r = 10.0_f32;
    let pad_t = 10.0_f32;
    let pad_b = (18.0 * th.ui_scale).round();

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
                .text_size(gpui::rems(10.0 / 16.0))
                .text_color(th.muted)
                .child("100%"),
        )
        .child(
            div()
                .absolute()
                .bottom(px((pad_b - 2.0).max(4.0)))
                .left(px(6.0))
                .text_size(gpui::rems(10.0 / 16.0))
                .text_color(th.muted)
                .child("60%"),
        );

    let _ = &mut root;
    root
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
            "Listed" => {
                "Known from HSK/TOCFL/NIKL/JLPT levels, imported lists, manual words, or books read"
            }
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
                .text_size(gpui::rems(12.0 / 16.0))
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

/// One book entry annotated on the "Characters read over time" graph.
#[derive(Clone, Debug)]
pub struct RunningTotalBook {
    pub id: String,
    pub title: String,
    pub label: String,
    pub half_day: i32,
    pub start_day: i32,
    pub end_day: i32,
    pub chars_in_period: u64,
    pub hover_lines: Vec<String>,
    pub clickable: bool,
}

/// Complete data for the cumulative "Characters read over time" chart.
#[derive(Clone, Debug)]
pub struct RunningTotalData {
    pub first: i32,
    pub end: i32,
    pub steps: Vec<(i32, f64)>,
    pub total: u64,
    pub books: Vec<RunningTotalBook>,
}

/// Compact human-readable character count for Y-axis ticks (`950`, `1.2k`, `35k`, `1.4M`).
fn fmt_compact_count(v: f64) -> String {
    if v >= 999_500.0 {
        let m = v / 1_000_000.0;
        if m >= 10.0 {
            format!("{m:.0}M")
        } else {
            format!("{m:.1}M")
        }
    } else if v >= 999.5 {
        let k = v / 1_000.0;
        if k >= 10.0 {
            format!("{k:.0}k")
        } else {
            format!("{k:.1}k")
        }
    } else {
        format!("{:.0}", v.max(0.0))
    }
}

/// Compute clean, round Y-axis tick values up to `max_val`.
fn nice_y_ticks(max_val: f64) -> (f64, Vec<f64>) {
    if max_val <= 0.0 {
        return (1.0, vec![0.0, 1.0]);
    }
    let raw_step = max_val / 4.0;
    let mag = 10.0_f64.powf(raw_step.log10().floor());
    let norm = raw_step / mag;
    let step = if norm <= 1.0 {
        1.0 * mag
    } else if norm <= 2.0 {
        2.0 * mag
    } else if norm <= 2.5 {
        2.5 * mag
    } else if norm <= 5.0 {
        5.0 * mag
    } else {
        10.0 * mag
    };
    let top = (max_val / step).ceil() * step;
    let mut ticks = Vec::new();
    let mut v = 0.0;
    while v <= top + step * 0.01 {
        ticks.push(v);
        v += step;
    }
    (top.max(max_val), ticks)
}

/// Evaluate the cumulative stepped/ramped curve at fractional day `x`.
fn eval_cumulative(steps: &[(i32, f64)], x: f64) -> f64 {
    let mut acc = 0.0;
    for &(d, v) in steps {
        let df = d as f64;
        if x <= df {
            return acc;
        }
        if x < df + 1.0 {
            return acc + v * (x - df);
        }
        acc += v;
    }
    acc
}

/// Adaptive date tick labels along `first..end`.
fn running_x_ticks(first: i32, end: i32) -> Vec<(f32, String)> {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let span = (end - first).max(1);
    let mut ticks = Vec::new();

    if span <= 45 {
        let step = if span <= 10 {
            2
        } else if span <= 21 {
            3
        } else {
            7
        };
        let mut d = first;
        while d < end {
            let (_, m, dom) = hanstat::reading_stats::civil(d as i64);
            let lbl = format!("{dom} {}", MONTHS[(m - 1).clamp(0, 11) as usize]);
            ticks.push(((d - first) as f32 / span as f32, lbl));
            d += step;
        }
    } else {
        let (sy, sm, _) = hanstat::reading_stats::civil(first as i64);
        let (ey, em, _) = hanstat::reading_stats::civil((end - 1) as i64);
        let sy = sy as i32;
        let sm = sm as i32;
        let ey = ey as i32;
        let em = em as i32;
        let total_months = ((ey - sy) * 12 + (em - sm)).max(1);
        let month_step = if total_months <= 8 {
            1
        } else if total_months <= 18 {
            2
        } else if total_months <= 32 {
            3
        } else if total_months <= 60 {
            6
        } else {
            12
        };

        let mut y = sy;
        let mut m = sm;
        let mut prev_year = None;
        loop {
            let d = civil_to_day(y, m, 1);
            if d >= end {
                break;
            }
            if d >= first {
                let lbl = if month_step >= 12 {
                    format!("{y}")
                } else if prev_year != Some(y) || m == 1 {
                    format!("{} {y}", MONTHS[(m - 1).clamp(0, 11) as usize])
                } else {
                    MONTHS[(m - 1).clamp(0, 11) as usize].to_owned()
                };
                prev_year = Some(y);
                ticks.push(((d - first) as f32 / span as f32, lbl));
            }
            let total_m = (y * 12 + (m - 1)) + month_step;
            y = total_m.div_euclid(12);
            m = total_m.rem_euclid(12) + 1;
        }
    }

    if ticks.is_empty() {
        ticks.push((0.0, hanstat::reading_stats::date(first)));
    }
    ticks
}

fn civil_to_day(y: i32, m: i32, d: i32) -> i32 {
    let y = y as i64 - if m <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64;
    let mp = if m > 2 { m - 3 } else { m + 9 } as u64;
    let doy = (153 * mp + 2) / 5 + d as u64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    (era * 146_097 + doe as i64 - 719_468) as i32
}

/// Pack inclusive book spans into non-overlapping rows for the
/// bottom "Books" timeline strip (matching pre-GPUI `charts::span_rows`).
fn pack_span_rows(books: &[RunningTotalBook]) -> Vec<Vec<usize>> {
    let mut order: Vec<usize> = (0..books.len()).collect();
    order.sort_by_key(|&i| (books[i].start_day, books[i].end_day));
    let mut rows: Vec<Vec<usize>> = Vec::new();
    let mut row_ends: Vec<i32> = Vec::new();

    for idx in order {
        let s = books[idx].start_day;
        let e = books[idx].end_day;
        if let Some(r) = row_ends.iter().position(|&end| s > end) {
            rows[r].push(idx);
            row_ends[r] = e;
        } else {
            rows.push(vec![idx]);
            row_ends.push(e);
        }
    }
    rows
}

#[test]
fn shared_finish_day_requires_a_separate_timeline_row() {
    let book = |start_day, end_day| RunningTotalBook {
        start_day,
        end_day,
        id: String::new(),
        title: String::new(),
        label: String::new(),
        half_day: start_day,
        chars_in_period: 1,
        hover_lines: vec![],
        clickable: false,
    };
    assert_eq!(
        pack_span_rows(&[book(1, 3), book(3, 3), book(4, 5)]),
        vec![vec![0, 2], vec![1]]
    );
}

/// Full-width "Characters read over time" graph ported from pre-GPUI `charts::running_total`:
/// - Cumulative stepped/ramped mauve curve with translucent fill
/// - Nice Y-axis character ticks & adaptive X-axis date ticks
/// - Collision-avoidant `《Book》` callouts with leader lines & dots at each book's halfway day
/// - Packed bottom "Books" horizontal span timeline strip (all books with start/end dates)
/// - Bidirectional hover highlight (dot ↔ label ↔ timeline bar) & click-to-open-book
pub fn running_total_chart(
    data: RunningTotalData,
    hovered_book: Option<usize>,
    th: &YeduTheme,
    cx: &mut Context<crate::app::YeduApp>,
) -> Div {
    let s = th.ui_scale;
    let plot_h = (286.0 * s.max(1.0)).round();
    let pad_l = (54.0 * s).round();
    let pad_r = 16.0_f32;
    let pad_t = 16.0_f32;
    let pad_b = (26.0 * s).round();
    let inner_h = plot_h - pad_t - pad_b;

    let span = (data.end - data.first).max(1) as f64;
    let (y_top, y_ticks) = nice_y_ticks(data.total as f64);
    let x_ticks = running_x_ticks(data.first, data.end);
    let span_rows = pack_span_rows(&data.books);

    // Precompute each book's normalized dot position `(nx, ny)` on the curve.
    let dot_coords: Vec<(f32, f32)> = data
        .books
        .iter()
        .map(|b| {
            let x_day = (b.half_day as f64 + 0.5).clamp(data.first as f64, data.end as f64);
            let y_val = eval_cumulative(&data.steps, x_day);
            let nx = ((x_day - data.first as f64) / span).clamp(0.0, 1.0) as f32;
            let ny = (y_val / y_top.max(1.0)).clamp(0.0, 1.0) as f32;
            (nx, ny)
        })
        .collect();

    // Collision-avoidant callout placement (in normalized X + pixel Y relative to plot inner area).
    // Reference plot width = 880px for collision spacing; labels use relative X + clamped left.
    let ref_w = 880.0_f32;
    #[derive(Clone)]
    struct PlacedLabel {
        book_idx: usize,
        dot_nx: f32,
        dot_y: f32,
        lbl_x_frac: f32,
        lbl_y: f32,
        est_w: f32,
    }
    let mut placed: Vec<PlacedLabel> = Vec::new();
    let mut boxes: Vec<(f32, f32, f32, f32)> = Vec::new(); // (x0, y0, x1, y1) in ref space

    // Reserve dot vicinities so labels don't cover dots.
    let dot_pts_ref: Vec<(f32, f32)> = dot_coords
        .iter()
        .map(|&(nx, ny)| (nx * ref_w, (1.0 - ny) * inner_h))
        .collect();

    for (bi, book) in data.books.iter().enumerate() {
        if placed.len() >= 18 {
            break;
        }
        let (dot_nx, dot_ny) = dot_coords[bi];
        let dx = dot_nx * ref_w;
        let dy = (1.0 - dot_ny) * inner_h;

        let est_w: f32 = book
            .label
            .chars()
            .map(|c| if c.is_ascii() { 6.6 * s } else { 11.4 * s })
            .sum::<f32>()
            .clamp(36.0 * s, 175.0 * s)
            + 10.0 * s;
        let lbl_h = (18.0 * s).round();

        let mut chosen: Option<(f32, f32)> = None;
        let dirs = if bi % 2 == 0 {
            [-1.0_f32, 1.0_f32]
        } else {
            [1.0_f32, -1.0_f32]
        };
        'search: for dist in [22.0_f32, 38.0, 56.0, 76.0, 100.0, 128.0] {
            for &dir in &dirs {
                let cy = dy + dir * dist;
                let y0 = cy - lbl_h * 0.5;
                let y1 = cy + lbl_h * 0.5;
                if y0 < 2.0 || y1 > inner_h - 4.0 {
                    continue;
                }
                for slide in [0.5_f32, 0.15, 0.85] {
                    let x0 = (dx - est_w * slide).clamp(4.0, (ref_w - est_w - 4.0).max(4.0));
                    let x1 = x0 + est_w;
                    // Check overlap with existing label boxes
                    let hits_box = boxes.iter().any(|&(bx0, by0, bx1, by1)| {
                        x0 < bx1 + 6.0 && x1 + 6.0 > bx0 && y0 < by1 + 4.0 && y1 + 4.0 > by0
                    });
                    if hits_box {
                        continue;
                    }
                    // Check overlap with curve dots
                    let hits_dot = dot_pts_ref.iter().any(|&(px_d, py_d)| {
                        px_d >= x0 - 6.0 && px_d <= x1 + 6.0 && py_d >= y0 - 6.0 && py_d <= y1 + 6.0
                    });
                    if hits_dot {
                        continue;
                    }
                    chosen = Some((x0, y0));
                    boxes.push((x0, y0, x1, y1));
                    break 'search;
                }
            }
        }

        let max_x_frac = (1.0 - (est_w / ref_w)).clamp(0.65, 0.88);
        if let Some((x0, y0)) = chosen {
            placed.push(PlacedLabel {
                book_idx: bi,
                dot_nx,
                dot_y: dy,
                lbl_x_frac: (x0 / ref_w).clamp(0.0, max_x_frac),
                lbl_y: y0,
                est_w,
            });
        }
    }

    // Prepare canvas closure data
    let steps_cv = data.steps.clone();
    let first_cv = data.first;
    let end_cv = data.end;
    let y_ticks_cv = y_ticks.clone();
    let dot_coords_cv = dot_coords.clone();
    let leader_lines: Vec<(f32, f32, f32, f32, usize)> = placed
        .iter()
        .map(|pl| {
            let anchor_nx = (pl.lbl_x_frac + (pl.est_w * 0.5) / ref_w).clamp(0.0, 1.0);
            let anchor_y = if pl.lbl_y < pl.dot_y {
                pl.lbl_y + 16.0 * s
            } else {
                pl.lbl_y + 2.0 * s
            };
            (pl.dot_nx, pl.dot_y, anchor_nx, anchor_y, pl.book_idx)
        })
        .collect();

    let grid_c = with_alpha(th.surface1, 0.55);
    let fill_c = with_alpha(th.mauve, if th.dark { 0.14 } else { 0.11 });
    let line_c = th.mauve;
    let dot_c = th.mauve;
    let dot_hi = th.text;
    let leader_c = with_alpha(th.muted, 0.48);
    let leader_hi = with_alpha(th.mauve, 0.85);

    let plot_canvas = canvas(
        move |bounds, _, _| bounds,
        move |bounds: Bounds<Pixels>, _, window: &mut Window, _| {
            let ox: f32 = bounds.origin.x.into();
            let oy: f32 = bounds.origin.y.into();
            let pw: f32 = bounds.size.width.into();
            let ph: f32 = bounds.size.height.into();
            if pw <= 4.0 || ph <= 4.0 {
                return;
            }

            // Horizontal gridlines at nice Y ticks
            for &yt in &y_ticks_cv {
                let ny = (yt / y_top.max(1.0)).clamp(0.0, 1.0) as f32;
                let y = oy + (1.0 - ny) * ph;
                window.paint_quad(fill(
                    Bounds::new(point(px(ox), px(y)), size(px(pw), px(1.0))),
                    grid_c,
                ));
            }

            // Stepped/ramped cumulative curve points
            let mut curve_pts: Vec<Point<Pixels>> = Vec::with_capacity(steps_cv.len() * 2 + 2);
            let mut acc = 0.0_f64;
            let to_pt = |day_f: f64, val: f64| -> Point<Pixels> {
                let nx = ((day_f - first_cv as f64) / span).clamp(0.0, 1.0) as f32;
                let ny = (val / y_top.max(1.0)).clamp(0.0, 1.0) as f32;
                point(px(ox + nx * pw), px(oy + (1.0 - ny) * ph))
            };
            curve_pts.push(to_pt(first_cv as f64, 0.0));
            for &(d, v) in &steps_cv {
                let df = d as f64;
                curve_pts.push(to_pt(df, acc));
                acc += v;
                curve_pts.push(to_pt((df + 1.0).min(end_cv as f64), acc));
            }
            curve_pts.push(to_pt(end_cv as f64, acc));

            // Translucent fill beneath the curve
            if curve_pts.len() >= 2 {
                let base_y = px(oy + ph);
                let mut area = PathBuilder::fill();
                area.move_to(point(curve_pts[0].x, base_y));
                for &pt in &curve_pts {
                    area.line_to(pt);
                }
                area.line_to(point(curve_pts[curve_pts.len() - 1].x, base_y));
                area.close();
                if let Ok(path) = area.build() {
                    window.paint_path(path, fill_c);
                }

                // Crisp mauve stroke
                let mut stroke = PathBuilder::stroke(px(2.4));
                for (i, &pt) in curve_pts.iter().enumerate() {
                    if i == 0 {
                        stroke.move_to(pt);
                    } else {
                        stroke.line_to(pt);
                    }
                }
                if let Ok(path) = stroke.build() {
                    window.paint_path(path, line_c);
                }
            }

            // Leader lines from book dots to placed labels
            for &(dnx, dy, lnx, ly, bi) in &leader_lines {
                let is_hi = hovered_book == Some(bi);
                let mut pb = PathBuilder::stroke(px(if is_hi { 1.5 } else { 1.0 }));
                pb.move_to(point(px(ox + dnx * pw), px(oy + dy)));
                pb.line_to(point(px(ox + lnx * pw), px(oy + ly)));
                if let Ok(path) = pb.build() {
                    window.paint_path(path, if is_hi { leader_hi } else { leader_c });
                }
            }

            // Book dots along the curve (non-hovered first, hovered on top)
            for (bi, &(nx, ny)) in dot_coords_cv.iter().enumerate() {
                if hovered_book == Some(bi) {
                    continue;
                }
                let cx_d = ox + nx * pw;
                let cy_d = oy + (1.0 - ny) * ph;
                let r = 3.5_f32;
                window.paint_quad(
                    fill(
                        Bounds::new(
                            point(px(cx_d - r), px(cy_d - r)),
                            size(px(r * 2.0), px(r * 2.0)),
                        ),
                        dot_c,
                    )
                    .corner_radii(px(r)),
                );
            }
            if let Some(hi) = hovered_book
                && let Some(&(nx, ny)) = dot_coords_cv.get(hi)
            {
                let cx_d = ox + nx * pw;
                let cy_d = oy + (1.0 - ny) * ph;
                let ro = 6.5_f32;
                window.paint_quad(
                    fill(
                        Bounds::new(
                            point(px(cx_d - ro), px(cy_d - ro)),
                            size(px(ro * 2.0), px(ro * 2.0)),
                        ),
                        dot_hi,
                    )
                    .corner_radii(px(ro)),
                );
                let ri = 4.5_f32;
                window.paint_quad(
                    fill(
                        Bounds::new(
                            point(px(cx_d - ri), px(cy_d - ri)),
                            size(px(ri * 2.0), px(ri * 2.0)),
                        ),
                        dot_c,
                    )
                    .corner_radii(px(ri)),
                );
            }
        },
    )
    .size_full();

    // Inner plot area with interactive overlays (book callout labels + dot hover targets)
    let mut plot_inner = div().relative().w_full().h(px(inner_h)).child(plot_canvas);

    // Interactive invisible hit targets on every book dot (so even unlabelled dots show tooltips)
    for (bi, book) in data.books.iter().enumerate() {
        let (nx, ny) = dot_coords[bi];
        let bid = book.id.clone();
        let clickable = book.clickable;
        let tip_hint = clickable.then(|| "Click to open book overview".to_owned());
        plot_inner = plot_inner.child(
            div()
                .id(("rt-dot", bi))
                .absolute()
                .left(gpui::relative(nx))
                .top(px((1.0 - ny) * inner_h - 8.0))
                .ml(px(-8.0))
                .w(px(16.0))
                .h(px(16.0))
                .when(clickable, |d| d.cursor(CursorStyle::PointingHand))
                .tooltip(rich_tip(
                    book.title.clone(),
                    book.hover_lines.clone(),
                    tip_hint,
                    th.dark,
                ))
                .on_hover(cx.listener(move |this, hovering: &bool, _, cx| {
                    if *hovering {
                        this.chart_hovered_running_book = Some(bi);
                    } else if this.chart_hovered_running_book == Some(bi) {
                        this.chart_hovered_running_book = None;
                    }
                    cx.notify();
                }))
                .when(clickable, |d| {
                    d.on_click(cx.listener(move |this, _, _, cx| {
                        this.open_book_in_analysis(&bid, cx);
                    }))
                }),
        );
    }

    // Placed book callout labels (`《Title》`)
    for pl in &placed {
        let bi = pl.book_idx;
        let book = &data.books[bi];
        let is_hi = hovered_book == Some(bi);
        let bid = book.id.clone();
        let clickable = book.clickable;
        let tip_hint = clickable.then(|| "Click to open book overview".to_owned());
        plot_inner = plot_inner.child(
            div()
                .id(("rt-lbl", bi))
                .absolute()
                .left(gpui::relative(pl.lbl_x_frac))
                .top(px(pl.lbl_y))
                .px(px(4.0))
                .py(px(1.0))
                .rounded(px(4.0))
                .bg(if is_hi {
                    with_alpha(th.mauve, 0.18)
                } else {
                    with_alpha(th.base, 0.72)
                })
                .when(clickable, |d| d.cursor(CursorStyle::PointingHand))
                .text_size(gpui::rems(11.0 / 16.0))
                .font_weight(if is_hi {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::MEDIUM
                })
                .text_color(if is_hi { th.mauve_ink } else { th.subtext1 })
                .tooltip(rich_tip(
                    book.title.clone(),
                    book.hover_lines.clone(),
                    tip_hint,
                    th.dark,
                ))
                .on_hover(cx.listener(move |this, hovering: &bool, _, cx| {
                    if *hovering {
                        this.chart_hovered_running_book = Some(bi);
                    } else if this.chart_hovered_running_book == Some(bi) {
                        this.chart_hovered_running_book = None;
                    }
                    cx.notify();
                }))
                .when(clickable, |d| {
                    d.on_click(cx.listener(move |this, _, _, cx| {
                        this.open_book_in_analysis(&bid, cx);
                    }))
                })
                .child(book.label.clone()),
        );
    }

    // Y-axis tick labels gutter on the left
    let tick_h = (14.0 * s).round();
    let mut y_gutter = div().relative().w(px(pad_l)).flex_none().h(px(inner_h));
    for &yt in &y_ticks {
        let ny = (yt / y_top.max(1.0)).clamp(0.0, 1.0) as f32;
        let top_y = ((1.0 - ny) * inner_h - tick_h * 0.5).clamp(-2.0, (inner_h - tick_h).max(0.0));
        y_gutter = y_gutter.child(
            div()
                .absolute()
                .right(px(8.0))
                .top(px(top_y))
                .text_size(gpui::rems(10.0 / 16.0))
                .text_color(th.muted)
                .whitespace_nowrap()
                .child(fmt_compact_count(yt)),
        );
    }

    // X-axis date ticks strip
    let mut x_axis = div()
        .relative()
        .w_full()
        .h(px(pad_b))
        .pl(px(pad_l))
        .pr(px(pad_r));
    let mut x_axis_inner = div().relative().w_full().h_full();
    let x_max = (1.0 - 0.08 * s).clamp(0.76, 0.92);
    for (fx, lbl) in x_ticks {
        x_axis_inner = x_axis_inner.child(
            div()
                .absolute()
                .left(gpui::relative(fx.clamp(0.0, x_max)))
                .top(px(5.0))
                .text_size(gpui::rems(10.5 / 16.0))
                .text_color(th.muted)
                .whitespace_nowrap()
                .child(lbl),
        );
    }
    x_axis = x_axis.child(x_axis_inner);

    let mut root = div()
        .w_full()
        .flex()
        .flex_col()
        .pt(px(pad_t))
        .child(
            div()
                .w_full()
                .pr(px(pad_r))
                .flex()
                .items_start()
                .child(y_gutter)
                .child(div().flex_1().min_w_0().child(plot_inner)),
        )
        .child(x_axis);

    // Bottom "Books" timeline span strip (every book's start..=end date range!)
    if !span_rows.is_empty() {
        let mut strip_rows = div().flex_1().min_w_0().flex().flex_col().gap(px(4.0));
        for (ri, row_books) in span_rows.iter().enumerate() {
            let mut track = div()
                .relative()
                .w_full()
                .h(px(10.0))
                .rounded(px(3.0))
                .bg(with_alpha(th.surface0, 0.35));
            for (ci, &bi) in row_books.iter().enumerate() {
                let book = &data.books[bi];
                let x0 = ((book.start_day - data.first) as f64 / span).clamp(0.0, 1.0) as f32;
                let x1 = (((book.end_day + 1) - data.first) as f64 / span).clamp(0.0, 1.0) as f32;
                let wf = (x1 - x0).max(0.008);
                let is_hi = hovered_book == Some(bi);
                let shade = if is_hi {
                    th.mauve
                } else if (ri + ci).is_multiple_of(2) {
                    with_alpha(th.mauve, 0.82)
                } else {
                    with_alpha(th.mauve, 0.46)
                };
                let bid = book.id.clone();
                let clickable = book.clickable;
                let tip_hint = clickable.then(|| "Click to open book overview".to_owned());

                track = track.child(
                    div()
                        .id(("rt-span", bi))
                        .absolute()
                        .left(gpui::relative(x0))
                        .top_0()
                        .w(gpui::relative(wf))
                        .min_w(px(5.0))
                        .h(px(10.0))
                        .rounded(px(3.0))
                        .bg(shade)
                        .when(is_hi, |d| d.border_1().border_color(th.text))
                        .when(clickable, |d| d.cursor(CursorStyle::PointingHand))
                        .tooltip(rich_tip(
                            book.title.clone(),
                            book.hover_lines.clone(),
                            tip_hint,
                            th.dark,
                        ))
                        .on_hover(cx.listener(move |this, hovering: &bool, _, cx| {
                            if *hovering {
                                this.chart_hovered_running_book = Some(bi);
                            } else if this.chart_hovered_running_book == Some(bi) {
                                this.chart_hovered_running_book = None;
                            }
                            cx.notify();
                        }))
                        .when(clickable, |d| {
                            d.on_click(cx.listener(move |this, _, _, cx| {
                                this.open_book_in_analysis(&bid, cx);
                            }))
                        }),
                );
            }
            strip_rows = strip_rows.child(track);
        }

        root = root.child(
            div()
                .w_full()
                .pt(px(6.0))
                .pr(px(pad_r))
                .border_t_1()
                .border_color(with_alpha(th.hairline, 0.7))
                .flex()
                .items_start()
                .child(
                    div()
                        .w(px(pad_l))
                        .flex_none()
                        .pr(px(8.0))
                        .text_right()
                        .text_size(gpui::rems(10.5 / 16.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(th.muted)
                        .child("Books"),
                )
                .child(strip_rows),
        );
    }

    root
}

/// Clean reading-speed trend chart (in chars/min, without comprehension % guide lines).
pub fn speed_trend_chart(
    points: Vec<(f32, f32)>,
    max_cpm: f64,
    height_px: f32,
    line_color: Hsla,
    th: &YeduTheme,
) -> Div {
    let grid_c = with_alpha(th.surface1, 0.55);
    let fill_c = with_alpha(line_color, if th.dark { 0.16 } else { 0.12 });
    let top_lbl = format!("{:.0}", max_cpm.round());
    let mid_lbl = format!("{:.0}", (max_cpm * 0.5).round());

    let pad_l = (42.0 * th.ui_scale).round();
    let pad_b = (18.0 * th.ui_scale).round();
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
                    let pad_r = 12.0;
                    let pad_t = 12.0;
                    let pw = (w - pad_l - pad_r).max(10.0);
                    let ph = (h - pad_t - pad_b).max(10.0);

                    for pct in [0.0_f32, 0.5, 1.0] {
                        let y = oy + pad_t + ph * (1.0 - pct);
                        window.paint_quad(fill(
                            Bounds::new(point(px(ox + pad_l), px(y)), size(px(pw), px(1.0))),
                            grid_c,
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

                    let mut stroke = PathBuilder::stroke(px(2.2));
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
                .top(px(6.0))
                .left(px(4.0))
                .text_size(gpui::rems(10.0 / 16.0))
                .text_color(th.muted)
                .child(top_lbl),
        )
        .child(
            div()
                .absolute()
                .top(px(
                    12.0 + (height_px - 12.0 - pad_b) * 0.5 - 6.0 * th.ui_scale
                ))
                .left(px(4.0))
                .text_size(gpui::rems(10.0 / 16.0))
                .text_color(th.muted)
                .child(mid_lbl),
        )
        .child(
            div()
                .absolute()
                .bottom(px((pad_b - 4.0).max(2.0)))
                .left(px(8.0))
                .text_size(gpui::rems(10.0 / 16.0))
                .text_color(th.muted)
                .child("0"),
        )
}

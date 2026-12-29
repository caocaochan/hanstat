use super::*;
use crate::theme::with_alpha;
pub(super) fn chart(
    r: &Value,
    hidden: u16,
    expanded: bool,
    th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> Div {
    let p = &r["plot"];
    let lines = p["lines"].clone();
    let dots = p["dots"].clone();
    let colors = [
        th.mauve, th.muted, th.teal, th.peach, th.muted, th.muted, th.red, th.green, th.peach,
    ];
    let today = p["today"].as_f64().unwrap_or_default() as f32;
    let grid = th.hairline;
    let base = th.base;
    let plot = canvas(
        move |bounds, _, _| bounds,
        move |bounds: Bounds<Pixels>, _, window: &mut Window, _| {
            let x = f32::from(bounds.origin.x) + 6.;
            let y = f32::from(bounds.origin.y) + 6.;
            let width = (f32::from(bounds.size.width) - 12.).max(1.);
            let height = (f32::from(bounds.size.height) - 12.).max(1.);
            let pos = |a: &Value| {
                (
                    x + width * a[0].as_f64().unwrap_or_default() as f32,
                    y + height * a[1].as_f64().unwrap_or_default() as f32,
                )
            };
            let rect = |x, y, w, h| Bounds::new(point(px(x), px(y)), size(px(w), px(h)));
            if expanded {
                for k in 0..=3 {
                    let gy = y + height * (k as f32) / 3.;
                    window.paint_quad(fill(rect(x, gy, width, 1.), with_alpha(grid, 0.55)));
                }
            }
            window.paint_quad(fill(rect(x + width * today, y, 1., height), grid));
            for line in lines.as_array().into_iter().flatten() {
                let Some(k) = line[0].as_u64().map(|n| n as usize) else {
                    continue;
                };
                let Some(&color) = colors.get(k) else {
                    continue;
                };
                if hidden & (1 << k) != 0 {
                    continue;
                }
                let (ax, ay) = pos(&line[1]);
                let (bx, by) = pos(&line[2]);
                let (dx, dy) = (bx - ax, by - ay);
                let len = dx.hypot(dy);
                if len < 0.01 {
                    continue;
                }
                let step = match k {
                    1 => 5.,
                    2 => 11.,
                    4 | 5 => 7.,
                    _ => len,
                };
                let mut stroke = PathBuilder::stroke(px(if k <= 2 { 2.6 } else { 1.4 }));
                let mut s = 0.;
                while s < len {
                    let end = (s + if k == 0 || k == 3 { len } else { step * 0.57 }).min(len);
                    stroke.move_to(point(px(ax + dx * s / len), px(ay + dy * s / len)));
                    stroke.line_to(point(px(ax + dx * end / len), px(ay + dy * end / len)));
                    s += step;
                }
                if let Ok(path) = stroke.build() {
                    window.paint_path(path, color);
                }
            }
            for dot in dots.as_array().into_iter().flatten() {
                let Some(k) = dot[0].as_u64().map(|n| n as usize) else {
                    continue;
                };
                let Some(&color) = colors.get(k) else {
                    continue;
                };
                if hidden & (1 << k) != 0 {
                    continue;
                }
                let (x, y) = pos(&dot[1]);
                window.paint_quad(fill(rect(x - 5., y - 5., 10., 10.), color).corner_radii(px(5.)));
                if k == 8 {
                    window
                        .paint_quad(fill(rect(x - 3., y - 3., 6., 6.), base).corner_radii(px(3.)));
                }
            }
        },
    )
    .size_full();
    let ticks: Vec<String> = list(p, "ticks")
        .iter()
        .filter_map(|t| t.as_str().map(str::to_owned))
        .collect();
    let plot_h = if expanded { 195. } else { 80. };
    let (chart_row, y_pad) = if !ticks.is_empty() {
        let shown_ticks: Vec<String> = if expanded {
            ticks.iter().rev().cloned().collect()
        } else {
            vec![
                ticks.last().cloned().unwrap_or_default(),
                ticks.first().cloned().unwrap_or_default(),
            ]
        };
        let wide = shown_ticks
            .iter()
            .map(|t| t.chars().count())
            .max()
            .unwrap_or(1) as f32;
        let gutter = (wide * 7.0 * th.ui_scale).max(26.0);
        let mut col = div()
            .w(px(gutter))
            .h(px(plot_h))
            .flex_none()
            .flex()
            .flex_col()
            .justify_between()
            .py(px(1.));
        for lbl in shown_ticks {
            col = col.child(
                div()
                    .w_full()
                    .text_right()
                    .whitespace_nowrap()
                    .text_size(th.sz(10.5))
                    .text_color(th.muted)
                    .child(lbl),
            );
        }
        (
            div()
                .w_full()
                .flex()
                .items_start()
                .gap(px(8.))
                .child(col)
                .child(div().flex_1().min_w_0().h(px(plot_h)).child(plot)),
            gutter + 8.0,
        )
    } else {
        (div().w_full().h(px(plot_h)).child(plot), 0.0)
    };
    let mut body = div().flex().flex_col().gap(px(7.)).child(chart_row);
    if !expanded {
        let rng = text(p, "range");
        if !rng.is_empty() {
            body = body.child(
                row()
                    .pl(px(y_pad))
                    .justify_between()
                    .text_size(th.sz(10.5))
                    .text_color(th.muted)
                    .child(text(p, "start").to_owned())
                    .child(rng.to_owned())
                    .child(text(p, "end").to_owned()),
            );
        }
    }
    if expanded {
        let mut toggles = row().flex_wrap();
        for (i, s) in list(p, "labels").iter().enumerate() {
            let Some(&color) = colors.get(i) else {
                continue;
            };
            let flag = 1u16 << i;
            if p["series"].as_u64().unwrap_or_default() & u64::from(flag) == 0 {
                continue;
            }
            toggles = toggles.child(
                btn(
                    ("goal-series", i),
                    s.as_str().unwrap_or_default().to_owned(),
                    hidden & flag == 0,
                    th,
                )
                .text_color(color)
                .on_click(cx.listener(move |app, _, _, cx| {
                    app.progress.goals.hidden ^= flag;
                    cx.notify();
                })),
            );
        }
        body = body
            .child(
                row()
                    .pl(px(y_pad))
                    .justify_between()
                    .text_color(th.muted)
                    .child(text(p, "start").to_owned())
                    .child(text(p, "range").to_owned())
                    .child(text(p, "end").to_owned()),
            )
            .child(toggles);
    }
    body
}

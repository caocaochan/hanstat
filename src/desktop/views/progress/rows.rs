//! Rows the shared core describes. Everything a row can do is a button, a patch
//! or a position, so the keyboard reaches all of it.
use super::vocabulary::{activate, items};
use super::*;
use serde_json::{Value, json};

/// How many positions a row offers to the keyboard.
pub(super) fn controls(r: &Value) -> usize {
    if let Some(p) = r["plot"].as_object() {
        return p["labels"].as_array().map_or(0, Vec::len);
    }
    if r["table"].is_object() {
        return items(&r["table"], "columns").len() + items(&r["table"], "rows").len();
    }
    for k in ["calendar", "heat", "grid", "matrix"] {
        if let Some(a) = r[k].as_array() {
            return a.len();
        }
    }
    if let Some(b) = r["buttons"].as_array().filter(|b| !b.is_empty()) {
        return b.len();
    }
    usize::from(r["patch"].is_object() || r["word"].is_string() || r["input"].is_string())
}
/// What Enter or a click on position `j` does.
pub(super) fn command(r: &Value, j: usize) -> Value {
    if r["calendar"].is_array() {
        if r["calendar"][j][0].as_i64().is_some_and(|l| l > -2) {
            json!({"patch":{"day":r["first"].as_i64().unwrap_or_default()+j as i64}})
        } else {
            Value::Null
        }
    } else if r["heat"].is_array() {
        json!({"patch":{"end":r["start"].as_i64().unwrap_or_default()+j as i64,"page":0}})
    } else if r["plot"].is_object() {
        json!({"patch":r["plot"]["picks"][j]})
    } else if r["grid"].is_array() {
        r["grid"][j].clone()
    } else if let Some(t) = r["table"].as_object() {
        let n = t["columns"].as_array().map_or(0, Vec::len);
        if j < n {
            t["columns"][j].clone()
        } else {
            t["rows"][j - n].clone()
        }
    } else if r["matrix"].is_array() {
        opened(r, j)
    } else if r["buttons"].as_array().is_some_and(|b| !b.is_empty()) {
        r["buttons"][j].clone()
    } else {
        r.clone()
    }
}
fn opened(r: &Value, j: usize) -> Value {
    let to = format!(
        "{}{}",
        r["opens"].as_str().unwrap_or_default(),
        r["matrix"][j][0].as_str().unwrap_or_default()
    );
    json!({"patch":{"open":to,"page":0}})
}
const CELL: f32 = 40.;
/// Characters in one line of a matrix this wide.
pub(super) fn across(wide: f32) -> usize {
    ((wide / CELL) as usize).clamp(6, 60)
}
/// Every character at once. Only the lines in view are built.
fn matrix(
    i: usize,
    r: &Value,
    chosen: Option<usize>,
    h: &super::vocabulary::Panel,
    th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> Div {
    let list = std::sync::Arc::new(items(r, "matrix").to_vec());
    let n = across(h.wide.get());
    let lines = list.len().div_ceil(n);
    let (cell, seen) = (h.wide.clone(), h.hover.clone());
    let measure = canvas(
        move |b: Bounds<Pixels>, window: &mut Window, _| {
            let w = f32::from(b.size.width);
            if across(w) != across(cell.get()) {
                cell.set(w);
                window.on_next_frame(|w, _| w.refresh())
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .size_full();
    let c = *th;
    let row = r.clone();
    let entity = cx.entity().downgrade();
    let all = list.clone();
    let body = gpui::uniform_list(("v-matrix", i), lines, move |range, _, _| {
        let palette = colors(&c);
        range
            .map(|k| {
                let mut line = div().flex().gap(px(4.)).h(px(CELL));
                for j in k * n..((k + 1) * n).min(all.len()) {
                    let e = &all[j];
                    let state = e[1].as_u64().unwrap_or(4) as usize;
                    let (entity, b, seen) = (entity.clone(), opened(&row, j), seen.clone());
                    let d = div()
                        .id(("v-char", j))
                        .size(px(CELL - 4.))
                        .flex_none()
                        .rounded(px(5.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(c.sz(18.))
                        .cursor_pointer()
                        .child(e[0].as_str().unwrap_or_default().to_owned());
                    // The last state is a plain outline: nothing is recorded.
                    line = line.child(
                        match palette.get(state).filter(|_| state < 4) {
                            Some(color) => d
                                .bg(crate::theme::mix(*color, c.base, 0.32))
                                .border_b_2()
                                .border_color(*color),
                            None => d.border_1().border_color(c.surface1),
                        }
                        .when(chosen == Some(j), |d| d.border_2().border_color(c.text))
                        .on_hover(move |on, window, _| {
                            if *on && seen.get() != Some((i, j)) {
                                seen.set(Some((i, j)));
                                window.refresh()
                            }
                        })
                        .on_click(move |_, _, cx| {
                            let _ = entity.update(cx, |a, cx| activate(a, &b, cx));
                        }),
                    )
                }
                line
            })
            .collect::<Vec<_>>()
    })
    .size_full();
    let at = h.hover.get().filter(|x| x.0 == i).map(|x| x.1).or(chosen);
    div()
        .flex()
        .flex_col()
        .gap(px(5.))
        .child(
            div()
                .relative()
                .w_full()
                .h(px((lines as f32 * CELL).min(CELL * 10.)))
                .child(measure)
                .child(crate::components::bind_nested_uniform_list_scroll(
                    body,
                    h.matrix.clone(),
                )),
        )
        .child(
            div().text_color(th.muted).child(
                at.and_then(|j| list.get(j))
                    .map_or("Point at a character to see what it rests on.", |e| {
                        e[2].as_str().unwrap_or_default()
                    })
                    .to_owned(),
            ),
        )
}
/// Numbers side by side. A column title sorts, a line opens its details.
fn table(
    i: usize,
    r: &Value,
    chosen: Option<usize>,
    th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> Div {
    let t = &r["table"];
    let columns = items(t, "columns");
    let line = || {
        div()
            .flex()
            .gap(px(8.))
            .items_center()
            .px(px(6.))
            .py(px(5.))
            .rounded(px(5.))
    };
    // A comparison of texts shares the width evenly.
    let even = t["even"] == true;
    let place = |d: Div, k: usize| {
        if even {
            d.flex_1().min_w_0()
        } else if k == 0 {
            d.flex_1().min_w(px(150.))
        } else {
            d.w(th.sz(104.)).flex_none().text_right()
        }
    };
    let mut head = line();
    for (k, c) in columns.iter().enumerate() {
        let action = c.clone();
        let label = c["label"].as_str().unwrap_or_default().to_owned();
        let sort_icon = match c["on"].as_bool() {
            Some(true) => Some(crate::icons::Icon::ArrowDown),
            Some(false) => Some(crate::icons::Icon::ArrowUp),
            None => None,
        };
        let fg = if sort_icon.is_none() {
            th.muted
        } else {
            th.text
        };
        head = head.child(
            place(div(), k)
                .id(SharedString::from(format!("v-th-{i}-{k}")))
                .flex()
                .items_center()
                .gap(px(4.))
                .when(!even && k > 0, |d| d.justify_end())
                .font_weight(FontWeight::MEDIUM)
                .text_color(fg)
                .when(chosen == Some(k), |d| d.border_1().border_color(th.text))
                .child(label)
                .when_some(sort_icon, |d, ic| {
                    d.child(crate::icons::icon(ic, 12., false, fg))
                })
                .when_some(c["tip"].as_str(), |d, s| {
                    d.tooltip(tip(s.to_owned(), th.dark))
                })
                .when(c["patch"].is_object(), |d| {
                    d.cursor_pointer()
                        .on_click(cx.listener(move |a, _, _, cx| activate(a, &action, cx)))
                }),
        )
    }
    let mut out = div()
        .flex()
        .flex_col()
        .child(head.border_b_1().border_color(th.hairline));
    for (j, v) in items(t, "rows").iter().enumerate() {
        let mut one = line();
        for (k, c) in items(v, "cells").iter().enumerate() {
            one = one.child(place(div(), k).child(c.as_str().unwrap_or_default().to_owned()))
        }
        let (action, hover) = (v.clone(), th.surface0);
        out = out.child(
            one.id(SharedString::from(format!("v-tr-{i}-{j}")))
                .when(v["on"] == true, |d| d.bg(th.surface0))
                .when(chosen == Some(columns.len() + j), |d| d.bg(th.surface1))
                .when(v["patch"].is_object(), |d| {
                    d.cursor_pointer()
                        .hover(move |d| d.bg(hover))
                        .on_click(cx.listener(move |a, _, _, cx| activate(a, &action, cx)))
                }),
        )
    }
    out
}
/// Series colours, in the order of the vocabulary sources.
fn colors(th: &YeduTheme) -> [gpui::Hsla; 6] {
    [th.green, th.teal, th.mauve, th.blue, th.peach, th.yellow]
}
fn plot(
    i: usize,
    r: &Value,
    chosen: Option<usize>,
    hover: &std::rc::Rc<std::cell::Cell<Option<(usize, usize)>>>,
    th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> Div {
    let p = &r["plot"];
    let n = items(p, "labels").len().max(1);
    let shown = hover
        .get()
        .filter(|h| h.0 == i)
        .map(|h| h.1)
        .or(chosen)
        .unwrap_or(n - 1)
        .min(n - 1);
    let bars = p["bars"] == true;
    let c = colors(th);
    let series = items(p, "series")
        .iter()
        .enumerate()
        .filter(|(_, s)| s["on"] != false)
        .map(|(k, s)| {
            (
                c[(k + p["first"].as_u64().unwrap_or(0) as usize) % 6],
                items(s, "values")
                    .iter()
                    .map(|v| v.as_f64().map(|v| v as f32))
                    .collect::<Vec<_>>(),
            )
        })
        .collect::<Vec<_>>();
    let grid = th.hairline;
    let mark = th.muted;
    let area = std::rc::Rc::new(std::cell::Cell::new(Bounds::<Pixels>::default()));
    let (painted, moved, clicked) = (area.clone(), area.clone(), area);
    let at = move |b: Bounds<Pixels>, x: Pixels| {
        let w = f32::from(b.size.width).max(1.);
        (((f32::from(x - b.origin.x) / w).clamp(0., 0.9999)) * n as f32) as usize
    };
    let draw = canvas(
        move |bounds, _, _| {
            painted.set(bounds);
            bounds
        },
        move |bounds: Bounds<Pixels>, _, window: &mut Window, _| {
            let (x, y) = (f32::from(bounds.origin.x), f32::from(bounds.origin.y) + 6.);
            let (w, h) = (
                f32::from(bounds.size.width),
                f32::from(bounds.size.height) - 12.,
            );
            let step = w / n as f32;
            let rect = |x: f32, y: f32, w: f32, h: f32| {
                Bounds::new(point(px(x), px(y)), size(px(w), px(h)))
            };
            for k in 0..=4 {
                window.paint_quad(fill(rect(x, y + h * k as f32 / 4., w, 1.), grid));
            }
            window.paint_quad(fill(rect(x + step * (shown as f32 + 0.5), y, 1., h), mark));
            let count = series.len().max(1) as f32;
            for (k, (color, values)) in series.iter().enumerate() {
                let mut prev: Option<(f32, f32)> = None;
                for (j, v) in values.iter().enumerate() {
                    let left = x + step * (j as f32 + 0.5);
                    let Some(v) = v else {
                        prev = None;
                        continue;
                    };
                    let top = y + h * (1. - v);
                    if bars {
                        let each = (step * 0.76 / count).clamp(1., 34.);
                        window.paint_quad(fill(
                            rect(
                                left - each * count / 2. + each * k as f32,
                                top.min(y + h - 2.),
                                each,
                                (y + h - top).max(2.),
                            ),
                            *color,
                        ));
                        continue;
                    }
                    if let Some((a, b)) = prev {
                        let mut line = PathBuilder::stroke(px(2.2));
                        line.move_to(point(px(a), px(b)));
                        line.line_to(point(px(left), px(top)));
                        if let Ok(path) = line.build() {
                            window.paint_path(path, *color);
                        }
                    }
                    let lone = prev.is_none() && values.get(j + 1).is_none_or(Option::is_none);
                    if j == shown || lone {
                        window.paint_quad(
                            fill(rect(left - 4., top - 4., 8., 8.), *color).corner_radii(px(4.)),
                        );
                    }
                    prev = Some((left, top));
                }
            }
        },
    )
    .size_full();
    let row_data = r.clone();
    let cell = hover.clone();
    let ticks: Vec<String> = items(p, "ticks")
        .iter()
        .map(|t| t.as_str().unwrap_or_default().to_owned())
        .collect();
    let y_scale = if ticks.len() >= 2 {
        let wide = ticks.iter().map(|t| t.chars().count()).max().unwrap_or(1) as f32;
        let gutter_w = (wide * 7.2 * th.ui_scale).max(28.0);
        let mut col = div()
            .w(px(gutter_w))
            .h(px(170.))
            .flex_none()
            .flex()
            .flex_col()
            .justify_between()
            .py(px(1.));
        for lbl in ticks.iter().rev() {
            col = col.child(
                div()
                    .w_full()
                    .text_right()
                    .whitespace_nowrap()
                    .text_size(th.sz(11.))
                    .text_color(th.muted)
                    .child(lbl.clone()),
            );
        }
        Some((gutter_w, col))
    } else {
        None
    };
    let plot_box = div()
        .id(("v-plot", i))
        .flex_1()
        .min_w_0()
        .h(px(170.))
        .cursor_pointer()
        .when(chosen.is_some(), |d| d.border_1().border_color(th.text))
        .child(draw)
        .on_mouse_move(cx.listener(move |_, e: &gpui::MouseMoveEvent, _, cx| {
            let next = Some((i, at(moved.get(), e.position.x)));
            if cell.get() != next {
                cell.set(next);
                cx.notify()
            }
        }))
        .on_click(cx.listener(move |a, e: &gpui::ClickEvent, _, cx| {
            let j = at(clicked.get(), e.position().x);
            let b = command(&row_data, j);
            if b["patch"].is_object() {
                activate(a, &b, cx)
            }
        }));
    let (body_row, footer_pad) = if let Some((gw, col)) = y_scale {
        (
            div()
                .w_full()
                .flex()
                .items_start()
                .gap(px(8.))
                .child(col)
                .child(plot_box),
            gw + 8.0,
        )
    } else {
        (div().w_full().flex().child(plot_box), 0.0)
    };
    div()
        .flex()
        .flex_col()
        .gap(px(5.))
        .child(
            div()
                .font_weight(FontWeight::MEDIUM)
                .child(p["labels"][shown].as_str().unwrap_or_default().to_owned()),
        )
        .child(body_row)
        .child(
            row()
                .pl(px(footer_pad))
                .justify_between()
                .text_color(th.muted)
                .child(p["start"].as_str().unwrap_or_default().to_owned())
                .child(p["range"].as_str().unwrap_or_default().to_owned())
                .child(p["end"].as_str().unwrap_or_default().to_owned()),
        )
}
/// A year by weeks. The sentence of the day under the pointer or the keyboard
/// stands below, next to what each shade means.
fn calendar(
    i: usize,
    r: &Value,
    chosen: Option<usize>,
    hover: &std::rc::Rc<std::cell::Cell<Option<(usize, usize)>>>,
    th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> Div {
    const SIDE: f32 = 13.;
    const GAP: f32 = 3.;
    let days = items(r, "calendar");
    let today = r["today"].as_u64().map(|n| n as usize);
    let small = |s: &str| {
        div()
            .text_size(th.sz(11.))
            .text_color(th.muted)
            .child(s.to_owned())
    };
    let mut months = div().relative().h(th.sz(16.));
    for m in items(r, "months") {
        months = months.child(
            small(m[1].as_str().unwrap_or_default())
                .absolute()
                .left(px(m[0].as_f64().unwrap_or(0.) as f32 * (SIDE + GAP))),
        )
    }
    // Days still to come show how long the year is.
    let square = |level: i64, ahead: bool| {
        let d = div().size(px(SIDE)).flex_none().rounded(px(3.));
        match level {
            ..-1 => d.when(ahead, |d| d.bg(th.surface0)),
            -1 => d.border_1().border_color(th.surface1),
            n => d.bg(th.heatmap_cell(n as u8)),
        }
    };
    let mut grid = div().flex().gap(px(GAP));
    for (w, week) in days.chunks(7).enumerate() {
        let mut column = div().flex().flex_col().gap(px(GAP));
        for (d, c) in week.iter().enumerate() {
            let j = w * 7 + d;
            let level = c[0].as_i64().unwrap_or(-2);
            if level < -1 {
                column = column.child(square(level, today.is_some_and(|t| j > t)));
                continue;
            }
            let (b, seen) = (command(r, j), hover.clone());
            column = column.child(
                square(level, false)
                    .id(("v-year", j))
                    .cursor_pointer()
                    .when(today == Some(j), |d| d.border_1().border_color(th.lavender))
                    .when(c[1] == 1, |d| d.border_2().border_color(th.peach))
                    .when(chosen == Some(j), |d| d.border_2().border_color(th.text))
                    .tooltip(tip(c[2].as_str().unwrap_or_default().to_owned(), th.dark))
                    .on_hover(move |on, window, _| {
                        if *on && seen.get() != Some((i, j)) {
                            seen.set(Some((i, j)));
                            window.refresh()
                        }
                    })
                    .on_click(cx.listener(move |a, _, _, cx| activate(a, &b, cx))),
            )
        }
        grid = grid.child(column)
    }
    let ws = r["week_start"]
        .as_u64()
        .map(|n| (n as usize).min(6))
        .unwrap_or(0);
    let wd_full = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
    let names = (0..7)
        .map(|row_i| {
            let lbl = if row_i % 2 == 0 {
                wd_full[(ws + row_i) % 7]
            } else {
                ""
            };
            small(lbl).h(th.sz(SIDE)).flex().items_center()
        })
        .collect::<Vec<_>>();
    let mut scale = row().gap(px(6.));
    for (level, name) in items(r, "scale").iter().enumerate() {
        scale = scale
            .child(square(level as i64, false))
            .child(small(name.as_str().unwrap_or_default()))
    }
    let at = chosen
        .or(hover.get().filter(|h| h.0 == i).map(|h| h.1))
        .or(today);
    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(
            div()
                .flex()
                .gap(px(6.))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(GAP))
                        .flex_none()
                        .pt(th.sz(16.) + px(GAP))
                        .children(names),
                )
                .child(
                    div()
                        .id(("v-year-scroll", i))
                        .flex_1()
                        .min_w_0()
                        .overflow_x_scroll()
                        .flex()
                        .flex_col()
                        .gap(px(GAP))
                        .child(months)
                        .child(grid),
                ),
        )
        .child(scale)
        .child(
            div().font_weight(FontWeight::MEDIUM).child(
                at.and_then(|j| days.get(j))
                    .and_then(|c| c[2].as_str())
                    .unwrap_or_default()
                    .to_owned(),
            ),
        )
}
fn cells(
    i: usize,
    r: &Value,
    chosen: Option<usize>,
    th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> Div {
    // Small squares for days, larger ones for characters.
    let side = r["size"].as_f64().unwrap_or(34.) as f32;
    let list = items(r, "grid");
    let columns = r["columns"].as_u64().unwrap_or(0) as usize;
    let mut out = div().flex().flex_col().gap(px(4.));
    let one = |j: usize, c: &Value| {
        let label = c["label"].as_str().unwrap_or_default().to_owned();
        let v = c["v"].as_f64();
        let d = div()
            .id(SharedString::from(format!("v-cell-{i}-{j}")))
            .size(th.sz(side))
            .flex_none()
            .rounded(px(4.))
            .flex()
            .items_center()
            .justify_center()
            .text_size(th.sz(if side < 30. { 9. } else { 17. }))
            .when(c["s"].is_string() || r["calendar_month"] == true, |d| {
                d.flex_col()
                    .text_size(th.sz(13.))
                    .when(c["now"] == true, |d| d.font_weight(FontWeight::BOLD))
            })
            .child(c["t"].as_str().unwrap_or_default().to_owned())
            .when_some(c["s"].as_str(), |d, s| {
                d.child(div().text_size(th.sz(11.)).child(s.to_owned()))
            });
        let part = c["part"].as_u64().filter(|s| *s < 4);
        let d = match v {
            // The same colours as the matrix.
            None if part.is_some() => {
                let color = colors(th)[part.unwrap_or(0) as usize];
                d.bg(crate::theme::mix(color, th.base, 0.32))
                    .border_b_2()
                    .border_color(color)
            }
            // Not recorded is an outline. Zero is an even surface.
            None if c["blank"] == true => return d.into_any_element(),
            None => d.border_1().border_dashed().border_color(th.surface1),
            Some(v) if v <= 0. => d.bg(th.surface0),
            Some(v) => {
                let share = 0.25 + 0.75 * (v as f32).min(1.);
                d.bg(crate::theme::mix(th.green, th.surface0, share))
                    .when(share > 0.6, |d| d.text_color(th.base))
            }
        };
        let action = c.clone();
        d.when(c["mark"] == true, |d| d.border_2().border_color(th.peach))
            .when(chosen == Some(j), |d| d.border_2().border_color(th.text))
            .when(!label.is_empty(), |d| d.tooltip(tip(label, th.dark)))
            .when(c["patch"].is_object() || c["word"].is_string(), |d| {
                d.cursor_pointer()
                    .on_click(cx.listener(move |a, _, _, cx| activate(a, &action, cx)))
            })
            .into_any_element()
    };
    if columns == 0 {
        let mut flow = div().flex().flex_wrap().gap(px(4.));
        for (j, c) in list.iter().enumerate() {
            flow = flow.child(one(j, c))
        }
        out = out.child(flow)
    } else {
        for (k, line) in list.chunks(columns).enumerate() {
            let mut flow = div().flex().gap(px(4.));
            for (j, c) in line.iter().enumerate() {
                flow = flow.child(one(k * columns + j, c))
            }
            out = out.child(flow)
        }
    }
    if let Some(j) = chosen {
        out = out.child(list[j]["label"].as_str().unwrap_or_default().to_owned())
    }
    out
}
/// A part of a bar that opens what it counts. Its button below does the same.
fn segment(d: Div, i: usize, j: usize, r: &Value, cx: &mut Context<YeduApp>) -> gpui::AnyElement {
    let patch = &r["picks"][j];
    if !patch.is_object() {
        return d.into_any_element();
    }
    let b = json!({ "patch": patch });
    d.id(SharedString::from(format!("v-part-{i}-{j}")))
        .cursor_pointer()
        .on_click(cx.listener(move |a, _, _, cx| activate(a, &b, cx)))
        .into_any_element()
}
fn cover(id: &str, covers: &Covers, th: &YeduTheme) -> Div {
    let mut frame = div()
        .w(px(44.))
        .h(px(64.))
        .flex_none()
        .rounded(px(4.))
        .overflow_hidden()
        .bg(th.surface1);
    if let Some(c) = covers.get(id) {
        frame = frame.child(
            gpui::img(c.image.clone())
                .size_full()
                .rounded(px(4.))
                .object_fit(gpui::ObjectFit::Cover),
        )
    }
    frame
}
pub(super) type Covers = std::collections::HashMap<String, crate::store::CoverAsset>;
pub(super) fn draw(
    i: usize,
    r: &Value,
    p: &ProgressState,
    covers: &Covers,
    th: &YeduTheme,
    window: &mut Window,
    cx: &mut Context<YeduApp>,
) -> gpui::AnyElement {
    let h = &p.vocab;
    let focused = |col| h.focus == Some((i, col));
    let chosen = h.focus.filter(|f| f.0 == i).map(|f| f.1);
    let mut group = div().flex().flex_col().gap(px(4.)).flex_grow();
    if let Some(key) = r["input"].as_str() {
        let label = r["label"].as_str().unwrap_or_default().to_owned();
        if let Some(input) = h.inputs.get(key) {
            let field = input.update(cx, |f, cx| {
                f.render_with_theme(th, window, cx).into_any_element()
            });
            return row()
                .flex_shrink_0()
                .child(div().w(th.sz(320.)).child(label))
                .child(
                    div()
                        .w(px(190.))
                        .rounded(px(6.))
                        .when(chosen.is_some(), |d| d.border_1().border_color(th.text))
                        .child(field),
                )
                .into_any_element();
        }
    }
    if let Some(t) = r["label"].as_str() {
        group = group.child(
            div()
                .when(r["headline"] == true, |d| {
                    d.text_size(th.sz(22.)).font_weight(FontWeight::SEMIBOLD)
                })
                .when(r["strong"] == true, |d| {
                    d.pt(px(6.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(th.subtext1)
                })
                .child(t.to_owned()),
        )
    }
    let palette = colors(th);
    if let Some(bar) = r["bar"].as_array() {
        let mut track = div()
            .flex()
            .w_full()
            .h(px(12.))
            .rounded(px(4.))
            .overflow_hidden()
            .bg(th.surface0);
        for (j, n) in bar.iter().enumerate() {
            let part = div().h_full().bg(palette[j % 6]).w(gpui::relative(
                (n.as_f64().unwrap_or_default() / r["max"].as_f64().unwrap_or(1.)) as f32,
            ));
            track = track.child(segment(part, i, j, r, cx))
        }
        if r["picks"][bar.len()].is_object() {
            track = track.child(segment(div().h_full().flex_1(), i, bar.len(), r, cx))
        }
        group = group.child(track)
    }
    if let Some(heat) = r["heat"].as_array() {
        let mut grid = div().flex().gap(px(3.));
        for (week, days) in heat.chunks(7).enumerate() {
            let mut column = div().flex().flex_col().gap(px(3.));
            for (j, n) in days.iter().enumerate() {
                let index = week * 7 + j;
                let day = r["start"].as_i64().unwrap_or_default() as i32 + index as i32;
                let color = if n == 0 {
                    th.surface1
                } else {
                    crate::theme::mix(
                        th.green,
                        th.surface1,
                        (0.35 + n.as_f64().unwrap_or_default() as f32 / 30.).min(1.),
                    )
                };
                column = column.child(
                    div()
                        .id(("v-day", index))
                        .size(px(10.))
                        .rounded(px(2.))
                        .bg(color)
                        .when(focused(index), |d| d.border_2().border_color(th.text))
                        .cursor_pointer()
                        .tooltip(tip(format!("{} · {n}", format_ymd(day)), th.dark))
                        .on_click(cx.listener(move |a, _, _, cx| {
                            activate(a, &json!({"patch":{"end":day,"page":0}}), cx)
                        })),
                );
            }
            grid = grid.child(column)
        }
        group = group.child(grid)
    }
    if r["calendar"].is_array() {
        group = group.child(calendar(i, r, chosen, &h.hover, th, cx))
    }
    if r["image"].is_object() {
        let side = |k: &str| px(r["image"][k].as_f64().unwrap_or(1000.) as f32 * 0.42);
        let mut frame = div()
            .w(side("w"))
            .h(side("h"))
            .rounded(px(8.))
            .overflow_hidden()
            .border_1()
            .border_color(th.hairline)
            .bg(th.surface0);
        if let Some(p) = &h.picture {
            frame = frame.child(gpui::img(p.view.clone()).size_full())
        }
        group = group.child(frame)
    }
    if r["plot"].is_object() {
        group = group.child(plot(i, r, chosen, &h.hover, th, cx))
    }
    if r["grid"].is_array() {
        group = group.child(cells(i, r, chosen, th, cx))
    }
    if r["matrix"].is_array() {
        group = group.child(matrix(i, r, chosen, h, th, cx))
    }
    if r["table"].is_object() {
        group = group.child(table(i, r, chosen, th, cx))
    }
    if let Some(buttons) = r["buttons"].as_array().filter(|b| !b.is_empty()) {
        let mut line = row();
        for (j, b) in buttons.iter().cloned().enumerate() {
            if r["legend"] == true {
                line = line.child(
                    div()
                        .size(px(10.))
                        .rounded(px(3.))
                        .bg(palette[(j + r["first"].as_u64().unwrap_or(0) as usize) % 6]),
                );
            }
            line = line.child(
                btn(
                    SharedString::from(format!("v-{i}-{j}")),
                    b["label"].as_str().unwrap_or("").to_owned(),
                    b["on"] == true,
                    th,
                )
                .when(focused(j), |d| d.border_2().border_color(th.text))
                .on_click(cx.listener(move |a, _, _, cx| activate(a, &b, cx))),
            );
        }
        group = group.child(line)
    }
    let mut whole = div().flex_shrink_0().flex().gap(px(12.));
    // A book with one line of text sits level with its cover.
    whole = if r["patch"].is_object() {
        whole.items_center()
    } else {
        whole.items_start()
    };
    if let Some(id) = r["cover"].as_str() {
        whole = whole.child(cover(id, covers, th))
    }
    if let Some(ids) = r["covers"].as_array() {
        let mut wall = div().flex().flex_wrap().gap(px(6.));
        for id in ids.iter().filter_map(Value::as_str) {
            wall = wall.child(cover(id, covers, th))
        }
        group = group.child(wall)
    }
    whole = whole.child(group.min_w_0());
    if r["patch"].is_object() || r["word"].as_str().is_some_and(|s| !s.is_empty()) {
        let b = r.clone();
        let hover = th.surface0;
        whole
            .id(("v-row", i))
            .when(focused(0) && controls(r) == 1, |d| d.bg(th.surface1))
            .cursor_pointer()
            .p(px(5.))
            .rounded(px(5.))
            .hover(move |d| d.bg(hover))
            .on_click(cx.listener(move |a, _, _, cx| activate(a, &b, cx)))
            .into_any_element()
    } else {
        whole.into_any_element()
    }
}

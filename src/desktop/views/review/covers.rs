//! A picture on which the user covers what is asked for.

use super::edit::{deck_button, main_button, tags_box, text_box};
use crate::components::{ButtonVariant, button, icon_button, kicker, tip};
use crate::icons::{Icon, icon};
use crate::review_edit::{CardEditor, To, window_buttons_width};
use crate::theme::{YeduTheme, with_alpha};
use crate::views::reader::title_drag;
use gpui::{
    Bounds, Context, CursorStyle, DispatchPhase, Div, FontWeight, Hsla, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, PathBuilder, Pixels, Point, Stateful, Window,
    canvas, div, img, point, prelude::*, px, rems, rgb, size,
};
use hanstat_review::edit::covers::{Drawing, Tool, View};
use hanstat_review::store::Role;

pub const BAR: f32 = 52.0;
const TOOLS: f32 = 60.0;
const PANEL: f32 = 320.0;

/// Covers are the same in every theme: they lie on a picture, not on a page.
const COVER: u32 = 0xfadc95;
const EDGE: u32 = 0x8a6a1e;
const INK: u32 = 0x231b30;

pub fn page(
    e: &mut CardEditor,
    th: &YeduTheme,
    window: &mut Window,
    cx: &mut Context<CardEditor>,
) -> Div {
    let Some(view) = e.drawing.as_ref().map(Drawing::view) else {
        return div();
    };
    let panel = panel(e, th, window, cx);
    div()
        .size_full()
        .bg(th.crust)
        .flex()
        .flex_col()
        .child(bar(e, &view, th, window, cx))
        .child(
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .child(tools(&view, th, cx))
                .child(stage(e, view, th, window, cx))
                .child(panel),
        )
}

fn bar(
    e: &CardEditor,
    view: &View,
    th: &YeduTheme,
    window: &Window,
    cx: &mut Context<CardEditor>,
) -> Div {
    let title = if e.is_new() {
        "New card · Picture"
    } else {
        "Edit card · Picture"
    };
    let go = match (e.is_new(), view.cards) {
        (false, _) => "Save".to_owned(),
        (_, 0 | 1) => "Add card".to_owned(),
        (_, n) => format!("Add {n} cards"),
    };
    let mac = cfg!(target_os = "macos") && !window.is_fullscreen();
    div()
        .flex_none()
        .h(th.sz(BAR))
        .pl(px(if mac { 76.0 } else { 14.0 }))
        .pr(window_buttons_width(window, th.ui_scale))
        .bg(th.mantle)
        .border_b_1()
        .border_color(th.hairline)
        .flex()
        .items_center()
        .gap(th.sz(12.0))
        .child(
            icon_button("covers-close", Icon::Close, false, None, th)
                .on_click(cx.listener(|e, _, _, cx| e.leave(false, cx))),
        )
        .child(
            div()
                .flex_none()
                .text_size(rems(14.5 / 16.0))
                .font_weight(FontWeight::SEMIBOLD)
                .child(title),
        )
        .child(title_drag(window.is_maximized()))
        .children(e.is_new().then(|| deck_button(e, th, window, cx)))
        .child(main_button(e, go, th, cx))
}

fn tools(view: &View, th: &YeduTheme, cx: &mut Context<CardEditor>) -> Div {
    let tool = |id: &'static str, glyph, on: bool, about: &'static str| {
        div()
            .id(id)
            .size(th.sz(40.0))
            .rounded(px(9.0))
            .flex()
            .items_center()
            .justify_center()
            .cursor(CursorStyle::PointingHand)
            .when(on, |d| d.bg(with_alpha(th.mauve, 0.2)))
            .when(!on, |d| d.hover(|s| s.bg(th.hover_fill)))
            .tooltip(tip(about, th.dark))
            .child(icon(
                glyph,
                20.0,
                false,
                if on { th.mauve_ink } else { th.subtext1 },
            ))
    };
    let choose = |id, glyph, which: Tool, about| {
        let on = view.tool == which;
        tool(id, glyph, on, about)
            .on_click(cx.listener(move |e, _, _, cx| e.draw(cx, |d| d.choose(which))))
    };
    let act = |id, glyph, can: bool, about, f: fn(&mut Drawing)| {
        tool(id, glyph, false, about)
            .when(!can, |d| d.opacity(0.35))
            .on_click(cx.listener(move |e, _, _, cx| e.draw(cx, f)))
    };
    let some = view.selected.is_some() || !view.corners.is_empty();
    div()
        .flex_none()
        .w(th.sz(TOOLS))
        .h_full()
        .pt(th.sz(14.0))
        .border_r_1()
        .border_color(th.hairline)
        .flex()
        .flex_col()
        .items_center()
        .gap(th.sz(6.0))
        .child(choose(
            "cover-select",
            Icon::SelectMask,
            Tool::Select,
            "Select and move (V)",
        ))
        .child(choose(
            "cover-rect",
            Icon::Rectangle,
            Tool::Rect,
            "Rectangle (R)",
        ))
        .child(choose(
            "cover-ellipse",
            Icon::Ellipse,
            Tool::Ellipse,
            "Ellipse (E)",
        ))
        .child(choose(
            "cover-polygon",
            Icon::Polygon,
            Tool::Polygon,
            "Corner by corner (P). Enter or a double click closes it",
        ))
        .child(div().h(th.sz(12.0)))
        .child(act(
            "cover-undo",
            Icon::Undo,
            view.undo,
            "Undo (Ctrl+Z)",
            Drawing::undo,
        ))
        .child(act(
            "cover-redo",
            Icon::Redo,
            view.redo,
            "Redo (Ctrl+Y)",
            Drawing::redo,
        ))
        .child(act(
            "cover-delete",
            Icon::Delete,
            some,
            "Remove the selected part (Delete)",
            Drawing::delete,
        ))
}

fn stage(
    e: &mut CardEditor,
    view: View,
    th: &YeduTheme,
    window: &mut Window,
    cx: &mut Context<CardEditor>,
) -> Stateful<Div> {
    let whole = window.viewport_size();
    let scale = th.ui_scale;
    let hint = 54.0;
    let room = (
        f32::from(whole.width) - (TOOLS + PANEL + 60.0) * scale,
        f32::from(whole.height) - (BAR + hint + 48.0) * scale,
    );
    let wide = e.drawing.as_ref().map_or(1.0, Drawing::wide);
    let w = room.0.min(room.1 * wide).max(120.0);
    let h = w / wide;
    let picture = e.draft.field(Role::Picture);
    let picture = picture.and_then(|f| f.media.iter().find(|m| !m.sound && m.file.is_some()));
    let image = picture.and_then(|m| {
        let (file, svg) = (m.file.clone()?, m.ending == "svg");
        let dots = (w * window.scale_factor()).round() as u32;
        let art = e.art.clone();
        art.update(cx, |a, cx| a.picture(&file, svg, dots, false, cx))
            .0
    });
    let near = 11.0 * scale / h;
    let polygon = view.tool == Tool::Polygon;
    let cursor = if view.tool == Tool::Select {
        CursorStyle::Arrow
    } else {
        CursorStyle::Crosshair
    };
    let place = e.stage.clone();
    div()
        .id("cover-stage")
        .flex_1()
        .min_w_0()
        .h_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(th.sz(16.0))
        .cursor(cursor)
        // Also beside the picture: what begins there begins at its edge.
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |e, ev: &MouseDownEvent, window, cx| {
                e.focus.focus(window);
                window.prevent_default();
                cx.stop_propagation();
                let (x, y) = part(ev.position, place.get());
                let closes = polygon && ev.click_count >= 2;
                e.draw(cx, |d| {
                    if closes {
                        d.close();
                    } else {
                        d.press(x, y, near);
                    }
                });
            }),
        )
        .child(
            div()
                .relative()
                .flex_none()
                .w(px(w))
                .h(px(h))
                .rounded(px(10.0))
                .bg(with_alpha(th.surface1, 0.5))
                .children(image.map(|i| img(i).absolute().size_full().rounded(px(10.0))))
                .child(shapes(e, view, w, h, th, cx)),
        )
        .child(
            div()
                .text_size(rems(12.5 / 16.0))
                .text_color(th.muted)
                .child("Drag over what you want to be asked. Each number is one card."),
        )
}

/// Where on the picture, from 0 to 1.
fn part(at: Point<Pixels>, picture: Bounds<Pixels>) -> (f32, f32) {
    let by = at - picture.origin;
    (
        by.x / picture.size.width.max(px(1.0)),
        by.y / picture.size.height.max(px(1.0)),
    )
}

fn shapes(
    e: &CardEditor,
    view: View,
    w: f32,
    h: f32,
    th: &YeduTheme,
    cx: &mut Context<CardEditor>,
) -> Div {
    let accent = th.mauve;
    let scale = th.ui_scale;
    let place = e.stage.clone();
    let editor = cx.entity().downgrade();
    let mut numbers = div().absolute().size_full();
    for (cover, outline) in view.covers.iter().zip(&view.outlines) {
        let of = |f: fn(&(f32, f32)) -> f32| {
            let all = outline.iter().map(f);
            all.fold((f32::MAX, f32::MIN), |(a, b), v| (a.min(v), b.max(v)))
        };
        let ((l, r), (t, b)) = (of(|p| p.0), of(|p| p.1));
        let (high, wide) = ((b - t) * h, (r - l) * w);
        numbers = numbers.child(
            div()
                .absolute()
                .left(px(l * w))
                .top(px(t * h))
                .w(px(wide))
                .h(px(high))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px((high * 0.6).min(wide * 0.8).clamp(8.0, 22.0 * scale)))
                .line_height(px(high))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(INK))
                .child(cover.number.to_string()),
        );
    }
    let handles = view.handles.clone();
    let ring = move |at: (f32, f32), bounds: Bounds<Pixels>, window: &mut Window| {
        let half = px(5.5 * scale);
        let middle = bounds.origin + point(px(at.0 * w), px(at.1 * h));
        let area = Bounds::new(middle - point(half, half), size(half * 2.0, half * 2.0));
        window.paint_quad(gpui::quad(
            area,
            half,
            gpui::white(),
            px(2.2 * scale),
            accent,
            gpui::BorderStyle::Solid,
        ));
    };
    let below = canvas(
        move |bounds, _, _| place.set(bounds),
        move |bounds, _, window, _| {
            let at = |p: &(f32, f32)| bounds.origin + point(px(p.0 * w), px(p.1 * h));
            let trace = |mut path: PathBuilder, points: &[(f32, f32)], closed: bool| {
                for (i, p) in points.iter().enumerate() {
                    match i {
                        0 => path.move_to(at(p)),
                        _ => path.line_to(at(p)),
                    }
                }
                if closed {
                    path.close();
                }
                path.build().ok()
            };
            let color = |c: u32, a: f32| Hsla {
                a,
                ..Hsla::from(rgb(c))
            };
            for (i, outline) in view.outlines.iter().enumerate() {
                if let Some(p) = trace(PathBuilder::fill(), outline, true) {
                    window.paint_path(p, color(COVER, 0.86));
                }
                let on = view.selected == Some(i);
                let (wide, edge) = if on {
                    (2.6, accent)
                } else {
                    (1.2, color(EDGE, 1.0))
                };
                if let Some(p) = trace(PathBuilder::stroke(px(wide * scale)), outline, true) {
                    window.paint_path(p, edge);
                }
            }
            if view.corners.len() > 1
                && let Some(p) = trace(PathBuilder::stroke(px(2.2 * scale)), &view.corners, false)
            {
                window.paint_path(p, accent);
            }
            for c in &view.corners {
                ring(*c, bounds, window);
            }
            // The mouse may leave the picture while it is down.
            let of = editor.clone();
            window.on_mouse_event(move |ev: &MouseMoveEvent, phase, _, cx| {
                if phase == DispatchPhase::Bubble && ev.pressed_button == Some(MouseButton::Left) {
                    let (x, y) = part(ev.position, bounds);
                    let _ = of.update(cx, |e, cx| {
                        if e.drawing.as_ref().is_some_and(Drawing::busy) {
                            e.draw(cx, |d| d.drag(x, y));
                        }
                    });
                }
            });
            let of = editor.clone();
            window.on_mouse_event(move |ev: &MouseUpEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture && ev.button == MouseButton::Left {
                    let _ = of.update(cx, |e, cx| {
                        if e.drawing.as_ref().is_some_and(Drawing::busy) {
                            e.draw(cx, Drawing::release);
                        }
                    });
                }
            });
        },
    );
    let above = canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            for at in &handles {
                ring(*at, bounds, window);
            }
        },
    );
    div()
        .absolute()
        .size_full()
        .child(below.absolute().size_full())
        .child(numbers)
        .child(above.absolute().size_full())
}

fn panel(
    e: &mut CardEditor,
    th: &YeduTheme,
    window: &mut Window,
    cx: &mut Context<CardEditor>,
) -> Stateful<Div> {
    let all = e.drawing.as_ref().is_some_and(|d| d.all);
    let row = |id: &'static str, label: &'static str, about: Option<&'static str>, on: bool| {
        div()
            .id(id)
            .w_full()
            .px(th.sz(14.0))
            .py(th.sz(10.0))
            .rounded(px(10.0))
            .border_1()
            .border_color(if on { th.mauve } else { th.card_border })
            .cursor(CursorStyle::PointingHand)
            .when(!on, |d| d.hover(|s| s.bg(th.hover_fill)))
            .flex()
            .items_center()
            .gap(th.sz(10.0))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_size(rems(14.0 / 16.0))
                            .font_weight(FontWeight::MEDIUM)
                            .child(label),
                    )
                    .children(about.map(|a| {
                        div()
                            .text_size(rems(12.0 / 16.0))
                            .text_color(th.muted)
                            .child(a)
                    })),
            )
            .child(radio(on, th))
    };
    let header = |e: &CardEditor, name: &str| e.draft.fields.iter().position(|f| f.name == name);
    let (title, extra) = (header(e, "Header"), header(e, "Back Extra"));
    let others: Vec<usize> = (0..e.draft.fields.len())
        .filter(|i| {
            let f = &e.draft.fields[*i];
            let known = Some(*i) == title || Some(*i) == extra || f.role == Role::Picture;
            !known && !(f.text.trim().is_empty() && f.media.is_empty())
        })
        .collect();
    let mut out = div()
        .id("cover-panel")
        .flex_none()
        .w(th.sz(PANEL))
        .h_full()
        .overflow_y_scroll()
        .px(th.sz(20.0))
        .py(th.sz(18.0))
        .bg(th.base)
        .border_l_1()
        .border_color(th.hairline)
        .flex()
        .flex_col()
        .gap(th.sz(10.0));
    if let Some(at) = title {
        out = out.child(text_box(e, at, th, window, cx));
    }
    out = out
        .child(kicker("WHILE ASKING", th.mauve_ink))
        .child(
            row(
                "cover-all",
                "Cover everything",
                Some("The other parts stay hidden, too"),
                all,
            )
            .on_click(cx.listener(|e, _, _, cx| e.draw(cx, |d| d.all = true))),
        )
        .child(
            row("cover-one", "Cover only the asked part", None, !all)
                .on_click(cx.listener(|e, _, _, cx| e.draw(cx, |d| d.all = false))),
        )
        .child(div().h(th.sz(2.0)));
    for at in extra.into_iter().chain(others) {
        out = out.child(text_box(e, at, th, window, cx));
    }
    out = out.child(tags_box(e, th, window, cx));
    if let Some((said, bad)) = &e.said {
        let color = if *bad { th.red_ink } else { th.green_ink };
        out = out.child(
            div()
                .text_size(rems(12.5 / 16.0))
                .text_color(color)
                .child(said.clone()),
        );
    }
    out.child(
        button(
            "cover-other",
            "Another picture",
            Some(Icon::Picture),
            ButtonVariant::Secondary,
            false,
            th,
        )
        .w_full()
        .justify_center()
        .on_click(cx.listener(|e, _, _, cx| {
            let of = e.draft.fields.iter().position(|f| f.role == Role::Picture);
            let to = To {
                field: of,
                ..To::default()
            };
            e.choose_files(false, to, cx);
        })),
    )
}

pub fn radio(on: bool, th: &YeduTheme) -> Div {
    div()
        .flex_none()
        .size(th.sz(20.0))
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .when(on, |d| {
            d.bg(th.mauve)
                .child(div().size(th.sz(8.0)).rounded_full().bg(th.on_accent))
        })
        .when(!on, |d| d.border_2().border_color(th.muted))
}

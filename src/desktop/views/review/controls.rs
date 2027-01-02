//! "Controller and keys" modal (`docs/review-mockups/controls.png`).

use crate::app::YeduApp;
use crate::components::{ButtonVariant, button, icon_button, keycap, tip};
use crate::icons::Icon;
use crate::theme::{YeduTheme, with_alpha};
use gpui::{
    Bounds, Context, CursorStyle, Div, FontWeight, Hsla, MouseButton, PathBuilder, Stateful,
    canvas, div, fill, point, prelude::*, px, rems, size,
};
use hanstat_review::controls::{Action, ControllerMap, PadButton};
use std::time::Duration;

pub fn render(
    app: &YeduApp,
    th: &YeduTheme,
    window: &gpui::Window,
    cx: &mut Context<YeduApp>,
) -> Stateful<Div> {
    let rules = app
        .review
        .summary
        .as_ref()
        .map(|s| s.rules.clone())
        .unwrap_or_default();
    let map = &rules.controller;
    let four = rules.four;
    let connected = app.review.controller_name.as_deref();
    let listening = app.review.controls_listen;
    let recent = app
        .review
        .controller_last
        .filter(|(_, at)| at.elapsed() < Duration::from_millis(1200))
        .map(|(b, _)| b);

    let subtitle = if let Some(action) = listening {
        format!(
            "Press any button on your controller for \"{}\". Press Esc to cancel.",
            action.label()
        )
    } else if let Some(name) = connected {
        format!("{name} connected. Press a button here to find its row.")
    } else {
        "No controller connected. Connect one to test or change its buttons.".to_owned()
    };

    let highlighted_button = listening.map(|a| map.button_for(a)).or(recent);

    let diagram = gamepad_diagram(highlighted_button, th);

    let mut rows = div()
        .flex_1()
        .min_w(th.sz(240.0))
        .max_w_full()
        .flex()
        .flex_col()
        .gap(px(4.0));
    let mut actions: Vec<Action> = Action::MODAL_ROWS.to_vec();
    if four {
        actions.splice(2..2, Action::FOUR_BUTTON_ROWS);
    }

    for (idx, action) in actions.into_iter().enumerate() {
        let btn = map.button_for(action);
        let is_listening = listening == Some(action);
        let is_pressed = !is_listening && recent == Some(btn);
        let key_str = action
            .key_id()
            .map(|id| app.shortcut_combo(id))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| action.key_hint().to_owned());

        let btn_pill = div()
            .id(("ctrl-bind", idx))
            .px(px(10.0))
            .py(px(4.0))
            .rounded(px(7.0))
            .border_1()
            .border_color(if is_listening || is_pressed {
                th.mauve
            } else {
                th.card_border
            })
            .bg(if is_listening {
                with_alpha(th.mauve, if th.dark { 0.24 } else { 0.16 })
            } else if is_pressed {
                with_alpha(th.green, if th.dark { 0.22 } else { 0.14 })
            } else {
                th.surface0
            })
            .hover(|s| s.bg(th.hover_fill))
            .cursor(CursorStyle::PointingHand)
            .text_size(rems(12.5 / 16.0))
            .font_weight(FontWeight::MEDIUM)
            .text_color(if is_listening { th.mauve_ink } else { th.text })
            .child(if is_listening {
                "Press button…"
            } else {
                btn.label()
            })
            .on_click(cx.listener(move |app, _, _, cx| {
                app.review.controls_listen = if app.review.controls_listen == Some(action) {
                    None
                } else {
                    Some(action)
                };
                cx.notify();
            }));

        rows = rows.child(
            div()
                .w_full()
                .px(px(10.0))
                .py(px(7.0))
                .rounded(px(9.0))
                .when(is_pressed || is_listening, |d| {
                    d.bg(with_alpha(th.mauve, if th.dark { 0.12 } else { 0.08 }))
                })
                .flex()
                .items_center()
                .gap(px(10.0))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(rems(13.5 / 16.0))
                        .text_color(th.text)
                        .truncate()
                        .child(action.label()),
                )
                .child(btn_pill)
                .child(keycap(key_str, th)),
        );
    }

    let modal = div()
        .w(th.sz(760.0))
        .max_w_full()
        .max_h_full()
        .rounded(px(18.0))
        .bg(th.base)
        .border_1()
        .border_color(th.popover_border)
        .shadow(th.popover_shadow())
        .p(th.sz(26.0))
        .flex()
        .flex_col()
        .gap(th.sz(18.0))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(
            div()
                .flex_none()
                .flex()
                .items_start()
                .justify_between()
                .gap(px(12.0))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .child(
                            div()
                                .text_size(rems(20.0 / 16.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(th.text)
                                .child("Controller and keys"),
                        )
                        .child(
                            div()
                                .text_size(rems(13.5 / 16.0))
                                .text_color(if listening.is_some() {
                                    th.mauve_ink
                                } else {
                                    th.muted
                                })
                                .child(subtitle),
                        ),
                )
                .child(
                    icon_button("ctrl-close", Icon::Close, false, None, th)
                        .tooltip(tip("Close (Esc)", th.dark))
                        .on_click(cx.listener(|app, _, _, cx| app.close_review_controls(cx))),
                ),
        )
        .child(
            div()
                .id("ctrl-body-scroll")
                .flex_auto()
                .min_h_0()
                .overflow_y_scroll()
                .w_full()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_center()
                .gap(th.sz(26.0))
                .child(diagram)
                .child(rows),
        )
        .child(
            div()
                .flex_none()
                .w_full()
                .pt(px(4.0))
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    button(
                        "ctrl-reset",
                        "Reset",
                        Some(Icon::Refresh),
                        ButtonVariant::Ghost,
                        false,
                        th,
                    )
                    .on_click(cx.listener(|app, _, _, cx| {
                        app.review.controls_listen = None;
                        app.change_rules(|r| r.controller = ControllerMap::default(), cx);
                        app.push_toast("Controller buttons reset", cx);
                    })),
                )
                .child(
                    button("ctrl-done", "Done", None, ButtonVariant::Primary, false, th)
                        .on_click(cx.listener(|app, _, _, cx| app.close_review_controls(cx))),
                ),
        );

    let (modal, anchored_pos) = crate::views::modals::apply_modal_resize(
        modal.max_h_full().overflow_hidden(),
        crate::app::ResizableModal::ReviewControls,
        app,
        window,
        th,
        cx,
    );

    crate::views::modals::bind_modal_resize_scrim(
        div()
            .id("review-controls-overlay")
            .absolute()
            .inset_0()
            .occlude()
            .bg(th.scrim)
            .flex()
            .items_center()
            .justify_center()
            .p(th.sz(24.0)),
        app,
        cx,
    )
    .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
    .on_mouse_down(
        MouseButton::Left,
        cx.listener(|this, _, _, _| {
            this.modal_scrim_down = this.modal_resize_drag.is_none();
        }),
    )
    .on_click(cx.listener(|app, _, _, cx| {
        if std::mem::take(&mut app.modal_scrim_down) {
            app.reset_modal_pos(crate::app::ResizableModal::ReviewControls);
            app.close_review_controls(cx);
        }
    }))
    .child(modal.when_some(anchored_pos, |d, [x, y]| {
        d.absolute().left(th.sz(x)).top(th.sz(y))
    }))
}

/// Stylized gamepad outline with colored A/B/X/Y + D-pad + sticks (`controls.png`).
fn gamepad_diagram(active: Option<PadButton>, th: &YeduTheme) -> Div {
    let w = 260.0 * th.ui_scale;
    let h = 175.0 * th.ui_scale;
    let outline = with_alpha(th.subtext1, 0.75);
    let fill_pad = with_alpha(th.surface0, 0.7);
    let accent = th.mauve;
    let (c_a, c_b, c_x, c_y) = (th.green, th.red, th.blue, th.yellow);
    let on_dark = th.crust;

    let draw = canvas(
        |_, _, _| {},
        move |b, (), window, _| {
            let pt =
                |x: f32, y: f32| point(b.left() + b.size.width * x, b.top() + b.size.height * y);

            // Gamepad silhouette contour.
            let pts = [
                (0.24, 0.16),
                (0.76, 0.16),
                (0.88, 0.25),
                (0.95, 0.54),
                (0.92, 0.84),
                (0.82, 0.92),
                (0.70, 0.78),
                (0.62, 0.70),
                (0.38, 0.70),
                (0.30, 0.78),
                (0.18, 0.92),
                (0.08, 0.84),
                (0.05, 0.54),
                (0.12, 0.25),
                (0.24, 0.16),
            ];
            let mut body = PathBuilder::stroke(px(1.8));
            body.move_to(pt(pts[0].0, pts[0].1));
            for &(x, y) in &pts[1..] {
                body.line_to(pt(x, y));
            }
            if let Ok(path) = body.build() {
                window.paint_path(path, outline);
            }

            // LB / RB shoulder bars.
            let paint_shoulder = |x0: f32, x1: f32, lit: bool, window: &mut gpui::Window| {
                let p0 = pt(x0, 0.08);
                let p1 = pt(x1, 0.13);
                let rect = Bounds::new(p0, size(p1.x - p0.x, p1.y - p0.y));
                let col = if lit { accent } else { fill_pad };
                window.paint_quad(fill(rect, col).corner_radii(px(4.0)));
            };
            paint_shoulder(0.16, 0.34, active == Some(PadButton::Lb), window);
            paint_shoulder(0.66, 0.84, active == Some(PadButton::Rb), window);

            // Left stick & Right stick circles.
            let paint_circle =
                |cx_f: f32, cy_f: f32, r_px: f32, col: Hsla, window: &mut gpui::Window| {
                    let c = pt(cx_f, cy_f);
                    let r = px(r_px);
                    let rect = Bounds::new(point(c.x - r, c.y - r), size(r * 2.0, r * 2.0));
                    window.paint_quad(fill(rect, col).corner_radii(r));
                };
            paint_circle(
                0.24,
                0.38,
                16.0,
                if active == Some(PadButton::LeftStick) {
                    with_alpha(accent, 0.45)
                } else {
                    fill_pad
                },
                window,
            );
            paint_circle(
                0.62,
                0.56,
                16.0,
                if active == Some(PadButton::RightStick) {
                    with_alpha(accent, 0.45)
                } else {
                    fill_pad
                },
                window,
            );

            // D-pad cross.
            let dpad_lit = matches!(
                active,
                Some(
                    PadButton::DpadLeft
                        | PadButton::DpadUp
                        | PadButton::DpadRight
                        | PadButton::DpadDown
                )
            );
            let dcol = if dpad_lit { accent } else { fill_pad };
            let dc = pt(0.36, 0.56);
            let arm = px(15.0);
            let thick = px(5.5);
            window.paint_quad(
                fill(
                    Bounds::new(
                        point(dc.x - arm, dc.y - thick),
                        size(arm * 2.0, thick * 2.0),
                    ),
                    dcol,
                )
                .corner_radii(px(3.0)),
            );
            window.paint_quad(
                fill(
                    Bounds::new(
                        point(dc.x - thick, dc.y - arm),
                        size(thick * 2.0, arm * 2.0),
                    ),
                    dcol,
                )
                .corner_radii(px(3.0)),
            );

            // View & Menu center buttons.
            paint_circle(
                0.45,
                0.38,
                5.5,
                if active == Some(PadButton::View) {
                    accent
                } else {
                    fill_pad
                },
                window,
            );
            paint_circle(
                0.55,
                0.38,
                5.5,
                if active == Some(PadButton::Menu) {
                    accent
                } else {
                    fill_pad
                },
                window,
            );

            // Colored face buttons (A/B/X/Y).
            for (btn, x, y, col) in [
                (PadButton::Y, 0.76, 0.28, c_y),
                (PadButton::X, 0.69, 0.39, c_x),
                (PadButton::B, 0.83, 0.39, c_b),
                (PadButton::A, 0.76, 0.50, c_a),
            ] {
                let lit = active == Some(btn);
                paint_circle(x, y, if lit { 13.0 } else { 10.5 }, col, window);
                if lit {
                    paint_circle(x, y, 4.0, on_dark, window);
                }
            }
        },
    );

    let badge = |label: &'static str, x: f32, y: f32| {
        div()
            .absolute()
            .left(px(w * x - 10.0))
            .top(px(h * y - 10.0))
            .size(px(20.0))
            .flex()
            .items_center()
            .justify_center()
            .text_size(rems(10.5 / 16.0))
            .font_weight(FontWeight::BOLD)
            .text_color(th.crust)
            .child(label)
    };

    div()
        .relative()
        .flex_none()
        .w(px(w))
        .h(px(h))
        .child(draw.size_full())
        .child(badge("Y", 0.76, 0.28))
        .child(badge("X", 0.69, 0.39))
        .child(badge("B", 0.83, 0.39))
        .child(badge("A", 0.76, 0.50))
}

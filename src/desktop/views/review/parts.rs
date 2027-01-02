//! What the windows of Review are made of.

use crate::app::YeduApp;
use crate::components::{icon_button, toggle_switch};
use crate::icons::{Icon, icon};
use crate::text_input::TextInput;
use crate::theme::{YeduTheme, with_alpha};
use gpui::{
    AnimationExt, AnyView, Bounds, Context, CursorStyle, Div, ElementId, Entity, FocusHandle,
    FontWeight, MouseButton, MouseDownEvent, MouseMoveEvent, Pixels, SharedString, Stateful,
    Window, anchored, canvas, deferred, div, prelude::*, px, relative, rems,
};
use std::cell::Cell;
use std::rc::Rc;

/// A window over the app.
pub fn overlay(app: &YeduApp, view: AnyView, cx: &mut Context<YeduApp>) -> Stateful<Div> {
    let shown = div().size_full().child(view).with_animation(
        ("review-window", app.modal_epoch),
        crate::motion::editorial(app.reduce_motion),
        |d, t| d.opacity(t),
    );
    crate::views::modals::bind_modal_resize_scrim(
        div()
            .id("review-window-over")
            .occlude()
            .absolute()
            .inset_0()
            .on_scroll_wheel(|_, _, cx| cx.stop_propagation()),
        app,
        cx,
    )
    .child(shown)
}

/// The dark behind a window, and the window in its middle (with resize/move handles
/// and click-outside dismissal).
pub fn behind_modal<T: 'static>(
    root: Stateful<Div>,
    modal_win: Div,
    modal: crate::app::ResizableModal,
    th: &YeduTheme,
    window: &Window,
    cx: &mut Context<T>,
    on_dismiss: impl Fn(&mut T, &mut Context<T>) + 'static,
) -> Stateful<Div> {
    let (resized, anchored_pos) =
        crate::views::modals::apply_modal_resize_window(modal_win, modal, th, window, cx);
    let modal_box = resized
        .when_some(anchored_pos, |d, [x, y]| {
            d.absolute().left(th.sz(x)).top(th.sz(y))
        })
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
    let root_app_down = window.root::<YeduApp>().flatten();
    let root_app_click = root_app_down.clone();
    root.size_full()
        .bg(th.scrim)
        .flex()
        .items_center()
        .justify_center()
        .p(th.sz(24.0))
        .on_mouse_down(MouseButton::Left, move |_, _, cx| {
            if let Some(app) = &root_app_down {
                app.update(cx, |a, _| {
                    a.modal_scrim_down = a.modal_resize_drag.is_none();
                });
            }
        })
        .on_click(cx.listener(move |this, _, _, cx| {
            let allow = root_app_click
                .as_ref()
                .map(|app| app.update(cx, |a, _| std::mem::take(&mut a.modal_scrim_down)))
                .unwrap_or(true);
            if allow {
                on_dismiss(this, cx);
            }
        }))
        .child(modal_box)
}

pub fn dialog(wide: f32, th: &YeduTheme) -> Div {
    div()
        .w(th.sz(wide))
        .max_w_full()
        .max_h_full()
        .rounded(px(14.0))
        .bg(th.base)
        .border_1()
        .border_color(th.popover_border)
        .shadow(th.popover_shadow())
        .flex()
        .flex_col()
}

pub const EDGE: f32 = 26.0;

pub const STEPS: [&str; 3] = ["Source", "Choose", "Import"];

/// Title, what it is about, the steps if there are any, and ✕.
pub fn head<T: 'static>(
    title: impl Into<SharedString>,
    about: impl IntoElement,
    step: Option<usize>,
    th: &YeduTheme,
    window: &Window,
    cx: &mut Context<T>,
    close: impl Fn(&mut T, &mut Context<T>) + 'static,
) -> Div {
    let room = window.viewport_size().width > th.sz(820.0);
    let steps = step.filter(|_| room).map(|now| {
        let mut row = div().flex_none().flex().items_center().gap(th.sz(9.0));
        for (i, name) in STEPS.into_iter().enumerate() {
            if i > 0 {
                row = row.child(div().w(th.sz(26.0)).h(px(1.0)).bg(th.surface2));
            }
            let on = i <= now;
            let mark = div()
                .size(th.sz(20.0))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .text_size(rems(11.0 / 16.0))
                .font_weight(FontWeight::SEMIBOLD)
                .when(on, |d| d.bg(th.mauve).text_color(th.on_accent))
                .when(!on, |d| {
                    d.border_1()
                        .border_color(th.surface2)
                        .text_color(th.subtext1)
                });
            let mark = if i < now {
                mark.child(icon(Icon::Confirm, 11.0, false, th.on_accent))
            } else {
                mark.child((i + 1).to_string())
            };
            let color = if i == now { th.text } else { th.subtext1 };
            row = row.child(mark).child(
                div()
                    .text_size(rems(13.0 / 16.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(color)
                    .child(name),
            );
        }
        row
    });
    let has_steps = steps.is_some();
    let top = div()
        .w_full()
        .flex()
        .items_center()
        .gap(th.sz(14.0))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(rems(21.0 / 16.0))
                .font_weight(FontWeight::SEMIBOLD)
                .child(title.into()),
        )
        .children(steps)
        .child(
            div()
                .when(has_steps, |d| d.flex_1())
                .when(!has_steps, |d| d.flex_none())
                .flex()
                .justify_end()
                .child(
                    icon_button("review-window-close", Icon::Close, false, None, th)
                        .on_click(cx.listener(move |t, _, _, cx| close(t, cx))),
                ),
        );
    div()
        .flex_none()
        .px(th.sz(EDGE))
        .pt(th.sz(20.0))
        .flex()
        .flex_col()
        .gap(th.sz(2.0))
        .child(top)
        .child(
            div()
                .text_size(rems(13.0 / 16.0))
                .text_color(th.subtext1)
                .child(about),
        )
}

/// The part that scrolls.
pub fn body(id: &'static str, th: &YeduTheme) -> Stateful<Div> {
    div()
        .id(id)
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .px(th.sz(EDGE))
        .pt(th.sz(16.0))
        .pb(th.sz(6.0))
}

/// Buttons at the bottom, with something said before them.
pub fn foot(said: impl IntoElement, th: &YeduTheme) -> Div {
    div()
        .flex_none()
        .px(th.sz(EDGE))
        .pt(th.sz(12.0))
        .pb(th.sz(22.0))
        .flex()
        .flex_wrap()
        .items_center()
        .justify_end()
        .gap(th.sz(8.0))
        .child(
            div()
                .flex_1()
                .min_w(th.sz(140.0))
                .pr(th.sz(12.0))
                .text_size(rems(12.5 / 16.0))
                .text_color(th.muted)
                .child(said),
        )
}

pub fn wrong(text: impl Into<SharedString>, th: &YeduTheme) -> Div {
    div().text_color(th.red_ink).child(text.into())
}

pub fn small(text: impl Into<SharedString>, th: &YeduTheme) -> Div {
    div()
        .text_size(rems(12.5 / 16.0))
        .text_color(th.muted)
        .child(text.into())
}

/// A list with a line between its rows.
pub fn rows(th: &YeduTheme) -> Div {
    // Without a width it fills a column, also one that scrolls.
    div()
        .rounded(px(10.0))
        .border_1()
        .border_color(th.card_border)
        .overflow_hidden()
        .flex()
        .flex_col()
}

/// A row of [`rows`].
pub fn row(id: impl Into<ElementId>, first: bool, th: &YeduTheme) -> Stateful<Div> {
    div()
        .id(id)
        .w_full()
        .flex()
        .items_center()
        .gap(th.sz(12.0))
        .px(th.sz(14.0))
        .py(th.sz(9.0))
        .when(!first, |d| d.border_t_1().border_color(th.card_border))
}

/// A name, and something smaller below it.
pub fn named(name: impl Into<SharedString>, below: impl Into<SharedString>, th: &YeduTheme) -> Div {
    let below = below.into();
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .child(
            div()
                .text_size(rems(14.0 / 16.0))
                .font_weight(FontWeight::MEDIUM)
                .child(name.into()),
        )
        .children((!below.is_empty()).then(|| small(below, th)))
}

/// Something to choose: what it is, and the control.
pub fn option(
    name: impl Into<SharedString>,
    below: impl Into<SharedString>,
    control: impl IntoElement,
    th: &YeduTheme,
) -> Div {
    div()
        .w_full()
        .flex()
        .items_center()
        .gap(th.sz(14.0))
        .py(th.sz(10.0))
        .border_b_1()
        .border_color(th.hairline)
        .child(named(name, below, th))
        .child(div().flex_none().child(control))
}

pub fn switch<T: 'static>(
    id: &'static str,
    on: bool,
    th: &YeduTheme,
    cx: &mut Context<T>,
    flip: impl Fn(&mut T, &mut Context<T>) + 'static,
) -> Stateful<Div> {
    toggle_switch(id, on, th).on_click(cx.listener(move |t, _, _, cx| flip(t, cx)))
}

pub fn tick(on: bool, th: &YeduTheme) -> Div {
    div()
        .size(th.sz(19.0))
        .flex_none()
        .rounded(px(5.5))
        .flex()
        .items_center()
        .justify_center()
        .when(on, |d| {
            d.bg(th.mauve)
                .child(icon(Icon::Confirm, 12.0, false, th.on_accent))
        })
        .when(!on, |d| d.border_2().border_color(th.muted))
}

/// Something worth knowing, in a frame.
pub fn info(glyph: Icon, text: impl Into<SharedString>, th: &YeduTheme) -> Div {
    div()
        .flex()
        .items_center()
        .gap(th.sz(13.0))
        .px(th.sz(16.0))
        .py(th.sz(11.0))
        .rounded(px(10.0))
        .bg(with_alpha(th.mauve, if th.dark { 0.11 } else { 0.08 }))
        .border_1()
        .border_color(with_alpha(th.mauve, if th.dark { 0.4 } else { 0.3 }))
        .child(icon(glyph, 17.0, false, th.mauve_ink))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(rems(12.5 / 16.0))
                .text_color(th.subtext1)
                .child(text.into()),
        )
}

pub fn kicker(label: &'static str, th: &YeduTheme) -> Div {
    crate::components::kicker(label, th.mauve_ink)
}

/// `−  10  +`; `set` gets −1 or 1.
pub fn stepper<T: 'static>(
    id: &'static str,
    text: impl Into<SharedString>,
    can: (bool, bool),
    th: &YeduTheme,
    cx: &mut Context<T>,
    set: impl Fn(&mut T, i32, &mut Context<T>) + 'static,
) -> Div {
    let shown = div()
        .min_w(th.sz(34.0))
        .px(th.sz(4.0))
        .text_center()
        .text_size(rems(14.0 / 16.0))
        .font_weight(FontWeight::SEMIBOLD)
        .child(text.into());
    around(id, shown, can, th, cx, set)
}

/// A number from 0 to `MOST` that can be typed.
pub struct Count<T> {
    input: Entity<TextInput>,
    typing: Cell<bool>,
    set: fn(&mut T, u32, &mut Context<T>),
}

const MOST: u32 = 9999;

impl<T: 'static> Count<T> {
    /// Enter and Escape give the keys to `back`.
    pub fn new(
        back: FocusHandle,
        cx: &mut Context<T>,
        set: fn(&mut T, u32, &mut Context<T>),
    ) -> Self {
        let (of, enter, escape) = (cx.weak_entity(), back.clone(), back);
        let input = cx.new(|cx| {
            TextInput::new("", None, cx)
                .on_change(move |text, _, cx| {
                    let digits: String = text.chars().filter(char::is_ascii_digit).collect();
                    // An empty field keeps the number until something is typed.
                    if digits.is_empty() {
                        return;
                    }
                    let n = digits.parse().unwrap_or(MOST).min(MOST);
                    let _ = of.update(cx, |t, cx| {
                        set(t, n, cx);
                        cx.notify();
                    });
                })
                .on_submit(move |_, window, _| enter.focus(window))
                .on_cancel(move |window, _| escape.focus(window))
        });
        Self {
            input,
            typing: Cell::new(false),
            set,
        }
    }

    /// `−  10  +`, for the number as it is `now`.
    pub fn show(
        &self,
        id: &'static str,
        now: u32,
        th: &YeduTheme,
        window: &Window,
        cx: &mut Context<T>,
    ) -> Div {
        let set = self.set;
        let field = self.input.update(cx, |i, cx| {
            let typing = i.is_focused(window);
            let began = typing && !self.typing.replace(typing);
            let text = now.to_string();
            if i.value != text && !(typing && i.value.is_empty()) {
                i.set_value(text);
            } else if began {
                // Ends the press, which would select from there.
                i.set_value(text);
            }
            if began {
                i.select_everything();
            }
            i.render_compact_numeric(th, window, cx).into_any_element()
        });
        self.typing.set(self.input.read(cx).is_focused(window));
        let field = div().w(th.sz(54.0)).child(field);
        around(
            id,
            field,
            (now > 0, now < MOST),
            th,
            cx,
            move |t, by, cx| set(t, now.saturating_add_signed(by).min(MOST), cx),
        )
    }
}

fn around<T: 'static>(
    id: &'static str,
    shown: Div,
    (less, more): (bool, bool),
    th: &YeduTheme,
    cx: &mut Context<T>,
    set: impl Fn(&mut T, i32, &mut Context<T>) + 'static,
) -> Div {
    let set = Rc::new(set);
    let part = |by: i32, which: Icon, on: bool| {
        let set = set.clone();
        let fg = if on { th.text } else { th.overlay0 };
        div()
            .id((id, (by + 1) as usize))
            .size(th.sz(28.0))
            .rounded(px(7.0))
            .flex()
            .items_center()
            .justify_center()
            .child(icon(which, 13.0, false, fg))
            .when(on, |d| {
                d.cursor(CursorStyle::PointingHand)
                    .hover(|s| s.bg(th.hover_fill))
                    .on_click(cx.listener(move |t, _, _, cx| set(t, by, cx)))
            })
    };
    let (minus, plus) = (part(-1, Icon::Remove, less), part(1, Icon::Add, more));
    div()
        .flex()
        .items_center()
        .p(px(2.0))
        .rounded(px(9.0))
        .bg(th.crust)
        .border_1()
        .border_color(th.hairline)
        .child(minus)
        .child(shown)
        .child(plus)
}

/// Click or drag. `at` and what `set` gets go from 0 to 1.
pub fn slider<T: 'static>(
    id: &'static str,
    at: f32,
    th: &YeduTheme,
    cx: &mut Context<T>,
    set: impl Fn(&mut T, f32, &mut Context<T>) + 'static,
) -> Stateful<Div> {
    let at = at.clamp(0.0, 1.0);
    let area = Rc::new(Cell::new(Bounds::<Pixels>::default()));
    let seen = area.clone();
    let set = Rc::new(move |x: Pixels, t: &mut T, cx: &mut Context<T>| {
        let b = area.get();
        // The middle of the knob is under the pointer.
        let wide = f32::from(b.size.width) - KNOB;
        let part = (f32::from(x - b.origin.x) - KNOB / 2.0) / wide.max(1.0);
        set(t, part.clamp(0.0, 1.0), cx);
    });
    let drag = set.clone();
    let line = || div().absolute().top(px(9.0)).h(px(4.0)).rounded_full();
    div()
        .id(id)
        .relative()
        .w(th.sz(190.0))
        .h(px(22.0))
        .cursor(CursorStyle::PointingHand)
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |t, e: &MouseDownEvent, _, cx| set(e.position.x, t, cx)),
        )
        .on_mouse_move(cx.listener(move |t, e: &MouseMoveEvent, _, cx| {
            if e.pressed_button == Some(MouseButton::Left) {
                drag(e.position.x, t, cx);
            }
        }))
        .child(
            canvas(move |b, _, _| seen.set(b), |_, _, _, _| {})
                .absolute()
                .size_full(),
        )
        .child(line().left_0().right_0().bg(th.surface1))
        .child(line().left_0().w(relative(at)).bg(th.mauve))
        .child(
            div()
                .absolute()
                .left_0()
                .right(px(KNOB))
                .top(px((22.0 - KNOB) / 2.0))
                .h(px(KNOB))
                .child(
                    div()
                        .absolute()
                        .left(relative(at))
                        .size(px(KNOB))
                        .rounded_full()
                        .bg(th.mauve),
                ),
        )
}

const KNOB: f32 = 16.0;

/// A window that has lists to choose from; one of them may be open.
pub trait Lists: Sized + 'static {
    fn open(&mut self) -> &mut Option<SharedString>;
}

thread_local! {
    /// Where the open list is scrolled to. Only one is open at a time.
    static LIST: gpui::ScrollHandle = gpui::ScrollHandle::new();
}

/// Shows what is chosen, and opens the list of what can be.
pub fn list<T: Lists>(
    key: SharedString,
    open: bool,
    chosen: impl Into<SharedString>,
    options: Vec<(SharedString, bool)>,
    th: &YeduTheme,
    cx: &mut Context<T>,
    pick: impl Fn(&mut T, usize, &mut Context<T>) + 'static,
) -> Div {
    let at = key.clone();
    let first = options.iter().position(|o| o.1);
    let shown = div()
        .id(key.clone())
        .w_full()
        .h(th.sz(36.0))
        .px(th.sz(12.0))
        .rounded(px(9.0))
        .bg(th.mantle)
        .border_1()
        .border_color(if open { th.mauve } else { th.card_border })
        .flex()
        .items_center()
        .gap(th.sz(8.0))
        .cursor(CursorStyle::PointingHand)
        .hover(|s| s.bg(th.hover_fill))
        .text_size(rems(13.5 / 16.0))
        .child(div().flex_1().min_w_0().truncate().child(chosen.into()))
        .child(icon(Icon::Expand, 11.0, false, th.subtext1))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(cx.listener(move |t, _, _, cx| {
            *t.open() = (!open).then(|| at.clone());
            LIST.with(|l| l.scroll_to_item(first.unwrap_or(0)));
            cx.notify();
        }));
    let out = div().relative().w_full().child(shown);
    if !open {
        return out;
    }
    let pick = Rc::new(pick);
    let mut menu = div()
        .id("review-list")
        .occlude()
        .min_w(th.sz(210.0))
        .max_w(th.sz(340.0))
        .max_h(th.sz(340.0))
        .overflow_y_scroll()
        .track_scroll(&LIST.with(|l| l.clone()))
        .p(th.sz(5.0))
        .rounded(px(11.0))
        .bg(th.popover_bg)
        .border_1()
        .border_color(th.popover_border)
        .shadow(th.popover_shadow())
        .flex()
        .flex_col()
        .on_mouse_down_out(cx.listener(|t: &mut T, _, _, cx| {
            *t.open() = None;
            cx.notify();
        }));
    for (i, (name, on)) in options.into_iter().enumerate() {
        let pick = pick.clone();
        menu = menu.child(
            div()
                .id(("review-list", i))
                .flex_none()
                .h(th.sz(30.0))
                .px(th.sz(10.0))
                .rounded(px(7.0))
                .flex()
                .items_center()
                .gap(th.sz(8.0))
                .cursor(CursorStyle::PointingHand)
                .hover(|s| s.bg(th.hover_fill))
                .text_size(rems(13.0 / 16.0))
                .child(div().flex_1().min_w_0().truncate().child(name))
                .when(on, |d| {
                    d.child(icon(Icon::Confirm, 13.0, false, th.mauve_ink))
                })
                .on_click(cx.listener(move |t, _, _, cx| {
                    *t.open() = None;
                    pick(t, i, cx);
                    cx.notify();
                })),
        );
    }
    let place = anchored().snap_to_window_with_margin(px(8.0)).child(menu);
    out.child(deferred(div().absolute().top(th.sz(40.0)).left_0().child(place)).with_priority(3))
}

//! From-scratch Catppuccin text input (`TextInput`) for GPUI:
//! supports typing, Backspace, Delete, Left/Right/Home/End, Ctrl+A/C/V,
//! leading icon, placeholder text, trailing clear button, and a soft Mauve focus glow.

use crate::icons::{Icon, icon};
use crate::theme::{YeduTheme, with_alpha};
use gpui::{
    ClipboardItem, Context, CursorStyle, FocusHandle, Focusable, KeyDownEvent, MouseButton,
    SharedString, Window, div, prelude::*, px,
};

type ChangeHandler = Box<dyn Fn(&str, &mut Window, &mut Context<TextInput>)>;

pub struct TextInput {
    pub value: String,
    pub placeholder: SharedString,
    pub leading: Option<Icon>,
    focus_handle: FocusHandle,
    cursor_byte: usize,
    select_all: bool,
    on_change: Option<ChangeHandler>,
}

impl TextInput {
    pub fn new(
        placeholder: impl Into<SharedString>,
        leading: Option<Icon>,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            value: String::new(),
            placeholder: placeholder.into(),
            leading,
            focus_handle: cx.focus_handle(),
            cursor_byte: 0,
            select_all: false,
            on_change: None,
        }
    }

    pub fn on_change(
        mut self,
        f: impl Fn(&str, &mut Window, &mut Context<Self>) + 'static,
    ) -> Self {
        self.on_change = Some(Box::new(f));
        self
    }

    pub fn clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.value.is_empty() {
            self.value.clear();
            self.cursor_byte = 0;
            self.select_all = false;
            self.emit_change(window, cx);
            cx.notify();
        }
    }

    fn emit_change(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(cb) = self.on_change.take() {
            cb(&self.value, window, cx);
            self.on_change = Some(cb);
        }
    }

    fn handle_key_down(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = ev.keystroke.key.as_str();
        let mods = &ev.keystroke.modifiers;
        let cmd = mods.control || mods.platform;

        if cmd {
            match key {
                "a" => {
                    self.select_all = !self.value.is_empty();
                    cx.notify();
                    cx.stop_propagation();
                    return;
                }
                "c" => {
                    if !self.value.is_empty() {
                        cx.write_to_clipboard(ClipboardItem::new_string(self.value.clone()));
                    }
                    cx.stop_propagation();
                    return;
                }
                "v" => {
                    if let Some(item) = cx.read_from_clipboard()
                        && let Some(text) = item.text()
                    {
                        let clean: String =
                            text.chars().filter(|c| *c != '\n' && *c != '\r').collect();
                        if !clean.is_empty() {
                            if self.select_all {
                                self.value.clear();
                                self.cursor_byte = 0;
                                self.select_all = false;
                            }
                            self.cursor_byte = self.cursor_byte.min(self.value.len());
                            self.value.insert_str(self.cursor_byte, &clean);
                            self.cursor_byte += clean.len();
                            self.emit_change(window, cx);
                            cx.notify();
                        }
                    }
                    cx.stop_propagation();
                    return;
                }
                _ => return,
            }
        }

        match key {
            "escape" => {
                if !self.value.is_empty() {
                    self.clear(window, cx);
                    cx.stop_propagation();
                }
            }
            "backspace" => {
                if self.select_all {
                    self.value.clear();
                    self.cursor_byte = 0;
                    self.select_all = false;
                    self.emit_change(window, cx);
                    cx.notify();
                } else if self.cursor_byte > 0 {
                    let prev = prev_char_boundary(&self.value, self.cursor_byte);
                    self.value.replace_range(prev..self.cursor_byte, "");
                    self.cursor_byte = prev;
                    self.emit_change(window, cx);
                    cx.notify();
                }
                cx.stop_propagation();
            }
            "delete" => {
                if self.select_all {
                    self.value.clear();
                    self.cursor_byte = 0;
                    self.select_all = false;
                    self.emit_change(window, cx);
                    cx.notify();
                } else if self.cursor_byte < self.value.len() {
                    let next = next_char_boundary(&self.value, self.cursor_byte);
                    self.value.replace_range(self.cursor_byte..next, "");
                    self.emit_change(window, cx);
                    cx.notify();
                }
                cx.stop_propagation();
            }
            "left" => {
                self.select_all = false;
                self.cursor_byte = prev_char_boundary(&self.value, self.cursor_byte);
                cx.notify();
                cx.stop_propagation();
            }
            "right" => {
                self.select_all = false;
                self.cursor_byte = next_char_boundary(&self.value, self.cursor_byte);
                cx.notify();
                cx.stop_propagation();
            }
            "home" => {
                self.select_all = false;
                self.cursor_byte = 0;
                cx.notify();
                cx.stop_propagation();
            }
            "end" => {
                self.select_all = false;
                self.cursor_byte = self.value.len();
                cx.notify();
                cx.stop_propagation();
            }
            _ => {
                if let Some(ch) = &ev.keystroke.key_char
                    && !ch.is_empty()
                    && !ch.chars().any(|c| c.is_control())
                {
                    if self.select_all {
                        self.value.clear();
                        self.cursor_byte = 0;
                        self.select_all = false;
                    }
                    self.cursor_byte = self.cursor_byte.min(self.value.len());
                    self.value.insert_str(self.cursor_byte, ch);
                    self.cursor_byte += ch.len();
                    self.emit_change(window, cx);
                    cx.notify();
                    cx.stop_propagation();
                }
            }
        }
    }

    pub fn render_with_theme(
        &self,
        th: &YeduTheme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let focused = self.focus_handle.is_focused(window);
        let border = if focused { th.mauve } else { th.card_border };
        let empty = self.value.is_empty();

        let text_el = if empty {
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(gpui::rems(13.0 / 16.0))
                .text_color(th.muted)
                .child(self.placeholder.clone())
        } else if self.select_all && focused {
            div().flex_1().min_w_0().flex().items_center().child(
                div()
                    .px(px(2.0))
                    .rounded(px(3.0))
                    .bg(with_alpha(th.mauve, 0.30))
                    .text_size(gpui::rems(13.0 / 16.0))
                    .text_color(th.text)
                    .child(self.value.clone()),
            )
        } else if focused {
            let split = self.cursor_byte.min(self.value.len());
            let before = self.value[..split].to_owned();
            let after = self.value[split..].to_owned();
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .flex()
                .items_center()
                .text_size(gpui::rems(13.0 / 16.0))
                .text_color(th.text)
                .child(before)
                .child(div().w(px(1.5)).h(px(15.0)).rounded_full().bg(th.mauve))
                .child(after)
        } else {
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(gpui::rems(13.0 / 16.0))
                .text_color(th.text)
                .child(self.value.clone())
        };

        div()
            .id("yedu-text-input")
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::handle_key_down))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.focus_handle.focus(window);
                    this.cursor_byte = this.value.len();
                    this.select_all = false;
                    cx.notify();
                    cx.stop_propagation();
                }),
            )
            .w_full()
            .h(th.sz(32.0))
            .px(th.sz(10.0))
            .rounded(px(8.0))
            .bg(th.crust)
            .border_1()
            .border_color(border)
            .flex()
            .items_center()
            .gap(px(8.0))
            .cursor(CursorStyle::IBeam)
            .when_some(self.leading, |d, ic| {
                d.child(icon(
                    ic,
                    14.0,
                    false,
                    if focused { th.mauve_ink } else { th.muted },
                ))
            })
            .child(text_el)
            .when(!empty, |d| {
                d.child(
                    div()
                        .id("text-input-clear")
                        .w(px(18.0))
                        .h(px(18.0))
                        .rounded_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor(CursorStyle::PointingHand)
                        .hover(|s| s.bg(th.hover_fill))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.clear(window, cx);
                        }))
                        .child(icon(Icon::X, 11.0, false, th.muted)),
                )
            })
    }
}

impl Focusable for TextInput {
    fn focus_handle(&self, _cx: &gpui::App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for TextInput {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let th = YeduTheme::mocha();
        self.render_with_theme(&th, window, cx).into_any_element()
    }
}

fn prev_char_boundary(s: &str, idx: usize) -> usize {
    let mut i = idx.min(s.len());
    if i == 0 {
        return 0;
    }
    i -= 1;
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

fn next_char_boundary(s: &str, idx: usize) -> usize {
    let mut i = idx.min(s.len());
    if i >= s.len() {
        return s.len();
    }
    i += 1;
    while i < s.len() && !s.is_char_boundary(i) {
        i += 1;
    }
    i
}

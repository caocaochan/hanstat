//! From-scratch Catppuccin text input (`TextInput`) for GPUI:
//! supports full OS IME composition (Chinese Pinyin, Korean Hangul, Japanese),
//! Backspace, Delete, Left/Right/Home/End, Ctrl+A/C/V, leading icon,
//! placeholder text, trailing clear button, and a soft Mauve focus glow.

use crate::icons::{Icon, icon};
use crate::theme::{YeduTheme, with_alpha};
use gpui::{
    App, Bounds, ClipboardItem, Context, CursorStyle, Element, ElementId, ElementInputHandler,
    Entity, EntityInputHandler, FocusHandle, Focusable, GlobalElementId, InspectorElementId,
    IntoElement, KeyDownEvent, LayoutId, MouseButton, Pixels, Point, SharedString, Style,
    UTF16Selection, Window, div, point, prelude::*, px, size,
};
use std::ops::Range;

type ChangeHandler = Box<dyn Fn(&str, &mut Window, &mut Context<TextInput>)>;

pub struct TextInput {
    pub value: String,
    pub placeholder: SharedString,
    pub leading: Option<Icon>,
    focus_handle: FocusHandle,
    cursor_byte: usize,
    select_all: bool,
    marked_range: Option<Range<usize>>,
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
            marked_range: None,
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

    pub fn set_value(&mut self, value: impl Into<String>) {
        self.value = value.into();
        self.cursor_byte = self.value.len();
        self.select_all = false;
        self.marked_range = None;
    }

    pub fn focus(&self, window: &mut Window) {
        self.focus_handle.focus(window);
    }

    pub fn clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.value.is_empty() || self.marked_range.is_some() {
            self.value.clear();
            self.cursor_byte = 0;
            self.select_all = false;
            self.marked_range = None;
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

    fn offset_from_utf16(&self, offset: usize) -> usize {
        let mut utf8_offset = 0;
        let mut utf16_count = 0;
        for ch in self.value.chars() {
            if utf16_count >= offset {
                break;
            }
            utf16_count += ch.len_utf16();
            utf8_offset += ch.len_utf8();
        }
        utf8_offset
    }

    fn offset_to_utf16(&self, offset: usize) -> usize {
        let clamped = clamp_char_boundary(&self.value, offset);
        self.value[..clamped].encode_utf16().count()
    }

    fn range_to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_to_utf16(range.start)..self.offset_to_utf16(range.end)
    }

    fn range_from_utf16(&self, range_utf16: &Range<usize>) -> Range<usize> {
        self.offset_from_utf16(range_utf16.start)..self.offset_from_utf16(range_utf16.end)
    }

    fn handle_key_down(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // While an OS IME composition is active, let the IME handle editing keys.
        if self.marked_range.is_some() {
            return;
        }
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
                            self.cursor_byte = clamp_char_boundary(&self.value, self.cursor_byte);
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
                    let cur = clamp_char_boundary(&self.value, self.cursor_byte);
                    let prev = prev_char_boundary(&self.value, cur);
                    self.value.replace_range(prev..cur, "");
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
                    let cur = clamp_char_boundary(&self.value, self.cursor_byte);
                    let next = next_char_boundary(&self.value, cur);
                    self.value.replace_range(cur..next, "");
                    self.cursor_byte = cur;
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
            // Printable keys intentionally propagate so GPUI calls OS TranslateMessage / IME
            // and dispatches final or composed text through `EntityInputHandler`.
            _ => {}
        }
    }

    pub fn render_with_theme(
        &self,
        th: &YeduTheme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        self.render_inner(th, window, cx, false)
    }

    /// Compact single-line numeric input (26px tall, centered text, no trailing clear button)
    /// for inline numeric settings in Reader `Aa`, Dictionary timings, and Reading Path.
    pub fn render_compact_numeric(
        &self,
        th: &YeduTheme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        self.render_inner(th, window, cx, true)
    }

    fn render_inner(
        &self,
        th: &YeduTheme,
        window: &Window,
        cx: &mut Context<Self>,
        compact: bool,
    ) -> impl IntoElement {
        let focused = self.focus_handle.is_focused(window);
        let border = if focused { th.mauve } else { th.card_border };
        let empty = self.value.is_empty();
        let text_sz = if compact {
            gpui::rems(12.0 / 16.0)
        } else {
            gpui::rems(13.0 / 16.0)
        };

        let text_el = if empty {
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .when(compact, |d| d.text_center())
                .text_size(text_sz)
                .text_color(th.muted)
                .child(self.placeholder.clone())
        } else if self.select_all && focused {
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .when(compact, |d| d.justify_center())
                .child(
                    div()
                        .px(px(2.0))
                        .rounded(px(3.0))
                        .bg(with_alpha(th.mauve, 0.30))
                        .text_size(text_sz)
                        .text_color(th.text)
                        .child(self.value.clone()),
                )
        } else if focused {
            if let Some(mr) = &self.marked_range {
                let s = clamp_char_boundary(&self.value, mr.start);
                let e = clamp_char_boundary(&self.value, mr.end).max(s);
                let before = self.value[..s].to_owned();
                let marked = self.value[s..e].to_owned();
                let after = self.value[e..].to_owned();
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .flex()
                    .items_center()
                    .when(compact, |d| d.justify_center())
                    .text_size(text_sz)
                    .text_color(th.text)
                    .child(before)
                    .child(
                        div()
                            .bg(with_alpha(th.mauve, 0.16))
                            .border_b_1()
                            .border_color(th.mauve)
                            .child(marked),
                    )
                    .child(div().w(px(1.5)).h(th.sz(14.0)).rounded_full().bg(th.mauve))
                    .child(after)
            } else {
                let split = clamp_char_boundary(&self.value, self.cursor_byte);
                let before = self.value[..split].to_owned();
                let after = self.value[split..].to_owned();
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .flex()
                    .items_center()
                    .when(compact, |d| d.justify_center())
                    .text_size(text_sz)
                    .text_color(th.text)
                    .child(before)
                    .child(div().w(px(1.5)).h(th.sz(14.0)).rounded_full().bg(th.mauve))
                    .child(after)
            }
        } else {
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .when(compact, |d| d.text_center())
                .text_size(text_sz)
                .text_color(th.text)
                .child(self.value.clone())
        };

        div()
            .id(if compact {
                "yedu-num-input"
            } else {
                "yedu-text-input"
            })
            .relative()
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
            .h(if compact { th.sz(26.0) } else { th.sz(32.0) })
            .px(if compact { th.sz(6.0) } else { th.sz(10.0) })
            .rounded(if compact { px(6.0) } else { px(8.0) })
            .bg(th.crust)
            .border_1()
            .border_color(border)
            .flex()
            .items_center()
            .gap(th.sz(8.0))
            .cursor(CursorStyle::IBeam)
            .child(TextInputImeBridge {
                entity: cx.entity().clone(),
                focus_handle: self.focus_handle.clone(),
            })
            .when_some(self.leading.filter(|_| !compact), |d, ic| {
                d.child(icon(
                    ic,
                    14.0,
                    false,
                    if focused { th.mauve_ink } else { th.muted },
                ))
            })
            .child(text_el)
            .when(!compact && !empty, |d| {
                d.child(
                    div()
                        .id("text-input-clear")
                        .w(th.sz(18.0))
                        .h(th.sz(18.0))
                        .flex_none()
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

/// Zero-visual overlay element that registers `ElementInputHandler` with GPUI on paint so
/// Windows/macOS/Linux IMEs (Pinyin, Hangul, Kana) compose and commit directly into `TextInput`.
struct TextInputImeBridge {
    entity: Entity<TextInput>,
    focus_handle: FocusHandle,
}

impl IntoElement for TextInputImeBridge {
    type Element = Self;
    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for TextInputImeBridge {
    type RequestLayoutState = ();
    type PrepaintState = ();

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
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let style = Style {
            position: gpui::Position::Absolute,
            inset: gpui::Edges::all(px(0.0).into()),
            ..Default::default()
        };
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _req: &mut Self::RequestLayoutState,
        _window: &mut Window,
        _cx: &mut App,
    ) {
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _req: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        window.handle_input(
            &self.focus_handle,
            ElementInputHandler::new(bounds, self.entity.clone()),
            cx,
        );
    }
}

impl EntityInputHandler for TextInput {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        adjusted_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.range_from_utf16(&range_utf16);
        adjusted_range.replace(self.range_to_utf16(&range));
        Some(self.value[range].to_owned())
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let range = if self.select_all && !self.value.is_empty() {
            0..self.offset_to_utf16(self.value.len())
        } else {
            let cur = self.offset_to_utf16(self.cursor_byte);
            cur..cur
        };
        Some(UTF16Selection {
            range,
            reversed: false,
        })
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        self.marked_range.as_ref().map(|r| self.range_to_utf16(r))
    }

    fn unmark_text(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if self.marked_range.take().is_some() {
            cx.notify();
        }
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range_utf16
            .as_ref()
            .map(|r| self.range_from_utf16(r))
            .or_else(|| self.marked_range.take())
            .unwrap_or_else(|| {
                if self.select_all {
                    0..self.value.len()
                } else {
                    let cur = clamp_char_boundary(&self.value, self.cursor_byte);
                    cur..cur
                }
            });
        let clean: String = new_text
            .chars()
            .filter(|c| !c.is_control() && *c != '\n' && *c != '\r')
            .collect();
        self.select_all = false;
        self.marked_range = None;
        self.value.replace_range(range.clone(), &clean);
        self.cursor_byte = range.start + clean.len();
        self.emit_change(window, cx);
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range_utf16
            .as_ref()
            .map(|r| self.range_from_utf16(r))
            .or_else(|| self.marked_range.take())
            .unwrap_or_else(|| {
                if self.select_all {
                    0..self.value.len()
                } else {
                    let cur = clamp_char_boundary(&self.value, self.cursor_byte);
                    cur..cur
                }
            });
        let clean: String = new_text
            .chars()
            .filter(|c| !c.is_control() && *c != '\n' && *c != '\r')
            .collect();
        self.select_all = false;
        self.value.replace_range(range.clone(), &clean);
        if clean.is_empty() {
            self.marked_range = None;
            self.cursor_byte = range.start;
        } else {
            self.marked_range = Some(range.start..range.start + clean.len());
            self.cursor_byte = new_selected_range_utf16
                .map(|r| {
                    let base_u16 = self.offset_to_utf16(range.start);
                    self.offset_from_utf16(base_u16 + r.end)
                })
                .unwrap_or(range.start + clean.len());
        }
        self.emit_change(window, cx);
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        element_bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let byte_pos = self.offset_from_utf16(range_utf16.start);
        let char_count = self.value[..clamp_char_boundary(&self.value, byte_pos)]
            .chars()
            .count();
        let pad_x = if self.leading.is_some() { 30.0 } else { 10.0 };
        let approx_x = (pad_x + char_count as f32 * 8.0)
            .min((f32::from(element_bounds.size.width) - 12.0).max(pad_x));
        Some(Bounds::new(
            point(
                element_bounds.origin.x + px(approx_x),
                element_bounds.origin.y,
            ),
            size(px(2.0), element_bounds.size.height),
        ))
    }

    fn character_index_for_point(
        &mut self,
        _point: Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        Some(self.offset_to_utf16(self.cursor_byte))
    }
}

impl Focusable for TextInput {
    fn focus_handle(&self, _cx: &gpui::App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for TextInput {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = (f32::from(window.rem_size()) / 16.0).clamp(0.75, 1.50);
        let th = YeduTheme::mocha().with_scale(scale);
        self.render_with_theme(&th, window, cx).into_any_element()
    }
}

fn clamp_char_boundary(s: &str, idx: usize) -> usize {
    let mut i = idx.min(s.len());
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

fn prev_char_boundary(s: &str, idx: usize) -> usize {
    let mut i = clamp_char_boundary(s, idx);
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
    let mut i = clamp_char_boundary(s, idx);
    if i >= s.len() {
        return s.len();
    }
    i += 1;
    while i < s.len() && !s.is_char_boundary(i) {
        i += 1;
    }
    i
}

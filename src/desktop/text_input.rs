//! From-scratch Catppuccin text input (`TextInput`) for GPUI:
//! supports full OS IME composition (Chinese Pinyin, Korean Hangul, Japanese),
//! GPUI `ShapedLine` rendering with horizontal scroll, mouse click-to-place-caret,
//! click-and-drag range selection, double-click word / triple-click select-all,
//! Shift+Arrow/Home/End and Ctrl+Arrow/Backspace/Delete, Ctrl+A/C/X/V, leading icon,
//! placeholder text, trailing clear button, and a soft Mauve focus glow.

use crate::icons::{Icon, icon};
use crate::theme::{YeduTheme, with_alpha};
use gpui::{
    App, Bounds, ClipboardItem, ContentMask, Context, Corners, CursorStyle, DispatchPhase, Element,
    ElementId, ElementInputHandler, Entity, EntityInputHandler, FocusHandle, Focusable,
    GlobalElementId, Hsla, InspectorElementId, IntoElement, KeyDownEvent, LayoutId, LineLayout,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PaintQuad, Pixels, Point,
    ShapedLine, SharedString, Style, TextRun, UTF16Selection, UnderlineStyle, Window, div, fill,
    point, prelude::*, px, relative, size,
};
use std::ops::Range;

#[path = "text_input/area.rs"]
mod area;
use unicode_segmentation::UnicodeSegmentation;

type ChangeHandler = Box<dyn Fn(&str, &mut Window, &mut Context<TextInput>)>;
type KeyHandler = Box<dyn Fn(&mut Window, &mut Context<TextInput>)>;
type PasteHandler = Box<dyn Fn(&ClipboardItem, &mut Window, &mut Context<TextInput>) -> bool>;

pub struct TextInput {
    pub value: String,
    pub placeholder: SharedString,
    pub leading: Option<Icon>,
    /// As high as the buttons of a page.
    pub tall: bool,
    /// What a number counts, after it.
    pub unit: SharedString,
    /// Several lines, and this many before the box scrolls.
    pub lines: Option<usize>,
    area: area::Laid,
    /// Shown at the end while the field is at rest.
    pub trailing: Option<Icon>,
    focus_handle: FocusHandle,
    selected_range: Range<usize>,
    selection_reversed: bool,
    marked_range: Option<Range<usize>>,
    last_layout: Option<ShapedLine>,
    last_bounds: Option<Bounds<Pixels>>,
    scroll_x: Pixels,
    last_text_origin_x: Pixels,
    is_selecting: bool,
    on_change: Option<ChangeHandler>,
    /// Enter, with the value.
    on_submit: Option<ChangeHandler>,
    /// Escape: replaces clearing the value.
    on_cancel: Option<KeyHandler>,
    /// Takes what isn't text.
    on_paste: Option<PasteHandler>,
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
            tall: false,
            unit: Default::default(),
            lines: None,
            area: area::Laid::default(),
            trailing: None,
            focus_handle: cx.focus_handle(),
            selected_range: 0..0,
            selection_reversed: false,
            marked_range: None,
            last_layout: None,
            last_bounds: None,
            scroll_x: px(0.0),
            last_text_origin_x: px(0.0),
            is_selecting: false,
            on_change: None,
            on_submit: None,
            on_cancel: None,
            on_paste: None,
        }
    }

    #[allow(dead_code)]
    pub fn on_submit(
        mut self,
        f: impl Fn(&str, &mut Window, &mut Context<Self>) + 'static,
    ) -> Self {
        self.on_submit = Some(Box::new(f));
        self
    }

    #[allow(dead_code)]
    pub fn on_cancel(mut self, f: impl Fn(&mut Window, &mut Context<Self>) + 'static) -> Self {
        self.on_cancel = Some(Box::new(f));
        self
    }

    /// Asked before text is pasted; `true` when it took what was copied.
    pub fn on_paste(
        mut self,
        f: impl Fn(&ClipboardItem, &mut Window, &mut Context<Self>) -> bool + 'static,
    ) -> Self {
        self.on_paste = Some(Box::new(f));
        self
    }

    /// Bytes that are selected, or where the cursor is.
    pub fn selection(&self) -> Range<usize> {
        self.clamped_selection()
    }

    pub fn select(&mut self, range: Range<usize>) {
        self.move_to(range.start);
        self.select_to(range.end);
    }

    pub fn is_focused(&self, window: &Window) -> bool {
        self.focus_handle.is_focused(window)
    }

    /// Text from elsewhere as it may stand here.
    fn clean(&self, text: &str) -> String {
        if self.lines.is_none() {
            return text.chars().filter(|c| !c.is_control()).collect();
        }
        let text = text.replace("\r\n", "\n").replace(['\r', '\u{2028}'], "\n");
        let text = text.replace('\t', " ");
        text.chars()
            .filter(|c| *c == '\n' || !c.is_control())
            .collect()
    }

    /// Select the whole value, so typing replaces it.
    #[allow(dead_code)]
    pub fn select_everything(&mut self) {
        self.select_all();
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
        let len = self.value.len();
        self.selected_range = len..len;
        self.selection_reversed = false;
        self.marked_range = None;
        self.last_layout = None;
        self.scroll_x = px(0.0);
        self.is_selecting = false;
    }

    pub fn focus(&self, window: &mut Window) {
        self.focus_handle.focus(window);
    }

    pub fn is_composing(&self) -> bool {
        self.marked_range.is_some()
    }

    pub fn clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.value.is_empty() || self.marked_range.is_some() {
            self.value.clear();
            self.selected_range = 0..0;
            self.selection_reversed = false;
            self.marked_range = None;
            self.last_layout = None;
            self.scroll_x = px(0.0);
            self.is_selecting = false;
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

    fn clamped_selection(&self) -> Range<usize> {
        let s = clamp_char_boundary(&self.value, self.selected_range.start);
        let e = clamp_char_boundary(&self.value, self.selected_range.end).max(s);
        s..e
    }

    fn cursor_offset(&self) -> usize {
        let sel = self.clamped_selection();
        if self.selection_reversed {
            sel.start
        } else {
            sel.end
        }
    }

    fn move_to(&mut self, offset: usize) {
        let offset = clamp_char_boundary(&self.value, offset);
        self.selected_range = offset..offset;
        self.selection_reversed = false;
    }

    fn select_to(&mut self, offset: usize) {
        let offset = clamp_char_boundary(&self.value, offset);
        let mut sel = self.clamped_selection();
        if self.selection_reversed {
            if offset > sel.end {
                self.selection_reversed = false;
                sel = sel.end..offset;
            } else {
                sel.start = offset;
            }
        } else if offset < sel.start {
            self.selection_reversed = true;
            sel = offset..sel.start;
        } else {
            sel.end = offset;
        }
        self.selected_range = sel;
    }

    fn select_all(&mut self) {
        self.selected_range = 0..self.value.len();
        self.selection_reversed = false;
    }

    fn replace_range_bytes(
        &mut self,
        range: Range<usize>,
        replacement: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let s = clamp_char_boundary(&self.value, range.start);
        let e = clamp_char_boundary(&self.value, range.end).max(s);
        self.marked_range = None;
        self.value.replace_range(s..e, replacement);
        let caret = s + replacement.len();
        self.selected_range = caret..caret;
        self.selection_reversed = false;
        self.last_layout = None;
        self.emit_change(window, cx);
        cx.notify();
    }

    fn index_for_mouse_position(&self, position: Point<Pixels>) -> usize {
        if self.value.is_empty() {
            return 0;
        }
        if self.lines.is_some() {
            return self.area.index_at(position, &self.value);
        }
        let Some(line) = self.last_layout.as_ref() else {
            return self.value.len();
        };
        let local_x = position.x - self.last_text_origin_x;
        if local_x <= px(0.0) {
            return 0;
        }
        closest_index_for_x_in_line(line, &self.value, local_x)
    }

    fn handle_mouse_down(
        &mut self,
        ev: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.focus_handle.focus(window);
        self.marked_range = None;
        let idx = self.index_for_mouse_position(ev.position);
        if ev.click_count >= 3 && self.lines.is_some() {
            let start = self.value[..idx].rfind('\n').map_or(0, |n| n + 1);
            let end = self.value[idx..].find('\n');
            self.selected_range = start..end.map_or(self.value.len(), |n| idx + n);
            self.selection_reversed = false;
            self.is_selecting = false;
        } else if ev.click_count >= 3 {
            self.select_all();
            self.is_selecting = false;
        } else if ev.click_count == 2 {
            let range = word_range_at(&self.value, idx);
            self.selected_range = range;
            self.selection_reversed = false;
            self.is_selecting = false;
        } else {
            self.is_selecting = true;
            if ev.modifiers.shift {
                self.select_to(idx);
            } else {
                self.move_to(idx);
            }
        }
        window.prevent_default();
        cx.notify();
        cx.stop_propagation();
    }

    fn handle_mouse_move(
        &mut self,
        ev: &MouseMoveEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.is_selecting {
            return;
        }
        if ev.pressed_button != Some(MouseButton::Left) {
            self.is_selecting = false;
            return;
        }
        let idx = self.index_for_mouse_position(ev.position);
        let before = (self.selected_range.clone(), self.selection_reversed);
        self.select_to(idx);
        if (self.selected_range.clone(), self.selection_reversed) != before {
            cx.notify();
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
        if self.lines.is_some() && self.area_key(ev, window, cx) {
            cx.stop_propagation();
            return;
        }

        if cmd {
            match key {
                "a" => {
                    self.select_all();
                    cx.notify();
                    cx.stop_propagation();
                    return;
                }
                // With Shift it is a key of the window around, such as "Make a gap".
                "c" if self.lines.is_none() || !mods.shift => {
                    let sel = self.clamped_selection();
                    if !sel.is_empty() {
                        cx.write_to_clipboard(ClipboardItem::new_string(
                            self.value[sel].to_owned(),
                        ));
                    }
                    cx.stop_propagation();
                    return;
                }
                "x" => {
                    let sel = self.clamped_selection();
                    if !sel.is_empty() {
                        cx.write_to_clipboard(ClipboardItem::new_string(
                            self.value[sel.clone()].to_owned(),
                        ));
                        self.replace_range_bytes(sel, "", window, cx);
                    }
                    cx.stop_propagation();
                    return;
                }
                "v" => {
                    if let Some(item) = cx.read_from_clipboard() {
                        let taken = self.on_paste.take().is_some_and(|f| {
                            let taken = f(&item, window, cx);
                            self.on_paste = Some(f);
                            taken
                        });
                        let text = item.text().filter(|_| !taken);
                        let clean = self.clean(&text.unwrap_or_default());
                        if !clean.is_empty() {
                            let sel = self.clamped_selection();
                            self.replace_range_bytes(sel, &clean, window, cx);
                        }
                    }
                    cx.stop_propagation();
                    return;
                }
                "left" => {
                    let target = prev_word_boundary(&self.value, self.cursor_offset());
                    if mods.shift {
                        self.select_to(target);
                    } else {
                        self.move_to(target);
                    }
                    cx.notify();
                    cx.stop_propagation();
                    return;
                }
                "right" => {
                    let target = next_word_boundary(&self.value, self.cursor_offset());
                    if mods.shift {
                        self.select_to(target);
                    } else {
                        self.move_to(target);
                    }
                    cx.notify();
                    cx.stop_propagation();
                    return;
                }
                "backspace" => {
                    let sel = self.clamped_selection();
                    let range = if !sel.is_empty() {
                        sel
                    } else {
                        let cur = self.cursor_offset();
                        prev_word_boundary(&self.value, cur)..cur
                    };
                    if !range.is_empty() {
                        self.replace_range_bytes(range, "", window, cx);
                    }
                    cx.stop_propagation();
                    return;
                }
                "delete" => {
                    let sel = self.clamped_selection();
                    let range = if !sel.is_empty() {
                        sel
                    } else {
                        let cur = self.cursor_offset();
                        cur..next_word_boundary(&self.value, cur)
                    };
                    if !range.is_empty() {
                        self.replace_range_bytes(range, "", window, cx);
                    }
                    cx.stop_propagation();
                    return;
                }
                _ => return,
            }
        }

        match key {
            "enter" if self.on_submit.is_some() => {
                if let Some(f) = &self.on_submit {
                    let v = self.value.clone();
                    f(&v, window, cx);
                }
                cx.stop_propagation();
            }
            "escape" if self.on_cancel.is_some() => {
                if let Some(f) = &self.on_cancel {
                    f(window, cx);
                }
                cx.stop_propagation();
            }
            // Several lines are too much to lose with one key.
            "escape" if self.lines.is_some() => {}
            "escape" => {
                if !self.value.is_empty() {
                    self.clear(window, cx);
                    cx.stop_propagation();
                }
            }
            "backspace" => {
                let sel = self.clamped_selection();
                let range = if !sel.is_empty() {
                    sel
                } else {
                    let cur = self.cursor_offset();
                    prev_grapheme_boundary(&self.value, cur)..cur
                };
                if !range.is_empty() {
                    self.replace_range_bytes(range, "", window, cx);
                }
                cx.stop_propagation();
            }
            "delete" => {
                let sel = self.clamped_selection();
                let range = if !sel.is_empty() {
                    sel
                } else {
                    let cur = self.cursor_offset();
                    cur..next_grapheme_boundary(&self.value, cur)
                };
                if !range.is_empty() {
                    self.replace_range_bytes(range, "", window, cx);
                }
                cx.stop_propagation();
            }
            "left" => {
                if mods.shift {
                    let target = prev_grapheme_boundary(&self.value, self.cursor_offset());
                    self.select_to(target);
                } else {
                    let sel = self.clamped_selection();
                    if !sel.is_empty() {
                        self.move_to(sel.start);
                    } else {
                        let target = prev_grapheme_boundary(&self.value, sel.start);
                        self.move_to(target);
                    }
                }
                cx.notify();
                cx.stop_propagation();
            }
            "right" => {
                if mods.shift {
                    let target = next_grapheme_boundary(&self.value, self.cursor_offset());
                    self.select_to(target);
                } else {
                    let sel = self.clamped_selection();
                    if !sel.is_empty() {
                        self.move_to(sel.end);
                    } else {
                        let target = next_grapheme_boundary(&self.value, sel.end);
                        self.move_to(target);
                    }
                }
                cx.notify();
                cx.stop_propagation();
            }
            "home" => {
                if mods.shift {
                    self.select_to(0);
                } else {
                    self.move_to(0);
                }
                cx.notify();
                cx.stop_propagation();
            }
            "end" => {
                let end = self.value.len();
                if mods.shift {
                    self.select_to(end);
                } else {
                    self.move_to(end);
                }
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
            gpui::rems(if self.tall { 15.0 } else { 13.0 } / 16.0)
        };
        let line_h = if compact { th.sz(18.0) } else { th.sz(20.0) };
        let ent_id = cx.entity_id().as_u64() as usize;

        div()
            .id((
                if compact {
                    "yedu-num-input"
                } else {
                    "yedu-text-input"
                },
                ent_id,
            ))
            .relative()
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::handle_key_down))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::handle_mouse_down))
            .w_full()
            .h(if compact {
                th.sz(26.0)
            } else if self.tall {
                th.sz(43.0)
            } else {
                th.sz(32.0)
            })
            .px(if compact { th.sz(6.0) } else { th.sz(10.0) })
            .rounded(if compact { px(6.0) } else { px(8.0) })
            .bg(if self.tall { th.base } else { th.crust })
            .border_1()
            .border_color(border)
            .flex()
            .items_center()
            .gap(th.sz(8.0))
            .cursor(CursorStyle::IBeam)
            .when_some(self.leading.filter(|_| !compact), |d, ic| {
                d.child(icon(
                    ic,
                    14.0,
                    false,
                    if focused { th.mauve_ink } else { th.muted },
                ))
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .items_center()
                    .overflow_hidden()
                    .text_size(text_sz)
                    .line_height(line_h)
                    .text_color(th.text)
                    .child(TextInputElement {
                        input: cx.entity().clone(),
                        text_color: th.text,
                        placeholder_color: th.muted,
                        selection_color: with_alpha(th.mauve, 0.32),
                        caret_color: th.mauve,
                        marked_bg: with_alpha(th.mauve, 0.16),
                        compact,
                    }),
            )
            .when(!self.unit.is_empty(), |d| {
                d.child(
                    div()
                        .flex_none()
                        .text_size(text_sz)
                        .text_color(th.muted)
                        .child(self.unit.clone()),
                )
            })
            .when_some(self.trailing.filter(|_| !focused), |d, ic| {
                d.child(icon(ic, 16.0, false, th.subtext1))
            })
            .when(
                !compact && !empty && (focused || self.trailing.is_none()),
                |d| {
                    d.child(
                        div()
                            .id(("text-input-clear", ent_id))
                            .w(th.sz(18.0))
                            .h(th.sz(18.0))
                            .flex_none()
                            .rounded_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor(CursorStyle::PointingHand)
                            .hover(|s| s.bg(th.hover_fill))
                            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                                window.prevent_default();
                                cx.stop_propagation();
                            })
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.clear(window, cx);
                                this.focus_handle.focus(window);
                                cx.stop_propagation();
                            }))
                            .child(icon(Icon::Close, 11.0, false, th.muted)),
                    )
                },
            )
    }
}

/// Custom GPUI `Element` that shapes and paints `TextInput`'s single line via
/// `window.text_system().shape_line`, renders range selection & caret quads, clips
/// horizontal overflow, registers `ElementInputHandler` for OS IME composition, and
/// tracks window-wide mouse drag / mouse-up while selecting.
struct TextInputElement {
    input: Entity<TextInput>,
    text_color: Hsla,
    placeholder_color: Hsla,
    selection_color: Hsla,
    caret_color: Hsla,
    marked_bg: Hsla,
    compact: bool,
}

struct TextInputPrepaint {
    line: Option<ShapedLine>,
    is_placeholder: bool,
    selection: Option<PaintQuad>,
    cursor: Option<PaintQuad>,
    scroll_x: Pixels,
    text_origin_x: Pixels,
}

impl IntoElement for TextInputElement {
    type Element = Self;
    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for TextInputElement {
    type RequestLayoutState = ();
    type PrepaintState = TextInputPrepaint;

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
        let mut style = Style::default();
        style.size.width = relative(1.0).into();
        style.size.height = window.line_height().into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let input = self.input.read(cx);
        let focused = input.focus_handle.is_focused(window);
        let is_placeholder = input.value.is_empty();
        let display_text: SharedString = if is_placeholder {
            input.placeholder.clone()
        } else {
            input.value.clone().into()
        };
        let style = window.text_style();
        let font_size = style.font_size.to_pixels(window.rem_size());
        let color = if is_placeholder {
            self.placeholder_color
        } else {
            self.text_color
        };

        let base_run = TextRun {
            len: display_text.len(),
            font: style.font(),
            color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };

        let runs: Vec<TextRun> = if !is_placeholder && let Some(mr) = input.marked_range.as_ref() {
            let s = clamp_char_boundary(&display_text, mr.start);
            let e = clamp_char_boundary(&display_text, mr.end).max(s);
            [
                TextRun {
                    len: s,
                    ..base_run.clone()
                },
                TextRun {
                    len: e - s,
                    background_color: Some(self.marked_bg),
                    underline: Some(UnderlineStyle {
                        color: Some(self.caret_color),
                        thickness: px(1.5),
                        wavy: false,
                    }),
                    ..base_run.clone()
                },
                TextRun {
                    len: display_text.len() - e,
                    ..base_run
                },
            ]
            .into_iter()
            .filter(|r| r.len > 0)
            .collect()
        } else if !display_text.is_empty() {
            vec![base_run]
        } else {
            Vec::new()
        };

        let line = window
            .text_system()
            .shape_line(display_text, font_size, &runs, None);

        let viewport_w = bounds.size.width;
        let sel = input.clamped_selection();
        let cursor = input.cursor_offset();
        let cursor_x = if is_placeholder {
            px(0.0)
        } else {
            line.x_for_index(cursor)
        };

        let mut scroll_x = input.scroll_x;
        let text_origin_x = if self.compact && line.width < viewport_w {
            scroll_x = px(0.0);
            bounds.left() + (viewport_w - line.width) / 2.0
        } else if line.width <= viewport_w || is_placeholder {
            scroll_x = px(0.0);
            bounds.left()
        } else {
            let caret_pad = px(3.0);
            let max_scroll = (line.width - viewport_w + caret_pad).max(px(0.0));
            scroll_x = scroll_x.clamp(px(0.0), max_scroll);
            if focused {
                if cursor_x < scroll_x {
                    scroll_x = cursor_x;
                } else if cursor_x > scroll_x + viewport_w - caret_pad {
                    scroll_x = (cursor_x - viewport_w + caret_pad).clamp(px(0.0), max_scroll);
                }
            }
            bounds.left() - scroll_x
        };

        let selection = if focused && !is_placeholder && !sel.is_empty() {
            let sx = text_origin_x + line.x_for_index(sel.start);
            let ex = text_origin_x + line.x_for_index(sel.end);
            if ex > sx {
                let mut quad = fill(
                    Bounds::from_corners(point(sx, bounds.top()), point(ex, bounds.bottom())),
                    self.selection_color,
                );
                quad.corner_radii = Corners::all(px(3.0));
                Some(quad)
            } else {
                None
            }
        } else {
            None
        };

        let cursor_quad = if focused && (sel.is_empty() || input.marked_range.is_some()) {
            let caret_x = if is_placeholder {
                if self.compact {
                    bounds.left() + viewport_w / 2.0
                } else {
                    bounds.left()
                }
            } else {
                text_origin_x + cursor_x
            };
            let caret_h = (bounds.size.height - px(2.0)).max(px(12.0));
            let caret_y = bounds.top() + (bounds.size.height - caret_h) / 2.0;
            let mut quad = fill(
                Bounds::new(point(caret_x, caret_y), size(px(1.5), caret_h)),
                self.caret_color,
            );
            quad.corner_radii = Corners::all(px(1.0));
            Some(quad)
        } else {
            None
        };

        TextInputPrepaint {
            line: Some(line),
            is_placeholder,
            selection,
            cursor: cursor_quad,
            scroll_x,
            text_origin_x,
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus_handle = self.input.read(cx).focus_handle.clone();
        window.handle_input(
            &focus_handle,
            ElementInputHandler::new(bounds, self.input.clone()),
            cx,
        );

        let input_for_move = self.input.clone();
        window.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, cx| {
            if phase == DispatchPhase::Bubble && input_for_move.read(cx).is_selecting {
                input_for_move.update(cx, |this, cx| {
                    this.handle_mouse_move(ev, window, cx);
                });
            }
        });

        let input_for_up = self.input.clone();
        window.on_mouse_event(move |ev: &MouseUpEvent, phase, _window, cx| {
            if phase == DispatchPhase::Capture
                && ev.button == MouseButton::Left
                && input_for_up.read(cx).is_selecting
            {
                input_for_up.update(cx, |this, _cx| {
                    this.is_selecting = false;
                });
            }
        });

        let line = prepaint.line.take().unwrap();
        let text_origin_x = prepaint.text_origin_x;
        let line_height = window.line_height();

        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            if let Some(selection) = prepaint.selection.take() {
                window.paint_quad(selection);
            }
            let _ = line.paint(point(text_origin_x, bounds.top()), line_height, window, cx);
            if let Some(cursor) = prepaint.cursor.take() {
                window.paint_quad(cursor);
            }
        });

        let is_placeholder = prepaint.is_placeholder;
        let scroll_x = prepaint.scroll_x;
        self.input.update(cx, |input, _cx| {
            input.last_layout = if is_placeholder { None } else { Some(line) };
            input.last_bounds = Some(bounds);
            input.scroll_x = scroll_x;
            input.last_text_origin_x = text_origin_x;
        });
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
        let sel = self.clamped_selection();
        Some(UTF16Selection {
            range: self.range_to_utf16(&sel),
            reversed: self.selection_reversed,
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
            .unwrap_or_else(|| self.clamped_selection());
        let clean: String = new_text
            .chars()
            .filter(|c| !c.is_control() && *c != '\n' && *c != '\r')
            .collect();
        self.replace_range_bytes(range, &clean, window, cx);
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
            .unwrap_or_else(|| self.clamped_selection());
        let s = clamp_char_boundary(&self.value, range.start);
        let e = clamp_char_boundary(&self.value, range.end).max(s);
        let clean: String = new_text
            .chars()
            .filter(|c| !c.is_control() && *c != '\n' && *c != '\r')
            .collect();
        self.value.replace_range(s..e, &clean);
        self.last_layout = None;
        self.selection_reversed = false;
        if clean.is_empty() {
            self.marked_range = None;
            self.selected_range = s..s;
        } else {
            self.marked_range = Some(s..s + clean.len());
            self.selected_range = new_selected_range_utf16
                .map(|r| {
                    let base_u16 = self.offset_to_utf16(s);
                    let sel_s = self.offset_from_utf16(base_u16 + r.start);
                    let sel_e = self.offset_from_utf16(base_u16 + r.end).max(sel_s);
                    sel_s..sel_e
                })
                .unwrap_or_else(|| s + clean.len()..s + clean.len());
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
        if self.lines.is_some() {
            let range = self.range_from_utf16(&range_utf16);
            let first = Bounds::new(
                element_bounds.origin,
                size(px(2.0), element_bounds.size.height),
            );
            let there = self
                .area
                .bounds_of(range)
                .filter(|_| !self.value.is_empty());
            return Some(there.unwrap_or(first));
        }
        if let Some(line) = self.last_layout.as_ref() {
            let range = self.range_from_utf16(&range_utf16);
            let start_x = (self.last_text_origin_x + line.x_for_index(range.start))
                .clamp(element_bounds.left(), element_bounds.right());
            let end_x = (self.last_text_origin_x + line.x_for_index(range.end))
                .clamp(start_x, element_bounds.right());
            Some(Bounds::from_corners(
                point(start_x, element_bounds.top()),
                point(end_x.max(start_x + px(2.0)), element_bounds.bottom()),
            ))
        } else {
            Some(Bounds::new(
                point(element_bounds.left(), element_bounds.top()),
                size(px(2.0), element_bounds.size.height),
            ))
        }
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        let idx = self.index_for_mouse_position(point);
        Some(self.offset_to_utf16(idx))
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
        let th = window
            .root::<crate::app::YeduApp>()
            .flatten()
            .map(|app| app.read(cx).theme())
            .unwrap_or_else(YeduTheme::mocha)
            .with_scale(scale);
        self.render_with_theme(&th, window, cx).into_any_element()
    }
}

/// Maps a local x coordinate within a `ShapedLine` to the nearest UTF-8 character boundary.
/// Unlike `LineLayout::closest_index_for_x`, this also compares against the midpoint of the
/// trailing glyph (including multi-byte UTF-8 / CJK characters) so clicking the left half of
/// the last character places the caret before it.
fn closest_index_for_x_in_line(line: &ShapedLine, text: &str, x: Pixels) -> usize {
    closest_index_for_x_in_layout(line, text, x)
}

fn closest_index_for_x_in_layout(line: &LineLayout, text: &str, x: Pixels) -> usize {
    if text.is_empty() || x <= px(0.0) {
        return 0;
    }
    if x >= line.width {
        return text.len();
    }
    let mut prev_index = 0usize;
    let mut prev_x = px(0.0);
    let mut saw_glyph = false;

    for run in &line.runs {
        for glyph in &run.glyphs {
            if glyph.position.x >= x {
                let idx = if !saw_glyph || glyph.position.x - x < x - prev_x {
                    glyph.index
                } else {
                    prev_index
                };
                return clamp_char_boundary(text, idx);
            }
            prev_index = glyph.index;
            prev_x = glyph.position.x;
            saw_glyph = true;
        }
    }

    if saw_glyph && (line.width - x) > (x - prev_x) {
        return clamp_char_boundary(text, prev_index);
    }
    text.len()
}

fn clamp_char_boundary(s: &str, idx: usize) -> usize {
    let mut i = idx.min(s.len());
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

fn prev_grapheme_boundary(s: &str, idx: usize) -> usize {
    let cur = clamp_char_boundary(s, idx);
    s.grapheme_indices(true)
        .rev()
        .find_map(|(i, _)| (i < cur).then_some(i))
        .unwrap_or(0)
}

fn next_grapheme_boundary(s: &str, idx: usize) -> usize {
    let cur = clamp_char_boundary(s, idx);
    s.grapheme_indices(true)
        .find_map(|(i, _)| (i > cur).then_some(i))
        .unwrap_or(s.len())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CharClass {
    Whitespace,
    Word,
    Cjk,
    Punct,
}

fn classify_char(ch: char) -> CharClass {
    if ch.is_whitespace() {
        CharClass::Whitespace
    } else if is_cjk(ch) {
        CharClass::Cjk
    } else if ch.is_alphanumeric() || ch == '_' {
        CharClass::Word
    } else {
        CharClass::Punct
    }
}

fn is_cjk(ch: char) -> bool {
    matches!(
        ch as u32,
        0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xF900..=0xFAFF
            | 0x3040..=0x30FF
            | 0xAC00..=0xD7AF
            | 0x20000..=0x2EBEF
    )
}

fn word_range_at(s: &str, offset: usize) -> Range<usize> {
    if s.is_empty() {
        return 0..0;
    }
    let idx = clamp_char_boundary(s, offset);
    let anchor = if idx < s.len() {
        idx
    } else {
        prev_grapheme_boundary(s, s.len())
    };
    let Some(ch) = s[anchor..].chars().next() else {
        return 0..0;
    };
    let cls = classify_char(ch);

    let mut start = anchor;
    for (i, c) in s[..anchor].char_indices().rev() {
        if classify_char(c) == cls {
            start = i;
        } else {
            break;
        }
    }

    let mut end = anchor + ch.len_utf8();
    for (rel, c) in s[end..].char_indices() {
        if classify_char(c) == cls {
            end = anchor + ch.len_utf8() + rel + c.len_utf8();
        } else {
            break;
        }
    }

    start..end
}

fn prev_word_boundary(s: &str, offset: usize) -> usize {
    let cur = clamp_char_boundary(s, offset);
    if cur == 0 {
        return 0;
    }
    let mut it = s[..cur].char_indices().rev().peekable();
    while let Some(&(_, c)) = it.peek() {
        if c.is_whitespace() {
            it.next();
        } else {
            break;
        }
    }
    let Some((mut pos, first)) = it.next() else {
        return 0;
    };
    let cls = classify_char(first);
    for (i, c) in it {
        if classify_char(c) == cls {
            pos = i;
        } else {
            break;
        }
    }
    pos
}

fn next_word_boundary(s: &str, offset: usize) -> usize {
    let cur = clamp_char_boundary(s, offset);
    if cur >= s.len() {
        return s.len();
    }
    let mut it = s[cur..].char_indices().peekable();
    while let Some(&(_, c)) = it.peek() {
        if c.is_whitespace() {
            it.next();
        } else {
            break;
        }
    }
    let Some((rel, first)) = it.next() else {
        return s.len();
    };
    let cls = classify_char(first);
    let mut end = cur + rel + first.len_utf8();
    for (rel_i, c) in it {
        if classify_char(c) == cls {
            end = cur + rel_i + c.len_utf8();
        } else {
            break;
        }
    }
    end
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn word_range_handles_ascii_and_cjk() {
        let s = "不便利的便利店 2 hello_world";
        // Double-click inside CJK title selects the whole CJK span.
        let r_cjk = word_range_at(s, "不便利".len());
        assert_eq!(&s[r_cjk], "不便利的便利店");

        // Double-click on "2" selects "2".
        let pos_2 = s.find('2').unwrap();
        assert_eq!(&s[word_range_at(s, pos_2)], "2");

        // Double-click inside ASCII word selects "hello_world".
        let pos_h = s.find("world").unwrap();
        assert_eq!(&s[word_range_at(s, pos_h)], "hello_world");

        // Double-click at end of string selects the trailing word.
        assert_eq!(&s[word_range_at(s, s.len())], "hello_world");
    }

    #[test]
    fn word_navigation_skips_whitespace_and_groups_runs() {
        let s = "不便利的便利店 2 test";
        let end = s.len();
        let p1 = prev_word_boundary(s, end);
        assert_eq!(&s[p1..], "test");
        let p2 = prev_word_boundary(s, p1);
        assert_eq!(&s[p2..p1], "2 ");
        let p3 = prev_word_boundary(s, p2);
        assert_eq!(p3, 0);

        let n1 = next_word_boundary(s, 0);
        assert_eq!(&s[..n1], "不便利的便利店");
        let n2 = next_word_boundary(s, n1);
        assert_eq!(&s[..n2], "不便利的便利店 2");
        let n3 = next_word_boundary(s, n2);
        assert_eq!(n3, s.len());
    }

    #[test]
    fn grapheme_boundaries_respect_utf8_and_cjk() {
        let s = "a中b";
        assert_eq!(next_grapheme_boundary(s, 0), 1);
        assert_eq!(next_grapheme_boundary(s, 1), 4);
        assert_eq!(next_grapheme_boundary(s, 4), 5);
        assert_eq!(prev_grapheme_boundary(s, 5), 4);
        assert_eq!(prev_grapheme_boundary(s, 4), 1);
        assert_eq!(prev_grapheme_boundary(s, 1), 0);
    }
}

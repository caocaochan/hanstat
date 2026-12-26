//! Several lines of text in a [`TextInput`]: the box grows with them, and
//! scrolls when there are more than it may show.

use super::{
    TextInput, clamp_char_boundary, closest_index_for_x_in_layout, prev_grapheme_boundary,
};
use crate::theme::{YeduTheme, with_alpha};
use gpui::{
    App, Bounds, ContentMask, Context, CursorStyle, DispatchPhase, Element, ElementId,
    ElementInputHandler, Entity, FontWeight, GlobalElementId, Hsla, InspectorElementId,
    IntoElement, KeyDownEvent, LayoutId, MouseButton, MouseMoveEvent, MouseUpEvent, Pixels, Point,
    ScrollWheelEvent, SharedString, Style, TextAlign, TextRun, UnderlineStyle, Window, WrappedLine,
    div, fill, point, prelude::*, px, relative, size,
};
use std::ops::Range;

/// A row on the screen.
#[derive(Clone, Copy, Debug)]
struct Row {
    line: usize,
    /// In the whole text.
    from: usize,
    to: usize,
    /// Goes on in the next row.
    wrapped: bool,
    /// Where the row begins in the line before it was wrapped.
    x: Pixels,
}

/// How the text was drawn last.
#[derive(Default)]
pub(super) struct Laid {
    lines: Vec<WrappedLine>,
    /// Where each line begins in the text.
    starts: Vec<usize>,
    rows: Vec<Row>,
    row_height: Pixels,
    height: Pixels,
    origin: Point<Pixels>,
    scroll: Pixels,
    /// The cursor when it was last scrolled to.
    seen: Option<usize>,
    /// Going up and down keeps to this column.
    column: Option<Pixels>,
}

impl Laid {
    fn of(lines: Vec<WrappedLine>, text: &str) -> Self {
        let (mut starts, mut rows, mut at) = (vec![], vec![], 0);
        for (n, line) in lines.iter().enumerate() {
            starts.push(at);
            let layout = &line.unwrapped_layout;
            let mut from = 0;
            for b in line.wrap_boundaries() {
                let to = layout.runs[b.run_ix].glyphs[b.glyph_ix].index;
                rows.push(Row {
                    line: n,
                    from: at + from,
                    to: at + to,
                    wrapped: true,
                    x: layout.x_for_index(from),
                });
                from = to;
            }
            rows.push(Row {
                line: n,
                from: at + from,
                to: at + line.len(),
                wrapped: false,
                x: layout.x_for_index(from),
            });
            at = (at + line.len() + 1).min(text.len());
        }
        Self {
            lines,
            starts,
            rows,
            ..Self::default()
        }
    }

    fn row_of(&self, index: usize) -> usize {
        let row = self.rows.iter().rposition(|r| r.from <= index);
        row.unwrap_or(0)
    }

    fn x_in(&self, row: usize, index: usize) -> Pixels {
        let Some(r) = self.rows.get(row) else {
            return px(0.0);
        };
        let layout = &self.lines[r.line].unwrapped_layout;
        layout.x_for_index(index.clamp(r.from, r.to) - self.starts[r.line]) - r.x
    }

    /// From the left top of the text.
    fn index_in(&self, row: usize, x: Pixels, text: &str) -> usize {
        let Some(r) = self.rows.get(row) else {
            return text.len();
        };
        let start = self.starts[r.line];
        let line = &text[start..start + self.lines[r.line].len()];
        let layout = &self.lines[r.line].unwrapped_layout;
        let at = start + closest_index_for_x_in_layout(layout, line, x.max(px(0.0)) + r.x);
        let at = at.clamp(r.from, r.to);
        if r.wrapped && at == r.to && at > r.from {
            // That place is the start of the next row.
            return prev_grapheme_boundary(text, at).max(r.from);
        }
        at
    }

    pub(super) fn index_at(&self, position: Point<Pixels>, text: &str) -> usize {
        if self.rows.is_empty() || self.row_height <= px(0.0) {
            return text.len();
        }
        let y = position.y - self.origin.y + self.scroll;
        let row = (y / self.row_height).floor().max(0.0) as usize;
        let row = row.min(self.rows.len() - 1);
        self.index_in(row, position.x - self.origin.x, text)
    }

    pub(super) fn bounds_of(&self, range: Range<usize>) -> Option<Bounds<Pixels>> {
        if self.rows.is_empty() {
            return None;
        }
        let row = self.row_of(range.start);
        let (a, b) = (self.x_in(row, range.start), self.x_in(row, range.end));
        let y = self.origin.y - self.scroll + self.row_height * row as f32;
        Some(Bounds::new(
            point(self.origin.x + a, y),
            size((b - a).max(px(2.0)), self.row_height),
        ))
    }
}

impl TextInput {
    /// Keys that mean something else with several lines. Whether it was one.
    pub(super) fn area_key(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let mods = &ev.keystroke.modifiers;
        let whole = mods.control || mods.platform;
        let key = ev.keystroke.key.as_str();
        let cursor = self.cursor_offset();
        let row = self.area.row_of(cursor);
        let column = self.area.column;
        let mut keep = None;
        let target = match key {
            "enter" if !whole && !mods.alt && self.on_submit.is_none() => {
                let sel = self.clamped_selection();
                self.replace_range_bytes(sel, "\n", window, cx);
                return true;
            }
            "home" if whole => 0,
            "end" if whole => self.value.len(),
            "home" => self.area.rows.get(row).map_or(0, |r| r.from),
            "end" => match self.area.rows.get(row) {
                Some(r) if r.wrapped => prev_grapheme_boundary(&self.value, r.to).max(r.from),
                Some(r) => r.to,
                None => self.value.len(),
            },
            "up" | "down" if !whole && !mods.alt => {
                let x = column.unwrap_or_else(|| self.area.x_in(row, cursor));
                keep = Some(x);
                if key == "up" && row == 0 {
                    0
                } else if key == "down" && row + 1 >= self.area.rows.len() {
                    self.value.len()
                } else {
                    let row = if key == "up" { row - 1 } else { row + 1 };
                    self.area.index_in(row, x, &self.value)
                }
            }
            _ => {
                self.area.column = None;
                return false;
            }
        };
        if mods.shift {
            self.select_to(target);
        } else {
            self.move_to(target);
        }
        self.area.column = keep;
        cx.notify();
        true
    }

    /// Only the text, without a box. `font`: in pixels of the design.
    pub fn render_area(
        &self,
        font: f32,
        weight: FontWeight,
        th: &YeduTheme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        div()
            .id(("yedu-text-area", cx.entity_id().as_u64() as usize))
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::handle_key_down))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::handle_mouse_down))
            .on_scroll_wheel(cx.listener(|this, ev: &ScrollWheelEvent, window, cx| {
                let area = &mut this.area;
                let most = area.row_height * area.rows.len() as f32 - area.height;
                let by = ev.delta.pixel_delta(window.line_height()).y;
                let to = (area.scroll - by).min(most).max(px(0.0));
                if most > px(1.0) && to != area.scroll {
                    area.scroll = to;
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            .w_full()
            .cursor(CursorStyle::IBeam)
            .text_size(gpui::rems(font / 16.0))
            .line_height(gpui::rems(font * 1.45 / 16.0))
            .font_weight(weight)
            .text_color(th.text)
            .child(AreaElement {
                input: cx.entity(),
                text_color: th.text,
                placeholder_color: th.muted,
                selection_color: with_alpha(th.mauve, 0.32),
                caret_color: th.mauve,
                marked_bg: with_alpha(th.mauve, 0.16),
            })
    }
}

struct AreaElement {
    input: Entity<TextInput>,
    text_color: Hsla,
    placeholder_color: Hsla,
    selection_color: Hsla,
    caret_color: Hsla,
    marked_bg: Hsla,
}

/// What is shaped: the text or the placeholder.
struct Shaping {
    text: SharedString,
    runs: Vec<TextRun>,
    size: Pixels,
}

impl Shaping {
    fn lines(&self, width: Option<Pixels>, window: &Window) -> Vec<WrappedLine> {
        let shaped =
            window
                .text_system()
                .shape_text(self.text.clone(), self.size, &self.runs, width, None);
        shaped.map(|l| l.into_vec()).unwrap_or_default()
    }
}

fn rows(lines: &[WrappedLine]) -> usize {
    lines.iter().map(|l| l.wrap_boundaries().len() + 1).sum()
}

impl AreaElement {
    fn shaping(&self, window: &Window, cx: &App) -> Shaping {
        let input = self.input.read(cx);
        let empty = input.value.is_empty();
        let text: SharedString = if empty {
            input.placeholder.clone()
        } else {
            input.value.clone().into()
        };
        let style = window.text_style();
        let run = |len: usize| TextRun {
            len,
            font: style.font(),
            color: if empty {
                self.placeholder_color
            } else {
                self.text_color
            },
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let mut runs = match input.marked_range.as_ref().filter(|_| !empty) {
            Some(marked) => {
                let from = clamp_char_boundary(&text, marked.start);
                let to = clamp_char_boundary(&text, marked.end).max(from);
                let marked = TextRun {
                    background_color: Some(self.marked_bg),
                    underline: Some(UnderlineStyle {
                        color: Some(self.caret_color),
                        thickness: px(1.5),
                        wavy: false,
                    }),
                    ..run(to - from)
                };
                vec![run(from), marked, run(text.len() - to)]
            }
            None => vec![run(text.len())],
        };
        runs.retain(|r| r.len > 0);
        Shaping {
            text,
            runs,
            size: style.font_size.to_pixels(window.rem_size()),
        }
    }
}

impl IntoElement for AreaElement {
    type Element = Self;
    fn into_element(self) -> Self::Element {
        self
    }
}

struct Prepaint {
    laid: Laid,
    empty: bool,
}

impl Element for AreaElement {
    type RequestLayoutState = ();
    type PrepaintState = Option<Prepaint>;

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
    ) -> (LayoutId, ()) {
        let shaping = self.shaping(window, cx);
        let most = self.input.read(cx).lines.unwrap_or(1).max(1);
        let high = window.line_height();
        let mut style = Style::default();
        style.size.width = relative(1.0).into();
        let id = window.request_measured_layout(style, move |known, room, window, _| {
            let width = known.width.or(match room.width {
                gpui::AvailableSpace::Definite(w) => Some(w),
                _ => None,
            });
            let rows = rows(&shaping.lines(width, window)).clamp(1, most);
            size(width.unwrap_or(px(100.0)), high * rows as f32)
        });
        (id, ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let shaping = self.shaping(window, cx);
        let lines = shaping.lines(Some(bounds.size.width), window);
        let input = self.input.read(cx);
        let focused = input.focus_handle.is_focused(window);
        let empty = input.value.is_empty();
        let mut laid = Laid::of(lines, &shaping.text);
        laid.row_height = window.line_height();
        laid.height = bounds.size.height;
        laid.origin = bounds.origin;
        laid.column = input.area.column;
        let cursor = if empty { 0 } else { input.cursor_offset() };
        let whole = laid.row_height * laid.rows.len() as f32;
        let mut scroll = input.area.scroll;
        if focused && input.area.seen != Some(cursor) {
            let y = laid.row_height * laid.row_of(cursor) as f32;
            scroll = scroll.min(y).max(y + laid.row_height - laid.height);
        }
        laid.seen = Some(cursor);
        laid.scroll = scroll.min(whole - laid.height).max(px(0.0));
        Some(Prepaint { laid, empty })
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut (),
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(Prepaint { laid, empty }) = prepaint.take() else {
            return;
        };
        let input = self.input.read(cx);
        let focus = input.focus_handle.clone();
        let focused = focus.is_focused(window);
        let selected = input.clamped_selection();
        let cursor = if empty { 0 } else { input.cursor_offset() };
        let composing = input.marked_range.is_some();
        let handler = ElementInputHandler::new(bounds, self.input.clone());
        window.handle_input(&focus, handler, cx);

        let input = self.input.clone();
        window.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, cx| {
            if phase == DispatchPhase::Bubble && input.read(cx).is_selecting {
                input.update(cx, |this, cx| this.handle_mouse_move(ev, window, cx));
            }
        });
        let input = self.input.clone();
        window.on_mouse_event(move |ev: &MouseUpEvent, phase, _, cx| {
            if phase == DispatchPhase::Capture
                && ev.button == MouseButton::Left
                && input.read(cx).is_selecting
            {
                input.update(cx, |this, _| this.is_selecting = false);
            }
        });

        let high = laid.row_height;
        let top = |row: usize| bounds.top() - laid.scroll + high * row as f32;
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            if focused && !empty && !selected.is_empty() {
                for (n, row) in laid.rows.iter().enumerate() {
                    let (from, to) = (selected.start.max(row.from), selected.end.min(row.to));
                    // An empty line in the middle shows that it is selected.
                    let goes_on = !row.wrapped && selected.end > row.to && selected.start <= row.to;
                    if from > to || from == to && !goes_on {
                        continue;
                    }
                    let a = laid.x_in(n, from);
                    let b = laid.x_in(n, to) + if goes_on { px(5.0) } else { px(0.0) };
                    let area = Bounds::new(point(bounds.left() + a, top(n)), size(b - a, high));
                    window.paint_quad(fill(area, self.selection_color));
                }
            }
            let mut row = 0;
            for line in &laid.lines {
                let at = point(bounds.left(), top(row));
                row += line.wrap_boundaries().len() + 1;
                if top(row) >= bounds.top() && at.y <= bounds.bottom() {
                    let _ = line.paint(at, high, TextAlign::Left, None, window, cx);
                }
            }
            if focused && (selected.is_empty() || composing) {
                let row = laid.row_of(cursor);
                let x = if empty {
                    px(0.0)
                } else {
                    laid.x_in(row, cursor)
                };
                let x = x.min(bounds.size.width - px(1.5));
                let caret = Bounds::new(
                    point(bounds.left() + x, top(row) + high * 0.1),
                    size(px(1.5), high * 0.8),
                );
                window.paint_quad(fill(caret, self.caret_color));
            }
        });
        self.input.update(cx, |input, _| input.area = laid);
    }
}

//! The window's own title bar on Windows: the system one is turned off
//! (`with_decorations(false)`), the app's toolbar (and the reader's bar)
//! moves the window, and minimise / maximise / close buttons sit at its
//! right end. winit keeps the window's sizing frame and drop shadow without
//! decorations but makes the whole window client area, so the edges are
//! resize handles drawn here ([`resize_edges`]).
//!
//! Moving and resizing go through the system (`StartDrag`, `BeginResize`),
//! so Aero Snap, Win+arrows and the move/size loop behave as with a native
//! title bar. What a native bar has that this doesn't: the Snap Layouts
//! flyout on hovering maximise (Win+Z still opens it) and the system menu
//! on right-click (Alt+Space still opens it).
//!
//! Elsewhere (macOS, Linux) the system's title bar stays.

use crate::UI_KEY;
use crate::icons;
use eframe::egui::{self, Color32, CursorIcon, Rect, Sense, Vec2, pos2, vec2};
use egui::viewport::ResizeDirection;
use std::path::Path;

/// Whether the window draws its own title bar.
pub(crate) const fn custom() -> bool {
    cfg!(windows)
}

/// How far in from the window's edges a press resizes it.
const EDGE: f32 = 5.0;
/// Width of each caption button (Windows' own are 46 px).
const BUTTON_W: f32 = 40.0;
/// Size of the Phosphor glyphs on them.
const ICON_SIZE: f32 = 15.0;
/// Windows' close-button red, on hover.
const CLOSE_RED: Color32 = Color32::from_rgb(0xC4, 0x2B, 0x1C);

/// The window's geometry as kept between runs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SavedWindow {
    /// The window's inner size in points, once sized by hand.
    pub(crate) size: Option<[f32; 2]>,
    /// Maximised when last closed.
    pub(crate) maximized: bool,
}

/// The geometry saved in eframe's storage file at `path`, or `None` when the
/// file is missing, unreadable or says nothing usable: the window then opens
/// as on a first run.
///
/// Read before the window exists, so it can be created at its saved size
/// straight away (and maximised while still hidden, which is flash-free),
/// rather than opened small and resized once shown.
pub(crate) fn saved_window(path: &Path) -> Option<SavedWindow> {
    saved_geometry(&std::fs::read_to_string(path).ok()?)
}

/// [`saved_window`] on the file's text. eframe writes a RON map of string keys
/// to string values, our `UiState` under `"hanstat-ui"` as a RON struct, so
/// both are picked apart by hand: the crate has no `ron` dependency.
pub(crate) fn saved_geometry(ron_text: &str) -> Option<SavedWindow> {
    let state = map_string(ron_text, UI_KEY)?;
    let maximized = match field(&state, "window_maximized") {
        Some(value) => bool_value(value)?,
        None => false,
    };
    let size = match field(&state, "window_size") {
        Some(value) => size_value(value)?,
        None => None,
    };
    Some(SavedWindow { size, maximized })
}

/// The decoded value of the top-level string key `key` in a RON map of
/// strings.
fn map_string(text: &str, key: &str) -> Option<String> {
    let mut rest = text.trim_start().strip_prefix('{')?;
    loop {
        rest = rest.trim_start();
        let (raw_key, after) = literal(rest)?;
        rest = after.trim_start().strip_prefix(':')?;
        let (raw_value, after) = literal(rest.trim_start())?;
        if raw_key == key {
            return Some(unescape(raw_value));
        }
        rest = after.trim_start();
        // The last entry may leave out the comma.
        match rest.strip_prefix(',') {
            Some(after) => rest = after,
            None => {
                rest.strip_prefix('}')?;
                return None;
            }
        }
    }
}

/// The raw text between the quotes of the RON string literal starting `text`,
/// and what follows its closing quote.
fn literal(text: &str) -> Option<(&str, &str)> {
    let rest = text.strip_prefix('"')?;
    let mut escaped = false;
    for (i, c) in rest.char_indices() {
        if escaped {
            escaped = false;
        } else if c == '\\' {
            escaped = true;
        } else if c == '"' {
            return Some((&rest[..i], &rest[i + 1..]));
        }
    }
    None
}

/// The text of a RON string literal with its escapes resolved (`\"` and `\\`
/// are what eframe's output actually contains; the rest for completeness).
fn unescape(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some(other) => out.push(other),
            None => out.push('\\'),
        }
    }
    out
}

/// The text after the top-level `name:` of the RON struct in `text`: fields
/// only, not matches inside a string or a nested value.
fn field<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    let mut depth = 0u32;
    let mut in_string = false;
    let mut escaped = false;
    let mut prev: Option<char> = None;
    for (i, c) in text.char_indices() {
        if in_string {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                in_string = false;
            }
            prev = Some(c);
            continue;
        }
        match c {
            '"' => in_string = true,
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth = depth.saturating_sub(1),
            // The struct's own parens are one level: its fields sit at one.
            _ if depth <= 1 && prev.is_none_or(|p| !(p.is_alphanumeric() || p == '_')) => {
                if let Some(after) = text[i..].strip_prefix(name) {
                    let after = after.trim_start();
                    if let Some(value) = after.strip_prefix(':') {
                        return Some(value);
                    }
                }
            }
            _ => {}
        }
        prev = Some(c);
    }
    None
}

/// `None`, or `Some((w, h))` from the text after `window_size:`. The outer
/// `Option` is for text that is neither; a size that is not a pair of finite,
/// positive numbers counts as no size at all, leaving the maximised state.
fn size_value(value: &str) -> Option<Option<[f32; 2]>> {
    let value = value.trim_start();
    if value.starts_with("None") {
        return Some(None);
    }
    let rest = value.strip_prefix("Some")?.trim_start();
    let rest = rest.strip_prefix('(')?.trim_start();
    let rest = rest.strip_prefix('(')?.trim_start();
    let (w, rest) = number(rest)?;
    let rest = rest.trim_start().strip_prefix(',')?.trim_start();
    let (h, rest) = number(rest)?;
    let rest = rest.trim_start().strip_prefix(')')?.trim_start();
    rest.strip_prefix(')')?;
    let size = [w, h];
    Some(
        size.iter()
            .all(|v| v.is_finite() && *v > 0.0)
            .then_some(size),
    )
}

/// A leading RON float and what follows it.
fn number(text: &str) -> Option<(f32, &str)> {
    let end = text
        .find(|c: char| !matches!(c, '0'..='9' | '+' | '-' | '.' | 'e' | 'E'))
        .unwrap_or(text.len());
    let (number, rest) = text.split_at(end);
    Some((number.parse().ok()?, rest))
}

/// `true` or `false`, from the text after `window_maximized:`.
fn bool_value(value: &str) -> Option<bool> {
    let value = value.trim_start();
    if value.starts_with("true") {
        Some(true)
    } else if value.starts_with("false") {
        Some(false)
    } else {
        None
    }
}

fn maximized(ctx: &egui::Context) -> bool {
    ctx.input(|i| i.viewport().maximized == Some(true))
}

fn fullscreen(ctx: &egui::Context) -> bool {
    ctx.input(|i| i.viewport().fullscreen == Some(true))
}

/// Make the bar whose content is being laid out in `ui` move the window:
/// a drag on its background moves it, a double-click maximises or restores
/// it. Call first in the bar, so its widgets are on top of this. `margin`
/// is the bar frame's inner margin, which is part of the handle too.
pub(crate) fn title_bar(ui: &mut egui::Ui, margin: Vec2) {
    if !custom() {
        return;
    }
    let rect = ui.max_rect().expand2(margin);
    let id = ui.scope_id().with("window-title-bar");
    let r = ui.interact(rect, id, Sense::click_and_drag());
    let ctx = ui.ctx();
    if r.double_clicked() {
        ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized(ctx)));
    } else if r.drag_started_by(egui::PointerButton::Primary) {
        ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
    }
}

/// Minimise, maximise/restore and close, right to left from the cursor of
/// a right-to-left layout (close outermost). As in Windows, they fill the
/// bar's height (`margin`: its frame's inner margin) and close reaches the
/// window's right edge, so the top-right corner pixel of a maximised
/// window closes it.
pub(crate) fn buttons(ui: &mut egui::Ui, margin: Vec2) {
    if !custom() {
        return;
    }
    let ctx = ui.ctx().clone();
    let size = vec2(BUTTON_W, ui.spacing().interact_size.y);
    let gap = std::mem::replace(&mut ui.spacing_mut().item_spacing.x, 0.0);
    let maxed = maximized(&ctx);
    let tall = vec2(0.0, margin.y);
    if button(
        ui,
        size,
        (tall, tall + vec2(margin.x, 0.0)),
        icons::X,
        "Close",
    )
    .clicked()
    {
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }
    let (glyph, tip) = if maxed {
        (icons::COPY_SIMPLE, "Restore down")
    } else {
        (icons::SQUARE, "Maximise")
    };
    if button(ui, size, (tall, tall), glyph, tip).clicked() {
        ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!maxed));
    }
    if button(ui, size, (tall, tall), icons::MINUS, "Minimise").clicked() {
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
    }
    ui.spacing_mut().item_spacing.x = gap;
    ui.add_space(gap * 2.0);
}

/// One caption button laid out at `size`, its face and hit area grown by
/// `grow` (top-left, bottom-right) into the bar's margin.
fn button(
    ui: &mut egui::Ui,
    size: Vec2,
    grow: (Vec2, Vec2),
    glyph: char,
    tip: &str,
) -> egui::Response {
    let (laid, _) = ui.allocate_exact_size(size, Sense::hover());
    let rect = Rect::from_min_max(laid.min - grow.0, laid.max + grow.1);
    let r = ui.interact(rect, ui.next_auto_id().with(glyph), Sense::click());
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tip));
    let r = r.on_hover_text(tip);
    if ui.is_rect_visible(rect) {
        let v = ui.visuals();
        let hot = r.hovered() || r.has_focus();
        let down = r.is_pointer_button_down_on();
        let (fill, ink) = match (glyph == icons::X, hot) {
            (true, true) => (
                if down {
                    CLOSE_RED.gamma_multiply(0.85)
                } else {
                    CLOSE_RED
                },
                Color32::WHITE,
            ),
            (false, true) if down => (v.widgets.active.weak_bg_fill, v.strong_text_color()),
            (false, true) => (v.widgets.hovered.weak_bg_fill, v.strong_text_color()),
            _ => (Color32::TRANSPARENT, v.text_color()),
        };
        ui.painter().rect_filled(rect, 0.0, fill);
        let galley = egui::WidgetText::from(icons::glyph(ui.ctx(), glyph, false).size(ICON_SIZE))
            .into_galley(
                ui,
                Some(egui::TextWrapMode::Extend),
                f32::INFINITY,
                egui::TextStyle::Button,
            );
        let at = laid.center() - galley.size() * 0.5;
        ui.painter().galley(at, galley, ink);
    }
    r
}

/// Resize handles along the window's edges and corners, over everything
/// else; not while maximised or full screen. Call once a frame.
pub(crate) fn resize_edges(ctx: &egui::Context) {
    if !custom() || maximized(ctx) || fullscreen(ctx) {
        return;
    }
    let w = ctx.content_rect();
    let (l, r, t, b) = (w.left(), w.right(), w.top(), w.bottom());
    // Corners a little larger than the edges, as in Windows.
    let c = EDGE * 2.0;
    use ResizeDirection as D;
    let rect = |x0, y0, x1, y1| Rect::from_min_max(pos2(x0, y0), pos2(x1, y1));
    let handles = [
        (
            D::NorthWest,
            rect(l, t, l + c, t + c),
            CursorIcon::ResizeNwSe,
        ),
        (
            D::NorthEast,
            rect(r - c, t, r, t + c),
            CursorIcon::ResizeNeSw,
        ),
        (
            D::SouthWest,
            rect(l, b - c, l + c, b),
            CursorIcon::ResizeNeSw,
        ),
        (
            D::SouthEast,
            rect(r - c, b - c, r, b),
            CursorIcon::ResizeNwSe,
        ),
        (
            D::North,
            rect(l + c, t, r - c, t + EDGE),
            CursorIcon::ResizeVertical,
        ),
        (
            D::South,
            rect(l + c, b - EDGE, r - c, b),
            CursorIcon::ResizeVertical,
        ),
        (
            D::West,
            rect(l, t + c, l + EDGE, b - c),
            CursorIcon::ResizeHorizontal,
        ),
        (
            D::East,
            rect(r - EDGE, t + c, r, b - c),
            CursorIcon::ResizeHorizontal,
        ),
    ];
    for (i, (dir, rect, cursor)) in handles.into_iter().enumerate() {
        egui::Area::new(egui::Id::unique(("window-resize-edge", i)))
            .order(egui::Order::Foreground)
            .fixed_pos(rect.min)
            .constrain(false)
            .show(ctx, |ui| {
                let (_, resp) = ui.allocate_exact_size(rect.size(), Sense::drag());
                let resp = resp.on_hover_cursor(cursor);
                if resp.hovered() && ui.input(|i| i.pointer.primary_pressed()) {
                    ui.ctx()
                        .send_viewport_cmd(egui::ViewportCommand::BeginResize(dir));
                }
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What eframe writes for `window.ron`: a RON map of string keys to
    /// string values, pretty-printed like the real file.
    const REAL: &str = r#"{
    "hanstat-ui": "(tab:Overview,default_segmenter:\"Auto (by script)\",history_tab:Books,history_sort:(Analysed,true),char_sort:(Rank,false),word_sort:(Rank,false),section_sort:(Index,false),suggest_sort:(Note,false),window_size:None,window_maximized:true)",
    "egui": "(options:(theme_preference:Dark,zoom_factor:1.0),areas:(()))",
}"#;

    #[test]
    fn maximised_without_size() {
        assert_eq!(
            saved_geometry(REAL),
            Some(SavedWindow {
                size: None,
                maximized: true,
            })
        );
    }

    #[test]
    fn size_saved_unmaximised() {
        let text = r#"{
    "hanstat-ui": "(window_size:Some((1530.5,980.0)),window_maximized:false)",
}"#;
        assert_eq!(
            saved_geometry(text),
            Some(SavedWindow {
                size: Some([1530.5, 980.0]),
                maximized: false,
            })
        );
    }

    #[test]
    fn whitespace_around_values_is_fine() {
        let text = r#"{
    "hanstat-ui": "( window_size : Some( ( 1400.0 , 900.0 ) ) , window_maximized : true )",
}"#;
        assert_eq!(
            saved_geometry(text),
            Some(SavedWindow {
                size: Some([1400.0, 900.0]),
                maximized: true,
            })
        );
    }

    #[test]
    fn fields_inside_strings_are_not_geometry() {
        let text = r#"{
    "egui": "(ron:\"window_maximized:true\",window_size:Some((10.0,10.0)))",
    "hanstat-ui": "(note:\"window_size:Some((5.0,5.0)),window_maximized:true\",default_segmenter:\"say \\\"hi\\\"\",window_size:None,window_maximized:false)",
}"#;
        assert_eq!(
            saved_geometry(text),
            Some(SavedWindow {
                size: None,
                maximized: false,
            })
        );
    }

    #[test]
    fn a_missing_key_is_no_geometry() {
        assert_eq!(saved_geometry(r#"{"egui": "(options:())"}"#), None);
        assert_eq!(saved_geometry("{}"), None);
    }

    #[test]
    fn garbage_is_no_geometry() {
        for text in [
            "",
            "not a map",
            r#"{"hanstat-ui": 42}"#,
            r#"{"hanstat-ui": "(window_maximized:true)"#,
            r#"{"hanstat-ui": "(window_size:Some((1530.5)),window_maximized:false)"}"#,
            r#"{"hanstat-ui": "(window_maximized:yes)"}"#,
        ] {
            assert_eq!(saved_geometry(text), None, "{text:?}");
        }
    }

    #[test]
    fn missing_fields_take_their_defaults() {
        assert_eq!(
            saved_geometry(r#"{"hanstat-ui": "(window_maximized:true)"}"#),
            Some(SavedWindow {
                size: None,
                maximized: true,
            })
        );
        assert_eq!(
            saved_geometry(r#"{"hanstat-ui": "(window_size:Some((1530.5,980.0)))"}"#),
            Some(SavedWindow {
                size: Some([1530.5, 980.0]),
                maximized: false,
            })
        );
    }

    #[test]
    fn unusable_sizes_are_dropped_but_maximising_kept() {
        for size in [
            "Some((0.0,900.0))",
            "Some((-5.0,900.0))",
            "Some((1530.5,0.0))",
        ] {
            let text = format!(r#"{{"hanstat-ui": "(window_size:{size},window_maximized:true)"}}"#);
            assert_eq!(
                saved_geometry(&text),
                Some(SavedWindow {
                    size: None,
                    maximized: true,
                }),
                "{size}"
            );
        }
    }

    #[test]
    fn a_missing_file_is_no_geometry() {
        let path = std::env::temp_dir().join(format!(
            "hanstat-window-frame-test-{}-absent.ron",
            std::process::id()
        ));
        assert_eq!(saved_window(&path), None);
    }
}

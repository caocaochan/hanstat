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

use crate::icons;
use eframe::egui::{self, Color32, CursorIcon, Rect, Sense, Vec2, pos2, vec2};
use egui::viewport::ResizeDirection;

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

//! From-scratch Catppuccin component kit for 夜读 GPUI.
//!
//! Every control is crafted directly on GPUI primitives with stepped elevation,
//! top-edge light highlights, smooth hover/active states, and Reed icons.

use crate::icons::{FONT_LITERARY, FONT_UI, Icon, icon};
use crate::text_input::TextInput;
use crate::theme::{YeduTheme, mix, with_alpha};
use gpui::{
    AnyElement, AnyView, BorderStyle, Context, CursorStyle, Div, ElementId, FontWeight, Hsla,
    ObjectFit, RenderImage, SharedString, Stateful, Window, div, img, linear_color_stop,
    linear_gradient, prelude::*, px,
};
use hanstat::anki::Difficulty;
use std::sync::Arc;

/// The input paints its own background, padding and focus border. Parent
/// containers only need to allocate space (e.g. `flex_1().min_w_0()` in a row).
pub fn text_input(
    input: &gpui::Entity<TextInput>,
    th: &YeduTheme,
    window: &Window,
    cx: &mut gpui::App,
) -> AnyElement {
    input.update(cx, |input, cx| {
        input.render_with_theme(th, window, cx).into_any_element()
    })
}

/// Button visual variants.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonVariant {
    Primary,
    Secondary,
    Ghost,
    Danger,
}

/// A one pixel line of light along the top edge of a surface, which follows its round corners.
/// `radius` is that of the surface inside its border. GPUI clips children to a rectangle only,
/// so whatever lies on a rounded surface has to be round itself.
pub fn top_light(radius: f32, color: Hsla) -> Div {
    div()
        .absolute()
        .top_0()
        .left_0()
        .right_0()
        // Radii are limited to half of the height.
        .h(px(radius * 2.0))
        .rounded_t(px(radius))
        .border_t_1()
        .border_color(color)
}

/// Tactile button with inner top-edge sheen (on Primary), subtle borders, and active depression.
pub fn button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    leading: Option<Icon>,
    variant: ButtonVariant,
    disabled: bool,
    th: &YeduTheme,
) -> Stateful<Div> {
    let label = label.into();
    let (bg, bg_hover, bg_active, border, fg, top_sheen) = match variant {
        ButtonVariant::Primary => (
            th.mauve,
            mix(th.lavender, th.mauve, 0.30),
            mix(th.crust, th.mauve, 0.14),
            with_alpha(th.lavender, if th.dark { 0.45 } else { 0.30 }),
            th.on_accent,
            true,
        ),
        ButtonVariant::Secondary => (
            th.surface0,
            th.surface1,
            th.surface2,
            with_alpha(th.surface1, if th.dark { 0.9 } else { 0.8 }),
            th.text,
            false,
        ),
        ButtonVariant::Ghost => (
            with_alpha(th.surface0, 0.0),
            th.hover_fill,
            th.active_fill,
            with_alpha(th.surface0, 0.0),
            th.subtext1,
            false,
        ),
        ButtonVariant::Danger => (
            with_alpha(th.red, 0.14),
            with_alpha(th.red, 0.24),
            with_alpha(th.red, 0.32),
            with_alpha(th.red, 0.36),
            th.red_ink,
            false,
        ),
    };

    let mut el = div()
        .id(id)
        .relative()
        .flex_none()
        .overflow_hidden()
        .flex()
        .items_center()
        .justify_center()
        .gap(th.sz(7.0))
        .h(th.sz(34.0))
        .px(th.sz(14.0))
        .rounded(px(8.0))
        .border_1()
        .border_color(border)
        .bg(bg)
        .text_size(th.sz(13.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(fg)
        .whitespace_nowrap();

    let fg_hover = if variant == ButtonVariant::Ghost {
        th.text
    } else {
        fg
    };
    if disabled {
        el = el.opacity(0.42).cursor(CursorStyle::Arrow);
    } else {
        el = el
            .cursor(CursorStyle::PointingHand)
            .hover(move |s| s.bg(bg_hover).text_color(fg_hover))
            .active(move |s| s.bg(bg_active).pt(px(1.0)));
    }

    if top_sheen && !disabled {
        el = el.child(top_light(
            7.0,
            with_alpha(gpui::white(), if th.dark { 0.32 } else { 0.24 }),
        ));
    }

    if let Some(ic) = leading {
        let filled = matches!(variant, ButtonVariant::Primary);
        el = el.child(icon(ic, 14.5, filled, fg));
    }

    if !label.is_empty() {
        el = el.child(label);
    }
    el
}

/// Compact pill button for toolbars, filters, and inline actions.
pub fn compact_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    leading: Option<Icon>,
    trailing: Option<Icon>,
    active: bool,
    disabled: bool,
    th: &YeduTheme,
) -> Stateful<Div> {
    let (bg, border, fg, fill_icon) = if active {
        (
            with_alpha(th.mauve, if th.dark { 0.18 } else { 0.13 }),
            with_alpha(th.mauve, if th.dark { 0.42 } else { 0.32 }),
            th.mauve_ink,
            true,
        )
    } else {
        (
            with_alpha(th.surface0, 0.0),
            with_alpha(th.surface0, 0.0),
            th.subtext1,
            false,
        )
    };

    let hover_bg = if active {
        with_alpha(th.mauve, if th.dark { 0.24 } else { 0.18 })
    } else {
        th.hover_fill
    };
    let hover_fg = if active { th.mauve_ink } else { th.text };

    let label = label.into();
    let icon_only = label.is_empty() && trailing.is_none();
    let mut el = div()
        .id(id)
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .gap(th.sz(6.0))
        .h(th.sz(28.0))
        .px(th.sz(if icon_only { 7.5 } else { 10.0 }))
        .rounded(px(7.0))
        .border_1()
        .border_color(border)
        .bg(bg)
        .text_size(th.sz(12.5))
        .font_weight(if active {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::MEDIUM
        })
        .text_color(fg)
        .whitespace_nowrap();

    if disabled {
        el = el.opacity(0.38).cursor(CursorStyle::Arrow);
    } else {
        el = el
            .cursor(CursorStyle::PointingHand)
            .hover(move |s| s.bg(hover_bg).text_color(hover_fg));
    }

    if let Some(ic) = leading {
        el = el.child(icon(ic, 14.5, fill_icon, fg));
    }
    if !label.is_empty() {
        el = el.child(label);
    }
    if let Some(ic) = trailing {
        el = el.child(icon(ic, 11.0, false, with_alpha(fg, 0.78)));
    }
    el
}

/// Square icon-only button with optional live notification dot.
pub fn icon_button(
    id: impl Into<ElementId>,
    which: Icon,
    active: bool,
    dot_color: Option<Hsla>,
    th: &YeduTheme,
) -> Stateful<Div> {
    let fg = if active { th.mauve_ink } else { th.subtext1 };
    let bg = if active {
        with_alpha(th.mauve, if th.dark { 0.18 } else { 0.13 })
    } else {
        with_alpha(th.surface0, 0.0)
    };
    let hover_bg = th.hover_fill;
    let text_hover = th.text;

    let mut el = div()
        .id(id)
        .relative()
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .w(th.sz(30.0))
        .h(th.sz(30.0))
        .rounded(px(7.0))
        .bg(bg)
        .cursor(CursorStyle::PointingHand)
        .hover(move |s| s.bg(hover_bg).text_color(text_hover))
        .child(icon(which, 16.0, active, fg));

    if let Some(dot) = dot_color {
        el = el.child(
            div()
                .absolute()
                .top(th.sz(5.0))
                .right(th.sz(5.0))
                .w(th.sz(6.0))
                .h(th.sz(6.0))
                .rounded_full()
                .bg(dot)
                .border_1()
                .border_color(th.crust),
        );
    }
    el
}

/// The radius of a [`card`] inside its border.
pub const CARD_INNER_RADIUS: f32 = 13.0;

/// Raised Level-2 Catppuccin card with hairline border, ambient shadow, and subtle top-edge highlight.
pub fn card(th: &YeduTheme) -> Div {
    div()
        .relative()
        .overflow_hidden()
        .bg(th.card_bg)
        .border_1()
        .border_color(th.card_border)
        .rounded(px(14.0))
        .shadow(th.card_shadow())
        .child(top_light(CARD_INNER_RADIUS, th.card_top_highlight))
}

/// Subtle underline sub-tab with glowing Mauve active indicator.
pub fn sub_tab(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    badge: Option<String>,
    selected: bool,
    th: &YeduTheme,
) -> Stateful<Div> {
    let fg = if selected { th.text } else { th.muted };
    let hover_fg = th.text;
    let hover_bg = with_alpha(th.surface0, 0.45);

    let mut inner = div()
        .flex()
        .items_center()
        .gap(th.sz(6.0))
        .px(th.sz(12.0))
        .py(th.sz(7.0))
        .rounded(px(7.0))
        .text_size(th.sz(13.5))
        .font_weight(if selected {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::MEDIUM
        })
        .text_color(fg)
        .whitespace_nowrap()
        .child(label.into());

    if let Some(count) = badge {
        inner = inner.child(
            div()
                .px(px(6.0))
                .py(px(1.0))
                .rounded_full()
                .bg(if selected {
                    with_alpha(th.mauve, 0.20)
                } else {
                    with_alpha(th.surface0, 0.80)
                })
                .text_size(gpui::rems(11.0 / 16.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(if selected { th.mauve_ink } else { th.muted })
                .child(count),
        );
    }

    let mut root = div()
        .id(id)
        .relative()
        .flex()
        .flex_col()
        .items_center()
        .cursor(CursorStyle::PointingHand)
        .pb(px(5.0))
        .hover(move |s| s.text_color(hover_fg))
        .child(inner.hover(move |s| {
            if !selected {
                s.bg(hover_bg).text_color(hover_fg)
            } else {
                s
            }
        }));

    if selected {
        root = root.child(
            div()
                .absolute()
                .bottom_0()
                .left(px(10.0))
                .right(px(10.0))
                .h(px(2.5))
                .rounded_full()
                .bg(th.mauve),
        );
    }

    root
}

/// Recessed segmented control track (`Chinese | Korean`, `Year | Month | Week | Day`, etc.).
/// Callers in full-width vertical blocks that need multi-row wrapping can opt in with `.flex_wrap()`;
/// keeping the default unwrapped prevents Taffy from collapsing tracks inside `setting_row` to
/// single-item width and overflowing vertically onto subsequent rows.
pub fn segmented_track(th: &YeduTheme) -> Div {
    div()
        .max_w_full()
        .flex()
        .items_center()
        .gap(px(2.0))
        .p(px(3.0))
        .rounded(px(9.0))
        .bg(th.crust)
        .border_1()
        .border_color(th.hairline)
}

/// Single option inside [`segmented_track`].
pub fn segmented_item(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    selected: bool,
    th: &YeduTheme,
) -> Stateful<Div> {
    let hover_text = th.text;
    let mut el = div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .h(th.sz(26.0))
        .px(th.sz(12.0))
        .rounded(px(6.5))
        .text_size(gpui::rems(12.5 / 16.0))
        .font_weight(if selected {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::MEDIUM
        })
        .cursor(CursorStyle::PointingHand)
        .whitespace_nowrap()
        .child(label.into());

    if selected {
        el = el
            .bg(if th.dark { th.surface0 } else { th.card_bg })
            .border_1()
            .border_color(with_alpha(th.surface1, 0.85))
            .text_color(th.text)
            .shadow(th.card_shadow());
    } else {
        el = el
            .border_1()
            .border_color(with_alpha(th.crust, 0.0))
            .text_color(th.muted)
            .hover(move |s| s.text_color(hover_text));
    }
    el
}

/// Tactile Catppuccin pill switch.
pub fn toggle_switch(id: impl Into<ElementId>, on: bool, th: &YeduTheme) -> Stateful<Div> {
    let track_bg = if on { th.mauve } else { th.surface1 };
    let thumb_bg = if on { th.on_accent } else { th.text };
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .w(th.sz(38.0))
        .h(th.sz(22.0))
        .p(th.sz(3.0))
        .rounded_full()
        .bg(track_bg)
        .cursor(CursorStyle::PointingHand)
        .when(on, |d| d.justify_end())
        .when(!on, |d| d.justify_start())
        .child(
            div()
                .w(th.sz(16.0))
                .h(th.sz(16.0))
                .rounded_full()
                .bg(thumb_bg),
        )
}

/// Sleek rounded pill progress bar with subtle gradient fill.
pub fn progress_bar(
    fraction: f32,
    height_px: f32,
    fill_start: Hsla,
    fill_end: Hsla,
    th: &YeduTheme,
) -> Div {
    let pct = fraction.clamp(0.0, 1.0);
    div()
        .w_full()
        .h(px(height_px))
        .rounded_full()
        .overflow_hidden()
        .bg(with_alpha(th.surface0, if th.dark { 0.85 } else { 0.90 }))
        .child(
            div()
                .h_full()
                .w(gpui::relative(pct))
                .rounded_full()
                .bg(linear_gradient(
                    90.0,
                    linear_color_stop(fill_start, 0.0),
                    linear_color_stop(fill_end, 1.0),
                )),
        )
}

/// Colour-coded difficulty badge pill.
pub fn difficulty_pill(d: Difficulty, th: &YeduTheme) -> Div {
    let (fill, border, text, label) = th.difficulty_style(d);
    div()
        .flex()
        .flex_none()
        .items_center()
        .px(th.sz(8.5))
        .py(th.sz(2.5))
        .rounded_full()
        .bg(fill)
        .border_1()
        .border_color(border)
        .text_size(gpui::rems(11.5 / 16.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(text)
        .whitespace_nowrap()
        .child(label)
}

/// General small pill badge (script, HSK level, format, etc.).
pub fn pill_badge(label: impl Into<SharedString>, tint: Hsla, ink: Hsla, dark: bool) -> Div {
    pill_shell(tint, ink, dark).child(label.into())
}

/// A [`pill_badge`] without its label.
pub fn pill_shell(tint: Hsla, ink: Hsla, dark: bool) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .px(gpui::rems(7.5 / 16.0))
        .py(gpui::rems(2.0 / 16.0))
        .rounded(px(6.0))
        .bg(with_alpha(tint, if dark { 0.16 } else { 0.12 }))
        .border_1()
        .border_color(with_alpha(tint, if dark { 0.32 } else { 0.26 }))
        .text_size(gpui::rems(11.0 / 16.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(ink)
        .whitespace_nowrap()
}

/// Monospace keyboard shortcut keycap (`Ctrl+F`, `Esc`).
pub fn keycap(label: impl Into<SharedString>, th: &YeduTheme) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .px(th.sz(6.0))
        .py(th.sz(1.5))
        .rounded(px(5.0))
        .bg(th.crust)
        .border_1()
        .border_color(th.surface1)
        .text_size(gpui::rems(10.5 / 16.0))
        .font_weight(FontWeight::MEDIUM)
        .text_color(th.muted)
        .whitespace_nowrap()
        .child(label.into())
}

/// Uppercase editorial kicker label (`CONTINUE READING`).
pub fn kicker(label: impl Into<SharedString>, color: Hsla) -> Div {
    div()
        .text_size(gpui::rems(11.0 / 16.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(color)
        .child(label.into())
}

/// Whether the literary font suits `text`: it is a font for Chinese, Japanese
/// and Korean, and its Latin letters are a handwriting.
pub fn has_east_asian(text: &str) -> bool {
    text.chars()
        .any(|c| matches!(c as u32, 0x1100..=0x11FF | 0x2E80..=0xD7FF | 0xF900..=0xFAFF | 0xFF00..=0xFFEF | 0x20000..=0x3FFFF))
}

/// The literary font, or the interface's for a text in Latin letters.
pub fn literary_font(text: &str) -> &'static str {
    if has_east_asian(text) {
        FONT_LITERARY
    } else {
        FONT_UI
    }
}

/// Realistic paperback book cover (`1 : 1.42` ratio) with subtle left spine crease,
/// soft shadow, real EPUB image when available, or bespoke Catppuccin literary fallback.
pub fn book_cover(
    title: &str,
    cover_img: Option<Arc<RenderImage>>,
    accent: Hsla,
    width_px: f32,
    height_px: f32,
    lifted: bool,
    th: &YeduTheme,
) -> Div {
    let radius = (width_px * 0.06).clamp(6.0, 12.0);
    // Inside the border.
    let inner = radius - 1.0;
    let mut frame = div()
        .relative()
        .flex_none()
        .w(px(width_px))
        .h(px(height_px))
        .rounded(px(radius))
        .overflow_hidden()
        .border_1()
        .border_color(with_alpha(gpui::white(), if th.dark { 0.11 } else { 0.26 }))
        .shadow(th.cover_shadow(lifted));

    if let Some(image) = cover_img {
        frame = frame.child(
            img(image)
                .size_full()
                .rounded(px(inner))
                .object_fit(ObjectFit::Cover),
        );
    } else {
        // Literary typographic paperback fallback using LXGW WenKai + Catppuccin tones
        let top_c = mix(accent, th.crust, if th.dark { 0.36 } else { 0.24 });
        let bot_c = mix(accent, th.mantle, if th.dark { 0.14 } else { 0.10 });
        let mut title_size = (width_px * 0.13).clamp(11.0, 22.0);
        let mut pad = (width_px * 0.11).clamp(8.0, 18.0);
        if !has_east_asian(title) {
            // Small enough that no word breaks in two.
            pad = (width_px * 0.11).clamp(4.0, 18.0);
            let longest = title
                .split_inclusive([' ', '-'])
                .map(|w| {
                    w.trim_end()
                        .chars()
                        .map(crate::reader_state::char_width_em)
                        .sum::<f32>()
                })
                .fold(1.0, f32::max);
            title_size = title_size.min((width_px - 2.0 - pad * 2.0) / (longest * 1.12));
            title_size = title_size.max(4.0);
        }
        frame = frame
            .bg(linear_gradient(
                155.0,
                linear_color_stop(top_c, 0.0),
                linear_color_stop(bot_c, 1.0),
            ))
            .child(
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .justify_between()
                    .p(px(pad))
                    .child(
                        div()
                            .w(px((width_px * 0.24).clamp(16.0, 36.0)))
                            .h(px(2.5))
                            .rounded_full()
                            .bg(with_alpha(accent, 0.85)),
                    )
                    .child(
                        div()
                            .font_family(SharedString::from(literary_font(title)))
                            .text_size(px(title_size))
                            .line_height(px(title_size * 1.32))
                            .text_color(th.text)
                            .overflow_hidden()
                            .child(title.to_owned()),
                    )
                    .child(
                        div()
                            .text_size(px((title_size * 0.56).max(9.0)))
                            .text_color(with_alpha(th.subtext1, 0.72))
                            .child("夜读"),
                    ),
            );
    }

    // Subtle bound-book left spine crease + specular highlight
    frame =
        frame
            .child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left_0()
                    .w(px(8.0))
                    .overflow_hidden()
                    // Wide enough for the whole round corner; the crease ends after 8 pixels.
                    .child(div().w(px(inner * 2.0)).h_full().rounded_l(px(inner)).bg(
                        linear_gradient(
                            90.0,
                            linear_color_stop(with_alpha(gpui::black(), 0.28), 0.0),
                            linear_color_stop(with_alpha(gpui::white(), 0.10), 2.2 / inner),
                        ),
                    )),
            )
            .child(top_light(inner, with_alpha(gpui::white(), 0.18)));

    frame
}

/// Floating Level-3 dropdown / popover shell.
pub fn popover_surface(th: &YeduTheme) -> Div {
    div()
        .bg(th.popover_bg)
        .border_1()
        .border_color(th.popover_border)
        .rounded(px(11.0))
        .shadow(th.popover_shadow())
        .p(px(6.0))
}

/// Single row inside a [`popover_surface`] dropdown menu.
pub fn menu_row(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    leading: Option<Icon>,
    shortcut: Option<&'static str>,
    th: &YeduTheme,
) -> Stateful<Div> {
    let hover_bg = th.hover_fill;
    let text_c = th.text;
    let mut row = div()
        .id(id)
        .flex()
        .items_center()
        .justify_between()
        .gap(th.sz(16.0))
        .min_h(th.sz(30.0))
        .py(th.sz(4.0))
        .px(th.sz(10.0))
        .rounded(px(7.0))
        .cursor(CursorStyle::PointingHand)
        .text_size(gpui::rems(13.0 / 16.0))
        .text_color(text_c)
        .hover(move |s| s.bg(hover_bg));

    let mut left = div()
        .flex()
        .items_center()
        .gap(th.sz(9.0))
        .whitespace_nowrap();
    if let Some(ic) = leading {
        left = left.child(icon(ic, 14.5, false, th.subtext1));
    }
    left = left.child(label.into());
    row = row.child(left);

    if let Some(sc) = shortcut {
        row = row.child(keycap(sc, th));
    }
    row
}

/// Single row inside a [`popover_surface`] dropdown menu with a trailing Reed icon
/// (e.g. `Icon::Confirm` for the active choice or `Icon::Next` for a submenu).
pub fn menu_row_trailing(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    leading: Option<Icon>,
    trailing: Option<Icon>,
    th: &YeduTheme,
) -> Stateful<Div> {
    let hover_bg = th.hover_fill;
    let text_c = th.text;
    let mut row = div()
        .id(id)
        .flex()
        .items_center()
        .justify_between()
        .gap(th.sz(16.0))
        .min_h(th.sz(30.0))
        .py(th.sz(4.0))
        .px(th.sz(10.0))
        .rounded(px(7.0))
        .cursor(CursorStyle::PointingHand)
        .text_size(gpui::rems(13.0 / 16.0))
        .text_color(text_c)
        .hover(move |s| s.bg(hover_bg));

    let mut left = div()
        .flex()
        .items_center()
        .gap(th.sz(9.0))
        .whitespace_nowrap();
    if let Some(ic) = leading {
        left = left.child(icon(ic, 14.5, false, th.subtext1));
    }
    left = left.child(label.into());
    row = row.child(left);

    if let Some(ic) = trailing {
        let color = if ic == Icon::Confirm {
            th.mauve_ink
        } else {
            th.muted
        };
        row = row.child(icon(ic, 13.0, ic == Icon::Confirm, color));
    }
    row
}

/// Thin horizontal divider.
pub fn divider_h(th: &YeduTheme) -> Div {
    div().w_full().h(px(1.0)).my(px(4.0)).bg(th.hairline)
}

/// Thin vertical divider for toolbars.
pub fn divider_v(height_px: f32, th: &YeduTheme) -> Div {
    div()
        .w(px(1.0))
        .h(th.sz(height_px))
        .mx(px(4.0))
        .bg(th.hairline)
}

/// Full-width subtle section bar (e.g. Dictionary popup headers) so section boundaries
/// stay visually distinct from rounded metadata pill badges.
pub fn section_bar(
    id: impl Into<ElementId>,
    label: impl IntoElement,
    collapsed: bool,
    fg: Hsla,
    rule_color: Hsla,
    hover_bg: Hsla,
    th: &YeduTheme,
) -> Stateful<Div> {
    div()
        .id(id)
        .w_full()
        .flex()
        .items_center()
        .gap(th.sz(6.0))
        .px(th.sz(6.0))
        .py(th.sz(4.0))
        .rounded(px(6.0))
        .cursor(CursorStyle::PointingHand)
        .hover(move |s| s.bg(hover_bg))
        .child(icon(
            if collapsed { Icon::Next } else { Icon::Expand },
            10.5,
            false,
            fg,
        ))
        .child(
            div()
                .flex_none()
                .text_size(gpui::rems(11.0 / 16.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(fg)
                .whitespace_nowrap()
                .child(label),
        )
        .child(div().flex_1().h(px(1.0)).bg(rule_color))
}

/// Actionable empty-state view following KDE HIG's `PlaceholderMessage` pattern
/// (icon + heading + concise explanation + optional primary action button).
pub fn placeholder_message(
    which: Icon,
    title: impl Into<SharedString>,
    subtitle: impl Into<SharedString>,
    action: Option<AnyElement>,
    th: &YeduTheme,
) -> Div {
    card(th)
        .w_full()
        .px(th.sz(28.0))
        .py(th.sz(36.0))
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(th.sz(10.0))
        .child(
            div()
                .w(th.sz(44.0))
                .h(th.sz(44.0))
                .rounded(px(12.0))
                .bg(with_alpha(th.mauve, if th.dark { 0.14 } else { 0.10 }))
                .border_1()
                .border_color(with_alpha(th.mauve, if th.dark { 0.28 } else { 0.22 }))
                .flex()
                .items_center()
                .justify_center()
                .child(icon(which, 22.0, false, th.mauve_ink)),
        )
        .child(
            div()
                .text_size(th.sz(15.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(th.text)
                .child(title.into()),
        )
        .child(
            div()
                .max_w(th.sz(460.0))
                .text_center()
                .text_size(th.sz(12.5))
                .line_height(th.sz(18.0))
                .text_color(th.muted)
                .child(subtitle.into()),
        )
        .when_some(action, |d, btn| d.child(div().pt(th.sz(6.0)).child(btn)))
}

/// Inline two-step destructive confirmation button: first click arms (`Confirm …?`),
/// second click executes. Eliminates accidental one-click bulk wipes.
pub fn two_step_danger_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    confirm_label: impl Into<SharedString>,
    leading: Option<Icon>,
    armed: bool,
    th: &YeduTheme,
) -> Stateful<Div> {
    if armed {
        let mut el = div()
            .id(id)
            .flex()
            .items_center()
            .justify_center()
            .gap(th.sz(6.0))
            .h(th.sz(30.0))
            .px(th.sz(12.0))
            .rounded(px(7.0))
            .bg(th.red)
            .border_1()
            .border_color(th.red)
            .text_size(th.sz(12.5))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(th.on_accent)
            .cursor(CursorStyle::PointingHand)
            .whitespace_nowrap()
            .hover({
                let hover_bg = mix(gpui::white(), th.red, 0.14);
                move |s| s.bg(hover_bg)
            });
        el = el.child(icon(Icon::Warning, 13.5, true, th.on_accent));
        el.child(confirm_label.into())
    } else {
        let mut el = div()
            .id(id)
            .flex()
            .items_center()
            .justify_center()
            .gap(th.sz(6.0))
            .h(th.sz(30.0))
            .px(th.sz(11.0))
            .rounded(px(7.0))
            .bg(with_alpha(th.red, 0.12))
            .border_1()
            .border_color(with_alpha(th.red, 0.30))
            .text_size(th.sz(12.5))
            .font_weight(FontWeight::MEDIUM)
            .text_color(th.red_ink)
            .cursor(CursorStyle::PointingHand)
            .whitespace_nowrap()
            .hover({
                let hover_bg = with_alpha(th.red, 0.22);
                move |s| s.bg(hover_bg)
            });
        if let Some(ic) = leading {
            el = el.child(icon(ic, 13.5, false, th.red_ink));
        }
        el.child(label.into())
    }
}

/// Unified KDE-HIG modal shell (`rounded(14)`, `popover_border`, consistent `48px`
/// header with title + optional badge + `icon_button` close, body slot, and optional
/// sticky footer).
#[allow(clippy::too_many_arguments)]
pub fn modal_frame(
    width_px: f32,
    height_px: Option<f32>,
    title: impl Into<SharedString>,
    badge: Option<AnyElement>,
    close_btn: AnyElement,
    body: AnyElement,
    footer: Option<AnyElement>,
    th: &YeduTheme,
) -> Div {
    let mut shell = div()
        .relative()
        .w(th.sz(width_px))
        .max_w_full()
        .max_h_full()
        .rounded(px(14.0))
        .bg(th.base)
        .border_1()
        .border_color(th.popover_border)
        .shadow(th.popover_shadow())
        .overflow_hidden()
        .flex()
        .flex_col();
    if let Some(h) = height_px {
        shell = shell.h(th.sz(h));
    }

    let header = div()
        .h(th.sz(48.0))
        .flex_none()
        .px(th.sz(18.0))
        .border_b_1()
        .border_color(th.hairline)
        .flex()
        .items_center()
        .justify_between()
        .gap(th.sz(10.0))
        .child(
            div()
                .flex()
                .items_center()
                .gap(th.sz(10.0))
                .min_w_0()
                .child(
                    div()
                        .text_size(th.sz(15.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(th.text)
                        .truncate()
                        .child(title.into()),
                )
                .when_some(badge, |d, b| d.child(b)),
        )
        .child(close_btn);

    let body_el = if height_px.is_some() {
        body
    } else {
        div()
            .id("modal-frame-body")
            .w_full()
            .flex_auto()
            .min_h_0()
            .overflow_y_scroll()
            .child(body)
            .into_any_element()
    };

    shell = shell.child(header).child(body_el);
    if let Some(ft) = footer {
        shell = shell.child(
            div()
                .flex_none()
                .w_full()
                .px(th.sz(18.0))
                .py(th.sz(12.0))
                .border_t_1()
                .border_color(th.hairline)
                .rounded_b(px(CARD_INNER_RADIUS))
                .bg(th.mantle)
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .justify_end()
                        .gap(th.sz(10.0))
                        .child(ft),
                ),
        );
    }
    shell
}

/// Standardized two-pane modal frame (left navigation rail + 48 px header + content body)
/// used by Settings and Vocabulary so both share identical geometry and chrome tokens.
#[allow(clippy::too_many_arguments)]
pub fn modal_frame_with_rail(
    width_px: f32,
    height_px: f32,
    rail: AnyElement,
    title: impl Into<SharedString>,
    badge: Option<AnyElement>,
    close_btn: AnyElement,
    body: AnyElement,
    th: &YeduTheme,
) -> Div {
    div()
        .relative()
        .w(th.sz(width_px))
        .max_w_full()
        .h(th.sz(height_px))
        .max_h_full()
        .rounded(px(14.0))
        .overflow_hidden()
        .bg(th.base)
        .border_1()
        .border_color(th.popover_border)
        .shadow(th.popover_shadow())
        .flex()
        .child(rail)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .h_full()
                .flex()
                .flex_col()
                .child(
                    div()
                        .w_full()
                        .h(th.sz(48.0))
                        .flex_none()
                        .px(px(20.0))
                        .border_b_1()
                        .border_color(th.hairline)
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(th.sz(10.0))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .min_w_0()
                                .child(
                                    div()
                                        .text_size(th.sz(15.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(th.text)
                                        .truncate()
                                        .child(title.into()),
                                )
                                .when_some(badge, |d, b| d.child(b)),
                        )
                        .child(close_btn),
                )
                .child(body),
        )
}

/// Dashed dropzone border helper for Empty-Library welcome.
pub fn dropzone_card(th: &YeduTheme, content: AnyElement) -> Div {
    div()
        .w_full()
        .p(px(40.0))
        .rounded(px(16.0))
        .bg(with_alpha(th.card_bg, 0.72))
        .border_2()
        .border_color(with_alpha(th.mauve, if th.dark { 0.34 } else { 0.28 }))
        .border_dashed()
        .child(content)
}

/// Native GPUI tooltip view (floats above modals, scroll areas, and window edges).
pub struct YeduTooltip {
    title: String,
    lines: Vec<String>,
    hint: Option<String>,
    dark: bool,
}

impl gpui::Render for YeduTooltip {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = (f32::from(window.rem_size()) / 16.0).clamp(0.75, 1.50);
        let th = window
            .root::<crate::app::YeduApp>()
            .flatten()
            .map(|app| app.read(cx).theme())
            .filter(|t| t.dark == self.dark)
            .unwrap_or_else(|| YeduTheme::for_dark(self.dark))
            .with_scale(scale);
        let est_px = |s: &str, ch_px: f32| -> f32 {
            s.chars()
                .map(|c| {
                    if c.is_ascii() {
                        ch_px * 0.56
                    } else {
                        ch_px * 1.05
                    }
                })
                .sum::<f32>()
        };
        let mut content_w = est_px(&self.title, 12.0 * scale);
        for line in &self.lines {
            content_w = content_w.max(est_px(line, 11.0 * scale));
        }
        if let Some(hint) = &self.hint {
            content_w = content_w.max(est_px(hint, 10.5 * scale));
        }
        // Explicit width guarantees Taffy passes AvailableSpace::Definite to text
        // measurement so multi-line wrapped tooltips always grow vertically to fit.
        let box_w = (content_w + 26.0 * scale).clamp(96.0 * scale, 340.0 * scale);

        let mut box_el = div()
            .w(px(box_w))
            .px(th.sz(11.0))
            .py(th.sz(8.0))
            .rounded(px(9.0))
            .bg(th.popover_bg)
            .border_1()
            .border_color(th.popover_border)
            .shadow(th.popover_shadow())
            .font_family(SharedString::from(FONT_UI))
            .map(|mut el| {
                el.style().text.get_or_insert_default().font_fallbacks = Some(
                    crate::icons::cjk_fallbacks(hanstat_reading_core::lang::Lang::Zh),
                );
                el
            })
            .flex()
            .flex_col()
            .gap(th.sz(3.0))
            .child(
                div()
                    .w_full()
                    .text_size(gpui::rems(12.0 / 16.0))
                    .font_weight(if self.lines.is_empty() && self.hint.is_none() {
                        FontWeight::MEDIUM
                    } else {
                        FontWeight::SEMIBOLD
                    })
                    .line_height(th.sz(17.0))
                    .text_color(th.text)
                    .child(self.title.clone()),
            );

        for line in &self.lines {
            box_el = box_el.child(
                div()
                    .w_full()
                    .text_size(gpui::rems(11.0 / 16.0))
                    .line_height(th.sz(16.0))
                    .text_color(th.subtext1)
                    .child(line.clone()),
            );
        }

        if let Some(hint) = &self.hint {
            box_el = box_el.child(
                div()
                    .w_full()
                    .pt(th.sz(2.0))
                    .text_size(gpui::rems(10.5 / 16.0))
                    .line_height(th.sz(15.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(th.mauve_ink)
                    .child(hint.clone()),
            );
        }

        box_el
    }
}

/// Attach a concise single-line Catppuccin tooltip to any `Stateful<Div>`.
pub fn tip(
    text: impl Into<String>,
    dark: bool,
) -> impl Fn(&mut Window, &mut gpui::App) -> AnyView + 'static {
    let title = text.into();
    move |_window, cx| {
        let title = title.clone();
        cx.new(move |_| YeduTooltip {
            title,
            lines: Vec::new(),
            hint: None,
            dark,
        })
        .into()
    }
}

/// Attach a rich multi-line Catppuccin tooltip (title + detail lines + optional action hint).
pub fn rich_tip(
    title: impl Into<String>,
    lines: Vec<String>,
    hint: Option<String>,
    dark: bool,
) -> impl Fn(&mut Window, &mut gpui::App) -> AnyView + 'static {
    let title = title.into();
    move |_window, cx| {
        let title = title.clone();
        let lines = lines.clone();
        let hint = hint.clone();
        cx.new(move |_| YeduTooltip {
            title,
            lines,
            hint,
            dark,
        })
        .into()
    }
}

/// Clamp a nested vertical scroll offset after GPUI's built-in scroll listener runs and
/// return `(clamped_y, consumed)` where `consumed` is `true` when the inner list actually
/// scrolled and should stop propagation so outer scroll containers do not move with it.
pub(crate) fn clamp_nested_scroll_y(
    prev_y: gpui::Pixels,
    raw_y: gpui::Pixels,
    max_y: gpui::Pixels,
) -> (gpui::Pixels, bool) {
    let max_y = max_y.max(px(0.0));
    let old_y = prev_y.clamp(-max_y, px(0.0));
    let new_y = raw_y.clamp(-max_y, px(0.0));
    let consumed = (new_y - old_y).abs() > px(0.01);
    (new_y, consumed)
}

/// Bind a persistent scroll handle to a nested `UniformList` so wheel scrolling moves the
/// list instead of simultaneously scrolling an enclosing `.overflow_y_scroll()` container,
/// while still chaining to the outer container once the list hits its top or bottom edge
/// (or when the list does not overflow).
pub fn bind_nested_uniform_list_scroll(
    list: gpui::UniformList,
    handle: gpui::UniformListScrollHandle,
) -> gpui::UniformList {
    let base = handle.0.borrow().base_handle.clone();
    let prev_y = std::cell::Cell::new(base.offset().y);
    list.track_scroll(handle).on_scroll_wheel(move |_, _, cx| {
        let max_y = base.max_offset().height;
        let raw = base.offset();
        let (new_y, consumed) = clamp_nested_scroll_y(prev_y.get(), raw.y, max_y);
        base.set_offset(gpui::point(raw.x, new_y));
        prev_y.set(new_y);
        if consumed {
            cx.stop_propagation();
        }
    })
}

/// Non-blocking KDE HIG (`Kirigami.InlineMessage`) banner with tinted surface,
/// semantic accent border, leading icon, title/description, and optional action.
pub fn inline_banner(
    ic: Icon,
    accent: Hsla,
    ink: Hsla,
    title: impl Into<SharedString>,
    body: impl Into<SharedString>,
    action: Option<AnyElement>,
    th: &YeduTheme,
) -> Div {
    let mut row = div()
        .w_full()
        .min_w_0()
        .overflow_hidden()
        .rounded(px(10.0))
        .bg(with_alpha(accent, if th.dark { 0.11 } else { 0.08 }))
        .border_1()
        .border_color(with_alpha(accent, if th.dark { 0.34 } else { 0.28 }))
        .px(px(14.0))
        .py(px(11.0))
        .flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .items_start()
                .gap(px(10.0))
                .child(div().pt(px(2.0)).child(icon(ic, 16.0, true, ink)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(
                            div()
                                .text_size(th.sz(13.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(th.text)
                                .child(title.into()),
                        )
                        .child(
                            div()
                                .text_size(th.sz(12.0))
                                .text_color(th.subtext1)
                                .child(body.into()),
                        ),
                ),
        );
    if let Some(act) = action {
        row = row.child(act);
    }
    row
}

/// Tactile selectable card (used in the Setup Wizard for Yes/No choices,
/// language cards, and downloadable items).
pub fn choice_card(id: impl Into<ElementId>, selected: bool, th: &YeduTheme) -> Stateful<Div> {
    let (bg, hover_bg, border) = if selected {
        (
            with_alpha(th.mauve, if th.dark { 0.14 } else { 0.09 }),
            with_alpha(th.mauve, if th.dark { 0.19 } else { 0.13 }),
            with_alpha(th.mauve, if th.dark { 0.65 } else { 0.55 }),
        )
    } else {
        (th.card_bg, th.hover_fill, th.card_border)
    };
    div()
        .id(id)
        .min_w_0()
        .overflow_hidden()
        .rounded(px(12.0))
        .bg(bg)
        .border_1()
        .border_color(border)
        .px(px(14.0))
        .py(px(12.0))
        .cursor(CursorStyle::PointingHand)
        .hover(move |s| s.bg(hover_bg))
}

#[allow(dead_code)]
fn _keep_border_style_import(_: BorderStyle) {}

#[cfg(test)]
mod tests {
    use super::clamp_nested_scroll_y;
    use gpui::px;

    #[test]
    fn nested_scroll_consumes_when_moving_within_bounds() {
        assert_eq!(
            clamp_nested_scroll_y(px(0.0), px(-60.0), px(500.0)),
            (px(-60.0), true)
        );
        assert_eq!(
            clamp_nested_scroll_y(px(-120.0), px(-60.0), px(500.0)),
            (px(-60.0), true)
        );
    }

    #[test]
    fn nested_scroll_consumes_tick_that_reaches_edge_then_chains() {
        assert_eq!(
            clamp_nested_scroll_y(px(-480.0), px(-540.0), px(500.0)),
            (px(-500.0), true)
        );
        assert_eq!(
            clamp_nested_scroll_y(px(-500.0), px(-560.0), px(500.0)),
            (px(-500.0), false)
        );
        assert_eq!(
            clamp_nested_scroll_y(px(-20.0), px(40.0), px(500.0)),
            (px(0.0), true)
        );
        assert_eq!(
            clamp_nested_scroll_y(px(0.0), px(60.0), px(500.0)),
            (px(0.0), false)
        );
    }

    #[test]
    fn nested_scroll_chains_when_list_does_not_overflow_or_shrinks() {
        assert_eq!(
            clamp_nested_scroll_y(px(0.0), px(-60.0), px(0.0)),
            (px(0.0), false)
        );
        assert_eq!(
            clamp_nested_scroll_y(px(-500.0), px(-520.0), px(460.0)),
            (px(-460.0), false)
        );
        assert_eq!(
            clamp_nested_scroll_y(px(-500.0), px(-400.0), px(460.0)),
            (px(-400.0), true)
        );
    }
}

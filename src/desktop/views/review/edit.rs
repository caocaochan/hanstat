//! The window that writes a new card or changes one.

use super::art::State;
use super::covers;
use crate::app::YeduApp;
use crate::components::{
    ButtonVariant, button, icon_button, segmented_item, segmented_track, tip, toggle_switch,
};
use crate::icons::{Icon, icon};
use crate::review_edit::{CardEditor, To};
use crate::theme::{YeduTheme, resolve_reader_theme, with_alpha};
use crate::views::reader::window_buttons;
use gpui::{
    AnimationExt, AnyElement, Context, CursorStyle, Decorations, Div, ExternalPaths, FontWeight,
    MouseButton, ObjectFit, SharedString, Stateful, Window, deferred, div, img, prelude::*, px,
    rems,
};
use hanstat_review::edit::{Field, Medium, Place};
use hanstat_review::own::{ALL, Own, TEXT_KINDS};
use hanstat_review::store::Role;

const WIDE: f32 = 860.0;
/// About how high it is with a new word.
const HIGH: f32 = 580.0;
/// The right column.
const SIDE: f32 = 270.0;

pub fn app_theme(window: &Window, cx: &gpui::App) -> YeduTheme {
    let app = window.root::<crate::app::YeduApp>().flatten();
    app.map_or_else(YeduTheme::mocha, |app| app.read(cx).theme())
}

impl Render for CardEditor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.prepare(window, cx);
        let th = app_theme(window, cx);
        let root = div()
            .id("card-editor")
            .size_full()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .on_drop(cx.listener(|e, files: &ExternalPaths, _, cx| {
                cx.stop_propagation();
                e.drop_files(files.paths(), To::default(), cx);
            }));
        if self.drawing.is_some() {
            return root.child(covers::page(self, &th, window, cx));
        }
        // Its top stays where it is while what is in it grows and shrinks.
        let free = window.viewport_size().height - th.sz(HIGH);
        let modal_id = crate::app::ResizableModal::Active(crate::app::ActiveModal::CardEditor);
        let (dlg, anchored_pos) = crate::views::modals::apply_modal_resize_window(
            dialog(self, &th, window, cx),
            modal_id,
            &th,
            window,
            cx,
        );
        let root_app_down = window.root::<YeduApp>().flatten();
        let root_app_click = root_app_down.clone();
        root.bg(th.scrim)
            .flex()
            .items_start()
            .justify_center()
            .p(th.sz(24.0))
            .pt((free * 0.45).max(th.sz(24.0)))
            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                if let Some(app) = &root_app_down {
                    app.update(cx, |a, _| {
                        a.modal_scrim_down = a.modal_resize_drag.is_none();
                    });
                }
            })
            .on_click(cx.listener(move |e, _, _, cx| {
                let allow = root_app_click
                    .as_ref()
                    .map(|app| app.update(cx, |a, _| std::mem::take(&mut a.modal_scrim_down)))
                    .unwrap_or(true);
                if allow {
                    let sure = !e.is_new();
                    e.leave(sure, cx);
                }
            }))
            .child(
                dlg.when_some(anchored_pos, |d, [x, y]| {
                    d.absolute().left(th.sz(x)).top(th.sz(y))
                })
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()),
            )
    }
}

/// Over the app. The page to draw on fills the window, with its buttons.
pub fn overlay(
    app: &YeduApp,
    th: &YeduTheme,
    window: &Window,
    cx: &mut Context<YeduApp>,
) -> Option<Stateful<Div>> {
    let editor = app.review.editor.clone()?;
    let whole = app.editor_fills_window(cx) && !window.is_fullscreen();
    let buttons = whole.then(|| {
        let csd = cfg!(target_os = "linux")
            && matches!(window.window_decorations(), Decorations::Client { .. });
        let rth = resolve_reader_theme(
            if th.dark {
                "catppuccin-mocha"
            } else {
                "catppuccin-latte"
            },
            &[],
        );
        let bar = div()
            .absolute()
            .top_0()
            .right_0()
            .h(th.sz(covers::BAR))
            .flex()
            .items_center();
        let (max, controls) = (window.is_maximized(), window.window_controls());
        window_buttons(bar, max, csd, controls, &rth, th, cx)
    });
    let reduce = app.reduce_motion;
    let shown = div().size_full().child(editor).with_animation(
        ("editor-enter", app.modal_epoch),
        crate::motion::editorial(reduce),
        |d, t| d.opacity(t),
    );
    let out = crate::views::modals::bind_modal_resize_scrim(
        div()
            .id("editor-over")
            .occlude()
            .absolute()
            .inset_0()
            .on_scroll_wheel(|_, _, cx| cx.stop_propagation()),
        app,
        cx,
    )
    .child(shown);
    Some(out.children(buttons))
}

fn dialog(
    e: &mut CardEditor,
    th: &YeduTheme,
    window: &mut Window,
    cx: &mut Context<CardEditor>,
) -> Div {
    let narrow = window.viewport_size().width < th.sz(720.0);
    let deck = e.is_new().then(|| deck_button(e, th, window, cx));
    let title = if e.is_new() { "New card" } else { "Edit card" };
    let head = div()
        .flex_none()
        .px(th.sz(26.0))
        .pt(th.sz(20.0))
        .flex()
        .items_center()
        .gap(th.sz(10.0))
        .child(
            div()
                .flex_1()
                .text_size(rems(21.0 / 16.0))
                .font_weight(FontWeight::SEMIBOLD)
                .child(title),
        )
        .children(deck)
        .child(
            icon_button("edit-close", Icon::Close, false, None, th)
                .on_click(cx.listener(|e, _, _, cx| e.leave(false, cx))),
        );
    let left = left(e, th, window, cx);
    let right = right(e, th, window, cx);
    let columns = if narrow {
        div().flex_col().child(left).child(right)
    } else {
        div()
            .child(left.flex_1().min_w_0())
            .child(right.w(th.sz(SIDE)).flex_none())
    };
    div()
        .w(th.sz(WIDE))
        .max_w_full()
        .max_h_full()
        .rounded(px(14.0))
        .bg(th.base)
        .border_1()
        .border_color(th.popover_border)
        .shadow(th.popover_shadow())
        .flex()
        .flex_col()
        .child(head)
        .children(e.can_change_kind().then(|| kinds(e, th, cx)))
        .child(
            div()
                .id("edit-body")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .track_scroll(&e.scroll)
                .px(th.sz(26.0))
                .pt(th.sz(16.0))
                .pb(th.sz(4.0))
                .child(
                    columns
                        .w_full()
                        .when(!narrow, |d| d.min_h(th.sz(372.0)))
                        .flex()
                        .items_start()
                        .gap(th.sz(if narrow { 12.0 } else { 32.0 })),
                ),
        )
        .child(foot(e, th, cx))
}

fn kinds(e: &CardEditor, th: &YeduTheme, cx: &mut Context<CardEditor>) -> Div {
    let mut track = segmented_track(th);
    let list: &[Own] = if e.is_new() { &ALL } else { &TEXT_KINDS };
    for &own in list {
        let name = own.label();
        let on = e.draft.own == Some(own);
        track = track.child(
            segmented_item(name, name, on, th)
                .on_click(cx.listener(move |e, _, _, cx| e.change_kind(own, cx))),
        );
    }
    div()
        .flex_none()
        .px(th.sz(26.0))
        .pt(th.sz(14.0))
        .flex()
        .child(track)
}

/// Where the new card goes.
pub fn deck_button(
    e: &CardEditor,
    th: &YeduTheme,
    window: &Window,
    cx: &mut Context<CardEditor>,
) -> Div {
    let open = e.deck_open;
    let label = div().max_w(th.sz(260.0)).truncate().child(e.deck_label());
    let shown = div()
        .id("edit-deck")
        .h(th.sz(36.0))
        .px(th.sz(14.0))
        .rounded(px(9.0))
        .bg(th.surface0)
        .border_1()
        .border_color(th.card_border)
        .flex()
        .items_center()
        .gap(th.sz(8.0))
        .cursor(CursorStyle::PointingHand)
        .hover(|s| s.bg(th.surface1))
        .text_size(rems(13.5 / 16.0))
        .font_weight(FontWeight::MEDIUM)
        .child(icon(Icon::Decks, 15.0, false, th.text))
        .child(label)
        .child(icon(Icon::Expand, 11.0, false, th.subtext1))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(cx.listener(move |e, _, _, cx| {
            (e.deck_open, e.new_deck) = (!open, None);
            cx.notify();
        }));
    let menu = open.then(|| deferred(deck_menu(e, th, window, cx)).with_priority(3));
    div().relative().flex_none().child(shown).children(menu)
}

fn deck_menu(
    e: &CardEditor,
    th: &YeduTheme,
    window: &Window,
    cx: &mut Context<CardEditor>,
) -> Stateful<Div> {
    let row = |id: SharedString, depth: u32, leading: Option<Icon>, name: String, on: bool| {
        div()
            .id(id)
            .w_full()
            .h(th.sz(32.0))
            .flex_none()
            .pl(th.sz(10.0 + 16.0 * depth.min(6) as f32))
            .pr(th.sz(10.0))
            .rounded(px(7.0))
            .flex()
            .items_center()
            .gap(th.sz(8.0))
            .cursor(CursorStyle::PointingHand)
            .hover(|s| s.bg(th.hover_fill))
            .text_size(rems(13.0 / 16.0))
            .when_some(leading, |d, ic| d.child(icon(ic, 14.0, false, th.subtext1)))
            .child(div().flex_1().min_w_0().truncate().child(name))
            .when(on, |d| {
                d.child(icon(Icon::Confirm, 13.0, false, th.mauve_ink))
            })
    };
    let mut list = div()
        .id("edit-decks")
        .max_h(th.sz(300.0))
        .overflow_y_scroll()
        .flex()
        .flex_col();
    for d in &e.decks {
        let (id, on) = (d.id, e.draft.deck == Some(d.id));
        let key = format!("edit-deck-{id}").into();
        list = list.child(
            row(key, d.depth, None, d.name.clone(), on)
                .on_click(cx.listener(move |e, _, _, cx| e.choose_deck(Some(id), cx))),
        );
    }
    let new = match &e.new_deck {
        Some(input) => div()
            .p(th.sz(4.0))
            .child(input.update(cx, |i, cx| {
                i.render_with_theme(th, window, cx).into_any_element()
            }))
            .into_any_element(),
        None => row(
            "edit-deck-new".into(),
            0,
            Some(Icon::Add),
            "New deck…".into(),
            false,
        )
        .on_click(cx.listener(|e, _, window, cx| e.name_deck(window, cx)))
        .into_any_element(),
    };
    div()
        .id("edit-deck-menu")
        .occlude()
        .absolute()
        .top(th.sz(41.0))
        .right_0()
        .w(th.sz(290.0))
        .p(th.sz(6.0))
        .rounded(px(12.0))
        .bg(th.popover_bg)
        .border_1()
        .border_color(th.popover_border)
        .shadow(th.popover_shadow())
        .on_mouse_down_out(cx.listener(|e, _, _, cx| {
            (e.deck_open, e.new_deck) = (false, None);
            cx.notify();
        }))
        .child(list)
        .children((!e.decks.is_empty()).then(|| div().my(th.sz(5.0)).h(px(1.0)).bg(th.hairline)))
        .child(new)
}

// ---------------------------------------------------------------- fields

fn left(
    e: &mut CardEditor,
    th: &YeduTheme,
    window: &mut Window,
    cx: &mut Context<CardEditor>,
) -> Div {
    let mut out = div().flex().flex_col().gap(th.sz(10.0));
    let own = e.draft.own;
    if own == Some(Own::Picture) {
        // The page to draw on comes as soon as there is a picture.
        let at = e.draft.fields.iter().position(|f| f.role == Role::Picture);
        return out.child(add_picture(e, at, 300.0, th, cx));
    }
    let mut more = vec![];
    for i in 0..e.draft.fields.len() {
        if e.hides(i) {
            continue;
        }
        match e.draft.fields[i].place {
            Place::Main => out = out.child(text_box(e, i, th, window, cx)),
            Place::Side => continue,
            Place::More => {
                more.push(i);
                continue;
            }
        }
        let role = e.draft.fields[i].role;
        if e.can_fill() && role == Role::Word {
            out = out.child(
                link(
                    "edit-fill",
                    Icon::Autofill,
                    "Fill in from your dictionaries",
                    th,
                )
                .tooltip(tip("Enter in the word does the same", th.dark))
                .on_click(cx.listener(|e, _, _, cx| e.fill(cx))),
            );
        }
        if e.has_gaps() && role == Role::Sentence {
            let same = link(
                "edit-gap-same",
                Icon::Add,
                "Same card as the last cloze",
                th,
            );
            let same = same
                .tooltip(tip("Ctrl+Shift+Alt+C", th.dark))
                .on_click(cx.listener(|e, _, _, cx| e.gap(true, cx)));
            out = out.child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(th.sz(18.0))
                    .child(
                        link("edit-gap", Icon::MakeCloze, "Make a cloze", th)
                            .tooltip(tip("Ctrl+Shift+C", th.dark))
                            .on_click(cx.listener(|e, _, _, cx| e.gap(false, cx))),
                    )
                    .children(e.draft.fields[i].text.contains("{{c").then_some(same)),
            );
        }
    }
    if more.is_empty() || e.is_new() {
        return out;
    }
    let open = e.more;
    let label = match (open, more.len()) {
        (true, _) => "Fewer fields".to_owned(),
        (_, 1) => "1 more field".to_owned(),
        (_, n) => format!("{n} more fields"),
    };
    let glyph = if open { Icon::Collapse } else { Icon::Expand };
    out = out.child(
        link("edit-more", glyph, label, th).on_click(cx.listener(|e, _, _, cx| {
            e.more = !e.more;
            cx.notify();
        })),
    );
    if open {
        for i in more {
            out = out.child(text_box(e, i, th, window, cx));
        }
    }
    out
}

fn link(
    id: &'static str,
    glyph: Icon,
    label: impl Into<SharedString>,
    th: &YeduTheme,
) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .gap(th.sz(8.0))
        .py(th.sz(1.0))
        .cursor(CursorStyle::PointingHand)
        .text_size(rems(13.5 / 16.0))
        .text_color(th.mauve_ink)
        .hover(|s| s.opacity(0.75))
        .child(icon(glyph, 14.0, false, th.mauve_ink))
        .child(label.into())
}

/// A field's box with its name.
pub fn frame(label: impl Into<SharedString>, on: bool, th: &YeduTheme) -> Div {
    let line = if on { 2.0 } else { 1.0 };
    div()
        .w_full()
        // A wider line doesn't move what is in it.
        .px(th.sz(12.0) - px(line))
        .pt(th.sz(8.0) - px(line))
        .pb(th.sz(9.0) - px(line))
        .rounded(px(10.0))
        .bg(th.mantle)
        .border(px(line))
        .border_color(if on { th.mauve } else { th.card_border })
        .flex()
        .flex_col()
        .gap(th.sz(1.0))
        .child(
            div()
                .text_size(rems(12.0 / 16.0))
                .text_color(th.muted)
                .child(label.into()),
        )
}

pub fn text_box(
    e: &CardEditor,
    at: usize,
    th: &YeduTheme,
    window: &Window,
    cx: &mut Context<CardEditor>,
) -> Stateful<Div> {
    let field = &e.draft.fields[at];
    let input = &e.inputs[at];
    let on = input.read(cx).is_focused(window);
    let weight = match (field.role, e.draft.own) {
        (Role::Word, Some(Own::Word | Own::Write) | None) => FontWeight::SEMIBOLD,
        _ => FontWeight::NORMAL,
    };
    let text = input.update(cx, |i, cx| {
        i.render_area(15.0, weight, th, cx).into_any_element()
    });
    let mut out = frame(field.label.clone(), on, th).child(text);
    if !field.media.is_empty() {
        let mut row = div().pt(th.sz(6.0)).flex().flex_wrap().gap(th.sz(6.0));
        for m in field.media.clone() {
            row = row.child(chip(e, at, &m, th, window, cx));
        }
        out = out.child(row);
    }
    let (name, focus) = (field.name.clone(), input.clone());
    let other = name != field.label;
    out.id(("edit-field", at))
        .cursor(CursorStyle::IBeam)
        .when(other, |d| {
            d.tooltip(tip(format!("“{name}” in the note type"), th.dark))
        })
        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
            cx.stop_propagation();
            focus.read(cx).focus(window);
        })
        .on_drop(cx.listener(move |e, files: &ExternalPaths, _, cx| {
            cx.stop_propagation();
            let to = To {
                focus: Some(at),
                ..To::default()
            };
            e.drop_files(files.paths(), to, cx);
        }))
}

/// A picture or a sound between the text.
fn chip(
    e: &CardEditor,
    at: usize,
    m: &Medium,
    th: &YeduTheme,
    window: &Window,
    cx: &mut Context<CardEditor>,
) -> Div {
    let name = m.name.clone();
    let remove = icon_button(
        SharedString::from(format!("edit-chip-{at}-{name}")),
        Icon::Close,
        false,
        None,
        th,
    )
    .size(th.sz(22.0));
    let of = name.clone();
    let remove = remove.on_click(cx.listener(move |e, _, _, cx| e.remove(at, &of, cx)));
    let row = div()
        .flex()
        .items_center()
        .gap(th.sz(6.0))
        .rounded(px(8.0))
        .bg(th.surface0)
        .cursor(CursorStyle::Arrow)
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
    if !m.sound {
        let shape = if m.height > 0 {
            (m.width as f32 / m.height as f32).clamp(0.4, 3.0)
        } else {
            1.0
        };
        let high = 74.0;
        return row
            .relative()
            .child(image(e, m, high * shape, high, th, window, cx))
            .child(
                div()
                    .absolute()
                    .top(th.sz(4.0))
                    .right(th.sz(4.0))
                    .rounded_full()
                    .bg(with_alpha(th.base, 0.85))
                    .child(remove),
            );
    }
    row.pl(th.sz(4.0))
        .pr(th.sz(4.0))
        .h(th.sz(30.0))
        .child(play(at, m, th, cx))
        .child(
            div()
                .max_w(th.sz(200.0))
                .truncate()
                .text_size(rems(13.0 / 16.0))
                .child(name),
        )
        .child(remove)
}

fn play(at: usize, m: &Medium, th: &YeduTheme, cx: &mut Context<CardEditor>) -> Stateful<Div> {
    let id = SharedString::from(format!("edit-play-{at}-{}", m.name));
    let file = m.file.clone();
    let about = if file.is_some() {
        "Play"
    } else {
        "This sound is missing"
    };
    icon_button(id, Icon::Play, false, None, th)
        .size(th.sz(24.0))
        .tooltip(tip(about, th.dark))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(cx.listener(move |e, _, _, cx| match &file {
            Some(f) => e.play(f.clone(), cx),
            None => e.fail("This sound is missing".into(), cx),
        }))
}

/// A picture that fills its place.
fn image(
    e: &CardEditor,
    m: &Medium,
    wide: f32,
    high: f32,
    th: &YeduTheme,
    window: &Window,
    cx: &mut Context<CardEditor>,
) -> Div {
    let out = div()
        .flex_none()
        .w(th.sz(wide))
        .h(th.sz(high))
        .rounded(px(9.0))
        .overflow_hidden()
        .bg(with_alpha(th.surface1, 0.5));
    let Some(file) = &m.file else {
        return out
            .flex()
            .items_center()
            .justify_center()
            .text_size(rems(12.0 / 16.0))
            .text_color(th.muted)
            .child("Missing");
    };
    // As wide as it has to be to fill the place.
    let shape = m.width.max(1) as f32 / m.height.max(1) as f32;
    let need = wide.max(high * shape).min(wide * 4.0);
    let dots = f32::from(th.sz(need)) * window.scale_factor();
    let dots = if m.ending == "svg" || m.width == 0 {
        dots
    } else {
        dots.min(m.width as f32)
    };
    let (file, svg) = (file.clone(), m.ending == "svg");
    let (image, state) = e
        .art
        .update(cx, |a, cx| a.picture(&file, svg, dots as u32, false, cx));
    match image {
        Some(i) => out.child(
            img(i)
                .size_full()
                .rounded(px(9.0))
                .object_fit(ObjectFit::Cover),
        ),
        None if state == State::Broken => out
            .flex()
            .items_center()
            .justify_center()
            .text_size(rems(12.0 / 16.0))
            .text_color(th.muted)
            .child("Can't be shown"),
        None => out,
    }
}

// ----------------------------------------------------------- right column

fn add_picture(
    e: &CardEditor,
    at: Option<usize>,
    high: f32,
    th: &YeduTheme,
    cx: &mut Context<CardEditor>,
) -> Stateful<Div> {
    let drawn = e.draft.own == Some(Own::Picture);
    let how = if cfg!(target_os = "macos") {
        "⌘V, drop, or choose a file"
    } else {
        "Ctrl+V, drop, or choose a file"
    };
    let to = move || To {
        field: at,
        ..To::default()
    };
    div()
        .id("edit-add-picture")
        .w_full()
        .h(th.sz(high))
        .rounded(px(11.0))
        .border_1()
        .border_dashed()
        .border_color(th.surface2)
        .cursor(CursorStyle::PointingHand)
        .hover(|s| s.bg(th.hover_fill))
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(th.sz(6.0))
        .child(icon(Icon::Picture, 24.0, false, th.subtext1))
        .child(
            div()
                .text_size(rems(14.0 / 16.0))
                .text_color(th.subtext1)
                .child(if drawn {
                    "Add a picture to cover parts of"
                } else {
                    "Add a picture"
                }),
        )
        .child(
            div()
                .text_size(rems(12.0 / 16.0))
                .text_color(th.muted)
                .child(how),
        )
        .on_click(cx.listener(move |e, _, _, cx| e.choose_files(false, to(), cx)))
        .on_drop(cx.listener(move |e, files: &ExternalPaths, _, cx| {
            cx.stop_propagation();
            // Sounds find their own way.
            e.drop_files(files.paths(), To::default(), cx);
        }))
}

fn pictures(
    e: &CardEditor,
    at: usize,
    th: &YeduTheme,
    window: &Window,
    cx: &mut Context<CardEditor>,
) -> Div {
    let field = &e.draft.fields[at];
    let mut out = div().w_full().flex().flex_col().gap(th.sz(10.0));
    for m in field.media.iter().filter(|m| !m.sound) {
        let (name, to) = (
            m.name.clone(),
            To {
                field: Some(at),
                instead: Some(m.name.clone()),
                ..To::default()
            },
        );
        let id = |what: &str| SharedString::from(format!("edit-pic-{what}-{at}-{name}"));
        let replace = button(
            id("replace"),
            "Replace",
            Some(Icon::Picture),
            ButtonVariant::Secondary,
            false,
            th,
        )
        .on_click(cx.listener(move |e, _, _, cx| e.choose_files(false, to.clone(), cx)));
        let trash = icon_button(id("trash"), Icon::Delete, false, None, th)
            .tooltip(tip("Remove the picture", th.dark));
        let of = name.clone();
        let trash = trash.on_click(cx.listener(move |e, _, _, cx| e.remove(at, &of, cx)));
        out = out.child(image(e, m, SIDE, 140.0, th, window, cx)).child(
            div()
                .flex()
                .items_center()
                .gap(th.sz(8.0))
                .child(replace)
                .child(trash),
        );
    }
    out
}

fn sounds(
    e: &CardEditor,
    at: usize,
    th: &YeduTheme,
    window: &Window,
    cx: &mut Context<CardEditor>,
) -> Stateful<Div> {
    let field: &Field = &e.draft.fields[at];
    let mut out = frame(field.label.clone(), false, th);
    let to = To {
        field: Some(at),
        ..To::default()
    };
    if field.media.is_empty() {
        let add = to.clone();
        out = out.child(
            div()
                .id(("edit-add-sound", at))
                .h(th.sz(24.0))
                .flex()
                .items_center()
                .gap(th.sz(8.0))
                .cursor(CursorStyle::PointingHand)
                .text_size(rems(14.5 / 16.0))
                .text_color(th.muted)
                .hover(|s| s.text_color(th.text))
                .child(icon(Icon::Sound, 15.0, false, th.subtext1))
                .child("Add a sound")
                .on_click(cx.listener(move |e, _, _, cx| e.choose_files(true, add.clone(), cx))),
        );
    }
    for m in field.media.clone() {
        if !m.sound {
            out = out.child(chip(e, at, &m, th, window, cx));
            continue;
        }
        let name = m.name.clone();
        let trash = SharedString::from(format!("edit-sound-trash-{at}-{name}"));
        let of = name.clone();
        out = out.child(
            div()
                .h(th.sz(26.0))
                .flex()
                .items_center()
                .gap(th.sz(4.0))
                .child(div().ml(th.sz(-5.0)).child(play(at, &m, th, cx)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(rems(14.5 / 16.0))
                        .child(hanstat_review::media::shown_name(&name).to_owned()),
                )
                .child(
                    icon_button(trash, Icon::Delete, false, None, th)
                        .size(th.sz(24.0))
                        .tooltip(tip("Remove the sound", th.dark))
                        .on_click(cx.listener(move |e, _, _, cx| e.remove(at, &of, cx))),
                ),
        );
    }
    // Text in it, such as "[sound:…]" that is spelled wrongly, isn't lost.
    if !field.text.trim().is_empty() {
        let input = &e.inputs[at];
        out = out.child(input.update(cx, |i, cx| {
            i.render_area(14.0, FontWeight::NORMAL, th, cx)
                .into_any_element()
        }));
    }
    out.id(("edit-sounds", at))
        .on_drop(cx.listener(move |e, files: &ExternalPaths, _, cx| {
            cx.stop_propagation();
            e.drop_files(files.paths(), to.clone(), cx);
        }))
}

pub fn tags_box(
    e: &CardEditor,
    th: &YeduTheme,
    window: &Window,
    cx: &mut Context<CardEditor>,
) -> Div {
    let on = e.tags.read(cx).is_focused(window);
    let focus = e.tags.clone();
    let text = e.tags.update(cx, |i, cx| {
        i.render_area(15.0, FontWeight::NORMAL, th, cx)
            .into_any_element()
    });
    frame("Tags", on, th)
        .child(text)
        .cursor(CursorStyle::IBeam)
        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
            cx.stop_propagation();
            focus.read(cx).focus(window);
        })
}

fn right(
    e: &mut CardEditor,
    th: &YeduTheme,
    window: &mut Window,
    cx: &mut Context<CardEditor>,
) -> Div {
    let mut out = div().flex().flex_col().gap(th.sz(14.0));
    let own = e.draft.own;
    let fields = &e.draft.fields;
    let side = |role: fn(Role) -> bool| -> Vec<usize> {
        let of = fields.iter().enumerate();
        let of = of.filter(|(_, f)| f.place == Place::Side && role(f.role));
        of.map(|(i, _)| i).collect()
    };
    let pics = side(|r| r == Role::Picture);
    let audio = side(|r| matches!(r, Role::WordAudio | Role::SentenceAudio));
    let mut any = false;
    for at in &pics {
        if fields[*at].media.iter().any(|m| !m.sound) {
            any = true;
        }
    }
    let first = pics.first().copied();
    if own != Some(Own::Picture) {
        // Without a field for them, pictures go between the text.
        if !any {
            out = out.child(add_picture(e, first, 140.0, th, cx));
        }
        for at in pics {
            if !e.draft.fields[at].media.is_empty() {
                out = out.child(pictures(e, at, th, window, cx));
            }
        }
    }
    let mut empty = false;
    for at in audio {
        // One box to add a sound is enough.
        let none = e.draft.fields[at].media.is_empty();
        if none && std::mem::replace(&mut empty, true) {
            continue;
        }
        let sentence = e.draft.field(Role::Sentence);
        let sentence = sentence.is_some_and(|s| !s.text.trim().is_empty());
        let has = e.is_new() && sentence;
        if none && !has && e.draft.fields[at].role == Role::SentenceAudio {
            empty = false;
            continue;
        }
        out = out.child(sounds(e, at, th, window, cx));
    }
    out = out.child(tags_box(e, th, window, cx));
    let mut switches = div().pt(th.sz(4.0)).flex().flex_col().gap(th.sz(14.0));
    if let Some(on) = e.draft.reverse {
        switches = switches.child(switch(
            "edit-reverse",
            on,
            "Also ask the other way round",
            th,
            cx,
            |e| e.draft.reverse = e.draft.reverse.map(|r| !r),
        ));
    }
    if let Some(on) = e.draft.typed {
        switches = switches.child(switch("edit-type", on, "Type the answer", th, cx, |e| {
            e.draft.typed = e.draft.typed.map(|t| !t)
        }));
    }
    out.child(switches)
}

fn switch(
    id: &'static str,
    on: bool,
    label: &'static str,
    th: &YeduTheme,
    cx: &mut Context<CardEditor>,
    flip: fn(&mut CardEditor),
) -> Stateful<Div> {
    div()
        .id((id, 1usize))
        .flex()
        .items_center()
        .gap(th.sz(9.0))
        .cursor(CursorStyle::PointingHand)
        .text_size(rems(14.0 / 16.0))
        .child(toggle_switch(id, on, th))
        .child(label)
        .on_click(cx.listener(move |e, _, _, cx| {
            flip(e);
            cx.notify();
        }))
}

// ---------------------------------------------------------------- bottom

/// The keys a button has, on it.
pub fn on_button(label: &'static str, th: &YeduTheme) -> Div {
    div()
        .px(th.sz(6.0))
        .py(th.sz(0.5))
        .rounded(px(5.0))
        .border_1()
        .border_color(with_alpha(th.on_accent, 0.35))
        .text_size(rems(11.0 / 16.0))
        .font_weight(FontWeight::MEDIUM)
        .child(label)
}

pub fn main_button(
    e: &CardEditor,
    label: String,
    th: &YeduTheme,
    cx: &mut Context<CardEditor>,
) -> Stateful<Div> {
    let first = if cfg!(target_os = "macos") {
        "⌘"
    } else {
        "Ctrl"
    };
    button(
        "edit-submit",
        label,
        None,
        ButtonVariant::Primary,
        e.busy > 0,
        th,
    )
    .h(th.sz(36.0))
    .px(th.sz(16.0))
    .gap(th.sz(7.0))
    .child(on_button(first, th))
    .child(on_button("Enter", th))
    .on_click(cx.listener(|e, _, _, cx| e.submit(cx)))
}

fn foot(e: &CardEditor, th: &YeduTheme, cx: &mut Context<CardEditor>) -> Div {
    let said: AnyElement = match &e.said {
        Some((said, bad)) => div()
            .text_color(if *bad { th.red_ink } else { th.green_ink })
            .child(said.clone())
            .into_any_element(),
        None if e.is_new() => div()
            .child("The window stays open for the next card.")
            .into_any_element(),
        None => div()
            .child("Changes show on this card right away.")
            .into_any_element(),
    };
    let label = if e.is_new() { "Add" } else { "Save" };
    let away = if e.is_new() { "Close" } else { "Cancel" };
    div()
        .flex_none()
        .px(th.sz(26.0))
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
        .child(
            button(
                "edit-cancel",
                away,
                None,
                ButtonVariant::Secondary,
                false,
                th,
            )
            .h(th.sz(36.0))
            .px(th.sz(16.0))
            .on_click(cx.listener(|e, _, _, cx| {
                let sure = !e.is_new();
                e.leave(sure, cx);
            })),
        )
        .child(main_button(e, label.into(), th, cx))
}

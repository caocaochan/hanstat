//! Review > one card after the other.

use super::card::WIDEST;
use super::today::{
    clock, lasting, lasting_short, line, many, mascot_picture, more_new, next_time, problem, rating,
};
use crate::app::YeduApp;
use crate::components::{
    ButtonVariant, button, card, divider_h, icon_button, keycap, kicker, menu_row,
    menu_row_trailing, placeholder_message, popover_surface, tip,
};
use crate::icons::{Icon, icon};
use crate::review_tab::Studying;
use crate::store::fmt_int;
use crate::theme::{YeduTheme, resolve_reader_theme, with_alpha};
use crate::views::reader::{title_drag, window_buttons};
use gpui::{
    Animation, AnimationExt, AnyElement, Bounds, Context, CursorStyle, Decorations, Div,
    FontWeight, Hsla, MouseButton, PathBuilder, SharedString, Stateful, Window, canvas, deferred,
    div, fill, img, point, prelude::*, px, rems, size,
};
use hanstat_review::about::About;
use hanstat_review::own::{Own, TEXT_KINDS};
use hanstat_review::schedule::span;
use hanstat_review::store::now_ms;
use hanstat_review::study::{Step, What};
use std::time::Duration;

const BAR: f32 = 48.0;
const ANSWERS: f32 = 92.0;
const ABOUT: f32 = 380.0;

pub const FLAGS: [&str; 8] = [
    "No flag",
    "Red",
    "Orange",
    "Green",
    "Blue",
    "Pink",
    "Turquoise",
    "Purple",
];

pub fn flag_color(flag: u8, th: &YeduTheme) -> Option<Hsla> {
    Some(match flag {
        1 => th.red,
        2 => th.peach,
        3 => th.green,
        4 => th.blue,
        5 => th.pink,
        6 => th.teal,
        7 => th.mauve,
        _ => return None,
    })
}

pub fn render(app: &mut YeduApp, window: &mut Window, cx: &mut Context<YeduApp>) -> Div {
    if std::mem::take(&mut app.review.pending_open_book) {
        app.open_card_book(window, cx);
    }
    let th = app.theme();
    let size = window.viewport_size();
    let (wide, high) = (f32::from(size.width), f32::from(size.height));
    let about = app.review.study.as_ref().is_some_and(|s| s.about_open);
    let about = about && wide >= 720.0 * th.ui_scale;
    let side = if about { ABOUT * th.ui_scale } else { 0.0 };
    let width = (wide - side - 48.0).min(WIDEST * th.ui_scale);
    app.prepare_card(width, window, cx);

    let Some(s) = app.review.study.as_ref() else {
        return div();
    };
    let room = high - (BAR + ANSWERS) * th.ui_scale;
    let middle: AnyElement = match &s.view.step {
        Step::Card(shown) => {
            // The question stands in the middle. An answer starts high up, so
            // that nothing moves while a long one is still being drawn.
            let turn = shown.turn as usize * 2 + usize::from(s.answered);
            let fresh_badge = shown.fresh_sentence.as_ref().map(|fs| {
                div()
                    .id("study-fresh-badge")
                    .mb(px(10.0))
                    .px(px(10.0))
                    .py(px(3.0))
                    .rounded_full()
                    .bg(with_alpha(th.mauve, if th.dark { 0.16 } else { 0.11 }))
                    .border_1()
                    .border_color(with_alpha(th.mauve, 0.35))
                    .flex()
                    .items_center()
                    .gap(px(5.0))
                    .text_size(rems(12.0 / 16.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(th.mauve_ink)
                    .tooltip(tip(format!("From {}", fs.book_title), th.dark))
                    .child(icon(Icon::Reader, 12.5, false, th.mauve_ink))
                    .child("Another sentence")
            });
            let writing_open = s.writing.is_some();
            let writing_answer_bar = (s.answered && shown.drawn.writing.is_some()).then(|| {
                let hints = s.writing_hints;
                let (note_text, note_color) = match hints {
                    0 => ("No hints used".to_owned(), th.green_ink),
                    1 => ("1 hint used".to_owned(), th.peach_ink),
                    n => (format!("{n} hints used"), th.peach_ink),
                };
                div()
                    .w(px(width.min(680.0 * th.ui_scale)))
                    .max_w_full()
                    .mb(px(12.0))
                    .px(px(14.0))
                    .py(px(8.0))
                    .rounded(px(12.0))
                    .bg(th.card_bg)
                    .border_1()
                    .border_color(th.card_border)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(icon(Icon::Draw, 14.0, false, note_color))
                            .child(
                                div()
                                    .text_size(rems(13.0 / 16.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(note_color)
                                    .child(note_text),
                            ),
                    )
                    .child(
                        button(
                            "study-practise-again",
                            if writing_open {
                                "Hide writing pad"
                            } else {
                                "Practise again"
                            },
                            Some(Icon::Draw),
                            ButtonVariant::Ghost,
                            false,
                            &th,
                        )
                        .on_click(cx.listener(|app, _, _, cx| app.toggle_writing_pad(cx))),
                    )
            });
            let holder = div()
                .w_full()
                .min_h(px(room))
                .px(px(24.0))
                .flex()
                .flex_col()
                .items_center()
                .when(!s.answered, |d| d.justify_center().pb(px(room * 0.06)))
                .when(s.answered, |d| {
                    d.pt(px((room * 0.05).min(56.0))).pb(px(24.0))
                })
                .children(fresh_badge)
                .children(writing_answer_bar)
                .when(writing_open, |d| {
                    d.gap(th.sz(16.0))
                        .child(super::writing::render(app, width, &th, cx))
                        .when(s.answered, |d| d.child(s.card.clone()))
                })
                .when(!writing_open, |d| d.child(s.card.clone()));
            let holder = div()
                .id("review-card-scroll")
                .size_full()
                .overflow_y_scroll()
                .track_scroll(&s.scroll)
                .child(fade(holder, turn, app.reduce_motion));
            holder.into_any_element()
        }
        Step::Failed(why) => {
            let back = button(
                "study-back",
                "Back to decks",
                None,
                ButtonVariant::Secondary,
                false,
                &th,
            )
            .on_click(cx.listener(|app, _, _, cx| app.leave_study(cx)));
            let text = placeholder_message(
                Icon::Warning,
                "Studying stopped",
                why.clone(),
                Some(back.into_any_element()),
                &th,
            );
            div().p(px(48.0)).w_full().child(text).into_any_element()
        }
        _ => div().into_any_element(),
    };
    let trouble = s.view.problem.clone();
    let large = s.large.clone();
    let leech = s.view.leech.clone();
    let mut root = div()
        .relative()
        .size_full()
        .flex()
        .flex_col()
        .bg(th.mantle)
        .child(bar(app, window, &th, cx))
        .children(trouble.map(|t| div().px(px(24.0)).pt(px(12.0)).child(problem(&t, &th, cx))))
        .child(
            div()
                .flex_1()
                .min_h_0()
                .w_full()
                .flex()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .flex()
                        .flex_col()
                        // Beside the text: closes the popup.
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|app, _, _, cx| {
                                if app.active_lookup.is_some() {
                                    app.close_all_popups();
                                    cx.notify();
                                }
                            }),
                        )
                        .on_mouse_move(cx.listener(|app, ev: &gpui::MouseMoveEvent, _, cx| {
                            app.reader_pointer_moved(ev.position, cx);
                        }))
                        .child(div().flex_1().min_h_0().w_full().child(middle))
                        .child(answers(app, width, &th, cx)),
                )
                .when(about, |d| d.child(about_card(app, &th, cx))),
        );
    if app.review.typo_ui.study_open {
        root = root.child(
            deferred(super::typography::render_study_popover(
                app, window, &th, cx,
            ))
            .with_priority(3),
        );
    }
    if app.active_lookup.is_some() {
        root = root.child(app.dict_popup_view.clone());
    }
    if let Some(picture) = large {
        root = root.child(enlarged(app, &picture, window, &th, cx));
    }
    if let Some(leech) = leech {
        root = root.child(leech_sheet(app, &leech, window, &th, cx));
    }
    div().flex().flex_1().size_full().child(root)
}

/// 120 ms, and none for users who don't want movement.
fn fade(what: Div, turn: usize, still: bool) -> AnyElement {
    if still {
        return what.into_any_element();
    }
    let how = Animation::new(Duration::from_millis(120));
    let key = ("review-fade", turn);
    what.with_animation(key, how, |d, t| d.opacity(0.25 + 0.75 * t))
        .into_any_element()
}

fn bar(app: &YeduApp, window: &Window, th: &YeduTheme, cx: &mut Context<YeduApp>) -> Div {
    let Some(s) = app.review.study.as_ref() else {
        return div();
    };
    let small = window.viewport_size().width < th.sz(820.0);
    let linux_csd = cfg!(target_os = "linux")
        && matches!(window.window_decorations(), Decorations::Client { .. });
    let full = window.is_fullscreen();
    let left = if cfg!(target_os = "macos") && !full {
        76.0
    } else {
        12.0
    };
    let right = if (cfg!(windows) || linux_csd) && !full {
        0.0
    } else {
        12.0
    };
    let deck = s.shown().map(|c| app.deck_name(c.card.deck));
    let name = match s.view.practice {
        true => Some("Practice".to_owned()),
        false => deck,
    };
    let tool = |id: &'static str, glyph: Icon, about: String| {
        icon_button(id, glyph, false, None, th).tooltip(tip(about, th.dark))
    };
    let undo = s.view.undo.map(|u| {
        let combo = app.shortcut_combo("review-undo");
        tool(
            "study-undo",
            Icon::Undo,
            format!("Undo: {} ({combo})", u.to_lowercase()),
        )
        .on_click(cx.listener(|app, _, _, cx| app.undo_study(cx)))
    });
    let c = s.view.left;
    let number = |n: u32, what: &'static str, color: Hsla| {
        div()
            .id(what)
            .text_color(color)
            .font_weight(FontWeight::SEMIBOLD)
            .tooltip(tip(format!("{} {what}", fmt_int(u64::from(n))), th.dark))
            .child(fmt_int(u64::from(n)))
    };
    let left_time = s.view.left_ms.map(|ms| {
        let minutes = ms.div_ceil(60_000).max(1);
        format!("{} left", lasting_short(minutes))
    });
    // For the captions of the window only.
    let id = if th.dark {
        "catppuccin-mocha"
    } else {
        "catppuccin-latte"
    };
    let rth = resolve_reader_theme(id, &[]);
    div()
        .w_full()
        .flex_none()
        .h(th.sz(BAR))
        .pl(px(left))
        .pr(px(right))
        .flex()
        .items_center()
        .gap(px(12.0))
        .child(
            tool("study-close", Icon::Close, "Back to decks (Esc)".to_owned())
                .on_click(cx.listener(|app, _, _, cx| app.leave_study(cx))),
        )
        .children(name.filter(|_| !small).map(|n| {
            div()
                .max_w(th.sz(260.0))
                .truncate()
                .text_size(rems(14.0 / 16.0))
                .font_weight(FontWeight::SEMIBOLD)
                .child(n)
        }))
        .child(
            div()
                .w(th.sz(if small { 120.0 } else { 300.0 }))
                .flex_none()
                .child(line(s.view.part, th)),
        )
        .child(
            div()
                .flex()
                .flex_none()
                .gap(px(10.0))
                .text_size(rems(14.0 / 16.0))
                .child(number(c.new, "new", th.blue_ink))
                .child(number(c.learning, "learning", th.yellow_ink))
                .child(number(c.repeats, "to repeat", th.green_ink)),
        )
        .children(left_time.filter(|_| !small).map(|t| {
            div()
                .flex_none()
                .text_size(rems(13.0 / 16.0))
                .text_color(th.muted)
                .child(t)
        }))
        .child(title_drag(window.is_maximized()))
        .child(
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap(px(4.0))
                .children(undo)
                .when(s.shown().is_some(), |d| {
                    let open = s.menu;
                    let typo_open = app.review.typo_ui.study_open;
                    let drawing = s.writing.is_some();
                    let draw = icon_button("study-draw", Icon::Draw, drawing, None, th)
                        .tooltip(tip("Write on this card", th.dark));
                    let typo_btn = icon_button("study-typo", Icon::Type, typo_open, None, th)
                        .tooltip(tip("Card fonts & sizes", th.dark))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(|app, _, _, cx| {
                            app.toggle_study_typography(cx);
                        }));
                    let edit = tool("study-edit", Icon::Edit, "Edit this card (E)".to_owned());
                    let more = icon_button("study-more", Icon::More, open, None, th)
                        // Over the open menu it would take the first click.
                        .when(!open, |d| d.tooltip(tip("More", th.dark)))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(move |app, _, _, cx| {
                            app.close_all_popups();
                            app.review.typo_ui.study_open = false;
                            if let Some(s) = app.review.study.as_mut() {
                                s.menu = !open;
                                s.kind_menu = false;
                            }
                            cx.notify();
                        }));
                    d.child(draw.on_click(cx.listener(|app, _, _, cx| {
                        app.toggle_writing_pad(cx);
                    })))
                    .child(typo_btn)
                    .child(edit.on_click(cx.listener(|app, _, _, cx| {
                        app.edit_shown_card(cx);
                    })))
                    .child(div().relative().child(more).when(open, |d| {
                        d.child(deferred(menu(app, s, th, window, cx)).with_priority(2))
                    }))
                })
                .child(
                    tool(
                        "study-full",
                        if full {
                            Icon::ExitFullScreen
                        } else {
                            Icon::FullScreen
                        },
                        if full {
                            "Leave full screen (F11)".to_owned()
                        } else {
                            "Full screen (F11)".to_owned()
                        },
                    )
                    .on_click(cx.listener(|app, _, window, cx| {
                        app.toggle_study_full_screen(window, cx);
                    })),
                )
                .when(!full, |d| {
                    let (max, controls) = (window.is_maximized(), window.window_controls());
                    window_buttons(d, max, linux_csd, controls, &rth, th, cx)
                }),
        )
}

fn menu(
    app: &YeduApp,
    s: &Studying,
    th: &YeduTheme,
    window: &Window,
    cx: &mut Context<YeduApp>,
) -> Stateful<Div> {
    let menu_max_h = (f32::from(window.viewport_size().height) - 80.0 * th.ui_scale).max(180.0);
    let mut out = popover_surface(th)
        .id("study-menu")
        .absolute()
        .top(th.sz(40.0))
        .right(px(0.0))
        .w(th.sz(260.0))
        .max_h(px(menu_max_h))
        .overflow_y_scroll()
        .occlude()
        .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
        .on_mouse_down_out(cx.listener(|app, _, _, cx| {
            if let Some(s) = app.review.study.as_mut() {
                s.menu = false;
                s.kind_menu = false;
                s.tags = None;
            }
            cx.notify();
        }));
    let Some(shown) = s.shown() else {
        return out;
    };
    if s.kind_menu {
        let current = Own::of(shown.kind);
        let mut sub = out.child(
            div()
                .px(px(8.0))
                .pt(px(4.0))
                .pb(px(6.0))
                .flex()
                .items_center()
                .justify_between()
                .child(kicker("CHANGE CARD TYPE", th.muted))
                .child(
                    div()
                        .id("study-kind-back")
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .cursor(CursorStyle::PointingHand)
                        .text_size(rems(12.0 / 16.0))
                        .text_color(th.mauve_ink)
                        .child(icon(Icon::Back, 12.0, false, th.mauve_ink))
                        .child("Back")
                        .on_click(cx.listener(|app, _, _, cx| {
                            if let Some(s) = app.review.study.as_mut() {
                                s.kind_menu = false;
                            }
                            cx.notify();
                        })),
                ),
        );
        for (i, own) in TEXT_KINDS.into_iter().enumerate() {
            let active = current == Some(own);
            sub = sub.child(
                menu_row_trailing(
                    ("study-kind-opt", i),
                    own.label(),
                    Some(match own {
                        Own::Word => Icon::Words,
                        Own::Write => Icon::Draw,
                        Own::Sides => Icon::CardType,
                        Own::Gaps => Icon::MakeCloze,
                        Own::Picture => Icon::Picture,
                    }),
                    active.then_some(Icon::Confirm),
                    th,
                )
                .on_click(cx.listener(move |app, _, _, cx| {
                    if !active {
                        app.convert_shown_card_type(own, cx);
                    } else if let Some(s) = app.review.study.as_mut() {
                        s.menu = false;
                        s.kind_menu = false;
                        cx.notify();
                    }
                })),
            );
        }
        return sub;
    }
    if let Some(input) = &s.tags {
        return out.child(
            div()
                .p(px(6.0))
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(kicker("TAGS", th.muted))
                .child(app.field(input, window, cx))
                .child(
                    div()
                        .text_size(rems(12.0 / 16.0))
                        .text_color(th.muted)
                        .child("Enter saves them"),
                ),
        );
    }
    out = out
        .child(
            menu_row("study-about", "About this card", Some(Icon::Info), None, th)
                .on_click(cx.listener(|app, _, _, cx| app.toggle_about(cx))),
        )
        .child(
            menu_row(
                "study-menu-draw",
                if s.writing.is_some() {
                    "Hide writing pad"
                } else {
                    "Write on this card"
                },
                Some(Icon::Draw),
                None,
                th,
            )
            .on_click(cx.listener(|app, _, _, cx| app.toggle_writing_pad(cx))),
        )
        .child(
            menu_row(
                "study-controls",
                "Controller and keys…",
                Some(Icon::GameController),
                None,
                th,
            )
            .on_click(cx.listener(|app, _, _, cx| {
                if let Some(s) = app.review.study.as_mut() {
                    s.menu = false;
                }
                app.open_review_controls(cx);
            })),
        )
        .child(
            menu_row("study-sound", "Play the sound", Some(Icon::Sound), None, th).on_click(
                cx.listener(|app, _, _, cx| {
                    if let Some(s) = app.review.study.as_mut() {
                        s.menu = false;
                    }
                    app.play_side(true, cx);
                }),
            ),
        )
        .when(shown.source.is_some(), |d| {
            d.child(
                menu_row(
                    "study-book",
                    "Open in the book",
                    Some(Icon::Reader),
                    None,
                    th,
                )
                .on_click(cx.listener(|app, _, window, cx| app.open_card_book(window, cx))),
            )
        })
        .child(
            menu_row("study-tags", "Tags…", Some(Icon::Tags), None, th).on_click(cx.listener(
                |app, _, window, cx| {
                    cx.stop_propagation();
                    app.edit_tags(window, cx);
                },
            )),
        )
        .child(
            menu_row_trailing(
                "study-change-kind",
                "Change card type…",
                Some(Icon::CardType),
                Some(Icon::Next),
                th,
            )
            .on_click(cx.listener(|app, _, _, cx| {
                cx.stop_propagation();
                if let Some(s) = app.review.study.as_mut() {
                    s.kind_menu = true;
                }
                cx.notify();
            })),
        )
        .child(divider_h(th));
    let mut flags = div()
        .px(px(10.0))
        .py(px(6.0))
        .flex()
        .items_center()
        .gap(px(6.0))
        .child(div().flex_1().text_size(rems(13.0 / 16.0)).child("Flag"));
    for n in 1..=7u8 {
        let on = shown.card.flag == n;
        let color = flag_color(n, th).unwrap_or(th.muted);
        let mark = div()
            .id(("study-flag", usize::from(n)))
            .size(th.sz(22.0))
            .rounded(px(5.0))
            .flex()
            .items_center()
            .justify_center()
            .when(on, |d| {
                d.bg(with_alpha(color, 0.2)).border_1().border_color(color)
            })
            .hover(|s| s.bg(th.hover_fill))
            .cursor(CursorStyle::PointingHand)
            .tooltip(tip(FLAGS[usize::from(n)], th.dark))
            .child(icon(Icon::Flag, 14.0, on, color));
        flags = flags.child(mark.on_click(cx.listener(move |app, _, _, cx| {
            app.flag_card(if on { 0 } else { n }, cx);
        })));
    }
    let deck_overrides = app.review.typography.deck_override_count(shown.card.deck);
    let typo_hint = if deck_overrides > 0 {
        Some("Deck")
    } else {
        None
    };
    let typo_row = menu_row(
        "study-card-typo",
        "Card fonts & sizes…",
        Some(Icon::Type),
        typo_hint,
        th,
    )
    .on_click(cx.listener(|app, _, _, cx| {
        app.toggle_study_typography(cx);
    }));
    out.child(flags)
        .child(divider_h(th))
        .child(typo_row)
        .child(divider_h(th))
        .child(
            menu_row(
                "study-tomorrow",
                "Pause until tomorrow",
                Some(Icon::UntilTomorrow),
                None,
                th,
            )
            .on_click(cx.listener(|app, _, _, cx| app.pause_card(true, cx))),
        )
        .child(
            menu_row("study-pause", "Pause", Some(Icon::Pause), None, th)
                .on_click(cx.listener(|app, _, _, cx| app.pause_card(false, cx))),
        )
        .when(Own::of(shown.kind).is_none(), |d| {
            d.child(
                menu_row("study-fields", "Check fields…", Some(Icon::List), None, th)
                    .on_click(cx.listener(|app, _, _, cx| app.check_shown_fields(cx))),
            )
        })
        .child(
            menu_row("study-delete", "Delete", Some(Icon::Delete), None, th)
                .on_click(cx.listener(|app, _, _, cx| app.delete_card(cx))),
        )
}

/// *Show answer*, or how well it was known.
fn answers(app: &YeduApp, width: f32, th: &YeduTheme, cx: &mut Context<YeduApp>) -> Div {
    let row = div()
        .flex_none()
        .w_full()
        .h(th.sz(ANSWERS))
        .px(px(24.0))
        .flex()
        .items_center()
        .justify_center()
        .gap(th.sz(12.0));
    let Some(s) = app.review.study.as_ref() else {
        return row;
    };
    let Some(shown) = s.shown() else {
        return row;
    };
    // A space belongs to the answer that is typed: Enter shows the card then.
    let forward = match app.review_answering(cx) {
        true => "Enter".to_owned(),
        false => app.shortcut_combo("review-answer"),
    };
    if !s.answered {
        let show = button(
            "study-show",
            "Show answer",
            None,
            ButtonVariant::Primary,
            false,
            th,
        )
        .h(th.sz(46.0))
        .px(th.sz(22.0))
        .text_size(rems(15.0 / 16.0))
        .child(
            div()
                .ml(px(6.0))
                .text_size(rems(12.0 / 16.0))
                .opacity(0.75)
                .child(forward),
        );
        return row.child(show.on_click(cx.listener(|app, _, _, cx| app.show_answer(cx))));
    }
    let four = app.four_answers();
    let dates = (app.review.summary.as_ref()).is_none_or(|s| s.rules.dates);
    let choices = [
        (1u8, "Again", th.red, th.red_ink, "review-again"),
        (2, "Hard", th.peach, th.peach_ink, "review-hard"),
        (3, "Good", th.green, th.green_ink, "review-good"),
        (4, "Easy", th.blue, th.blue_ink, "review-easy"),
    ];
    let mut group = div().w(px(width)).flex().gap(th.sz(12.0));
    // No room for the date beside the name.
    let stacked = width / if four { 4.0 } else { 2.0 } < 200.0 * th.ui_scale;
    for (n, label, tint, ink, id) in choices {
        if !four && (n == 2 || n == 4) {
            continue;
        }
        let key = if n == 3 && !four {
            forward.clone()
        } else {
            app.shortcut_combo(id)
        };
        let when = shown.choices.as_ref().filter(|_| dates);
        let when = when.map(|c| span(c[usize::from(n) - 1].days));
        let suggest_again = n == 1 && shown.drawn.writing.is_some() && s.writing_hints > 0;
        let strong = if suggest_again {
            if th.dark { 0.24 } else { 0.19 }
        } else if th.dark {
            0.16
        } else {
            0.13
        };
        let choice = div()
            .id(("study-answer", usize::from(n)))
            .flex_1()
            .min_w_0()
            .min_h(th.sz(56.0))
            .py(th.sz(6.0))
            .px(th.sz(if stacked { 6.0 } else { 16.0 }))
            .rounded(px(12.0))
            .when(suggest_again, |d| d.border_2().border_color(tint))
            .when(!suggest_again, |d| {
                d.border_1().border_color(with_alpha(tint, 0.4))
            })
            .bg(with_alpha(tint, strong))
            .hover(move |s| s.bg(with_alpha(tint, strong + 0.08)))
            .active(move |s| s.bg(with_alpha(tint, strong + 0.16)))
            .cursor(CursorStyle::PointingHand)
            .flex()
            .items_center()
            .justify_center()
            .map(|d| match stacked {
                true => d.flex_col(),
                false => d.gap(px(8.0)),
            })
            .child(
                div()
                    .text_size(rems(1.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(ink)
                    .child(label),
            )
            .when(suggest_again, |d| {
                d.child(
                    div()
                        .px(px(6.0))
                        .py(px(1.0))
                        .rounded_full()
                        .bg(with_alpha(tint, if th.dark { 0.30 } else { 0.22 }))
                        .text_size(rems(11.0 / 16.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(ink)
                        .child("Suggested"),
                )
            })
            .children(when.map(|w| {
                div()
                    .truncate()
                    .text_size(rems(13.0 / 16.0))
                    .text_color(th.subtext1)
                    .child(w)
            }))
            .when(!stacked, |d| d.child(keycap(key, th)));
        group = group.child(choice.on_click(cx.listener(move |app, _, _, cx| {
            app.answer_card(n, cx);
        })));
    }
    row.child(group)
}

/// How well the card is known, and its answers so far.
fn about_card(app: &YeduApp, th: &YeduTheme, cx: &mut Context<YeduApp>) -> Div {
    let about = app.review.study.as_ref().and_then(|s| s.about.clone());
    let head = div()
        .flex()
        .items_center()
        .justify_between()
        .child(
            div()
                .text_size(rems(17.0 / 16.0))
                .font_weight(FontWeight::SEMIBOLD)
                .child("About this card"),
        )
        .child(
            icon_button("about-close", Icon::Close, false, None, th)
                .tooltip(tip("Close (Esc)", th.dark))
                .on_click(cx.listener(|app, _, _, cx| app.toggle_about(cx))),
        );
    div()
        .flex_none()
        .w(th.sz(ABOUT))
        .h_full()
        .border_l_1()
        .border_color(th.hairline)
        .bg(th.crust)
        .child(
            div()
                .id("about-scroll")
                .size_full()
                .overflow_y_scroll()
                .p(th.sz(20.0))
                .flex()
                .flex_col()
                .gap(th.sz(16.0))
                .child(head)
                .children(about.map(|a| known(&a, th))),
        )
}

fn known(a: &About, th: &YeduTheme) -> Div {
    let row = |what: &'static str, value: String| {
        div()
            .w_full()
            .flex()
            .justify_between()
            .text_size(rems(14.0 / 16.0))
            .child(div().text_color(th.subtext1).child(what))
            .child(div().font_weight(FontWeight::SEMIBOLD).child(value))
    };
    let mut out = div().flex().flex_col().gap(th.sz(10.0));
    if a.curve.len() > 1 {
        let first = a.from.map(short_day).unwrap_or_default();
        out = out
            .child(kicker("CHANCE YOU REMEMBER IT", th.muted))
            .child(curve(a, th))
            .child(
                div()
                    .flex()
                    .justify_between()
                    .text_size(rems(12.0 / 16.0))
                    .text_color(th.muted)
                    .child(first)
                    .child("today"),
            );
    }
    let percent = |c: f64| format!("{:.0}%", c * 100.0);
    out = out
        .children(a.now.map(|n| row("Now", percent(n))))
        .children((a.lasts.clone()).map(|l| row("Lasts", format!("about {l}"))))
        .children((a.difficulty).map(|d| row("Difficulty", format!("{d:.1} of 10"))))
        .child(row(
            "Reviews · forgotten",
            format!("{} · {}", a.reviews, a.forgotten),
        ));
    if a.history.is_empty() {
        return out;
    }
    out = out
        .child(div().h(px(4.0)))
        .child(kicker("HISTORY", th.muted));
    for e in a.history.iter().take(200) {
        let mark = match rating(e.rating, th) {
            Some(pill) => pill,
            None => div().text_color(th.subtext1).child(e.what),
        };
        out = out.child(
            div()
                .w_full()
                .flex()
                .items_center()
                .gap(px(12.0))
                .text_size(rems(13.0 / 16.0))
                .child(
                    div()
                        .w(th.sz(100.0))
                        .flex_none()
                        .text_color(th.subtext1)
                        .child(short_day(e.at)),
                )
                .child(mark)
                .child(div().flex_1())
                .child(div().text_color(th.muted).child(e.span.clone())),
        );
    }
    out
}

/// `3 Nov 2026`.
fn short_day(ms: i64) -> String {
    let at = hanstat::reading_stats::local(ms);
    at.strftime("%-d %b %Y").to_string()
}

fn curve(a: &About, th: &YeduTheme) -> Div {
    let (points, wanted) = (a.curve.clone(), a.wanted as f32);
    let (ink, wish, grid_c) = (
        th.mauve,
        with_alpha(th.green, 0.8),
        with_alpha(th.surface1, 0.55),
    );
    // The lowest there is, with some air below.
    let low = points.iter().map(|p| p.1).fold(wanted, f32::min);
    let low = (low - 0.08).clamp(0.0, 0.8);
    let chart_h = 112.0 * th.ui_scale;
    let y_w = (36.0 * th.ui_scale).round();
    let up_for = |y: f32| ((1.0 - y) / (1.0 - low)).clamp(0.0, 1.0);
    let draw = canvas(
        |_, _, _| {},
        move |b, (), window, _| {
            let at = |x: f32, y: f32| {
                let up = ((1.0 - y) / (1.0 - low)).clamp(0.0, 1.0);
                point(
                    b.left() + b.size.width * x,
                    b.top() + px(4.0) + (b.size.height - px(8.0)) * up,
                )
            };
            for gy_val in [1.0_f32, low] {
                let pt = at(0.0, gy_val);
                window.paint_quad(fill(
                    gpui::Bounds::new(pt, gpui::size(b.size.width, px(1.0))),
                    grid_c,
                ));
            }
            let mut dashes = PathBuilder::stroke(px(1.0)).dash_array(&[px(4.0), px(4.0)]);
            dashes.move_to(at(0.0, wanted));
            dashes.line_to(at(1.0, wanted));
            if let Ok(path) = dashes.build() {
                window.paint_path(path, wish);
            }
            let mut line = PathBuilder::stroke(px(2.0));
            for (i, &(x, y)) in points.iter().enumerate() {
                match i {
                    0 => line.move_to(at(x, y)),
                    _ => line.line_to(at(x, y)),
                }
            }
            if let Ok(path) = line.build() {
                window.paint_path(path, ink);
            }
        },
    );
    let wanted_y = 4.0 + (chart_h - 8.0) * up_for(wanted) - 6.0 * th.ui_scale;
    let y_col = div()
        .relative()
        .w(px(y_w))
        .h(px(chart_h))
        .flex_none()
        .child(
            div()
                .absolute()
                .right(px(6.0))
                .top(px(0.0))
                .text_size(rems(10.0 / 16.0))
                .text_color(th.muted)
                .child("100%"),
        )
        .child(
            div()
                .absolute()
                .right(px(6.0))
                .top(px(wanted_y.clamp(12.0, chart_h - 24.0)))
                .text_size(rems(10.0 / 16.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(th.green_ink)
                .child(format!("{:.0}%", wanted * 100.0)),
        )
        .child(
            div()
                .absolute()
                .right(px(6.0))
                .bottom(px(0.0))
                .text_size(rems(10.0 / 16.0))
                .text_color(th.muted)
                .child(format!("{:.0}%", low * 100.0)),
        );
    div()
        .w_full()
        .h(px(chart_h))
        .flex()
        .items_start()
        .child(y_col)
        .child(div().flex_1().min_w_0().h_full().child(draw.size_full()))
}

/// A card that has been forgotten many times: offer ways to help.
/// "Show another sentence" comes in M9, "Practise writing it" in M11.
fn leech_sheet(
    app: &YeduApp,
    leech: &hanstat_review::study::Leech,
    window: &Window,
    th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> Stateful<Div> {
    let note_id = leech.note;
    let action_row = |id: &'static str, glyph: Icon, title: &'static str, sub: &'static str| {
        div()
            .id(id)
            .w_full()
            .px(th.sz(14.0))
            .py(th.sz(12.0))
            .rounded(px(11.0))
            .bg(th.card_bg)
            .border_1()
            .border_color(th.card_border)
            .hover(|s| s.bg(th.hover_fill))
            .cursor(CursorStyle::PointingHand)
            .flex()
            .items_center()
            .gap(th.sz(12.0))
            .child(icon(glyph, 18.0, false, th.mauve_ink))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text_size(rems(14.0 / 16.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(th.text)
                            .child(title),
                    )
                    .when(!sub.is_empty(), |d| {
                        d.child(
                            div()
                                .text_size(rems(12.5 / 16.0))
                                .text_color(th.muted)
                                .child(sub),
                        )
                    }),
            )
            .child(icon(Icon::Next, 14.0, false, th.muted))
    };

    let word = if leech.word.is_empty() {
        "this card"
    } else {
        leech.word.as_str()
    };

    let sheet_inner = div()
        .id("leech-sheet-scroll")
        .flex_auto()
        .min_h_0()
        .overflow_y_scroll()
        .p(th.sz(24.0))
        .flex()
        .flex_col()
        .gap(th.sz(12.0))
        .child(
            div()
                .text_size(rems(19.0 / 16.0))
                .font_weight(FontWeight::SEMIBOLD)
                .child("This one won't stick"),
        )
        .child(
            div()
                .text_size(rems(14.0 / 16.0))
                .text_color(th.subtext1)
                .child(format!(
                    "You forgot {word} {} times. Another way in may help:",
                    leech.forgotten
                )),
        )
        .when(leech.more_sentences > 0, |d| {
            let sub_text = if leech.more_sentences == 1 {
                "1 more in your books".to_owned()
            } else {
                format!("{} more in your books", leech.more_sentences)
            };
            d.child(
                div()
                    .id("leech-another-sentence")
                    .w_full()
                    .px(th.sz(14.0))
                    .py(th.sz(12.0))
                    .rounded(px(11.0))
                    .bg(th.card_bg)
                    .border_1()
                    .border_color(th.card_border)
                    .hover(|s| s.bg(th.hover_fill))
                    .cursor(CursorStyle::PointingHand)
                    .flex()
                    .items_center()
                    .gap(th.sz(12.0))
                    .on_click(cx.listener(|app, _, _, cx| app.show_another_leech_sentence(cx)))
                    .child(icon(Icon::Reader, 18.0, false, th.mauve_ink))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .text_size(rems(14.0 / 16.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(th.text)
                                    .child("Show another sentence"),
                            )
                            .child(
                                div()
                                    .text_size(rems(12.5 / 16.0))
                                    .text_color(th.muted)
                                    .child(sub_text),
                            ),
                    )
                    .child(icon(Icon::Next, 14.0, false, th.muted)),
            )
        })
        .child(
            action_row(
                "leech-edit",
                Icon::Picture,
                "Add a picture or your own hint",
                "",
            )
            .on_click(cx.listener(move |app, _, _, cx| app.edit_leech_note(note_id, cx))),
        )
        .child(
            action_row(
                "leech-write",
                Icon::Draw,
                "Practise writing it",
                "stroke order and freehand pad",
            )
            .on_click(cx.listener(|app, _, _, cx| app.open_writing_pad_for_leech(cx))),
        )
        .child(
            action_row(
                "leech-pause",
                Icon::Pause,
                "Pause this card",
                "find it under Leeches",
            )
            .on_click(cx.listener(|app, _, _, cx| app.pause_leech(cx))),
        )
        .child(
            button(
                "leech-keep-going",
                "Keep going",
                None,
                ButtonVariant::Primary,
                false,
                th,
            )
            .w_full()
            .h(th.sz(40.0))
            .mt(px(4.0))
            .on_click(cx.listener(|app, _, _, cx| app.leech_seen(cx))),
        );

    let raw_sheet = div()
        .w(th.sz(440.0))
        .max_w_full()
        .max_h_full()
        .rounded(px(16.0))
        .bg(th.base)
        .border_1()
        .border_color(th.popover_border)
        .shadow(th.popover_shadow())
        .overflow_hidden()
        .flex()
        .flex_col()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(sheet_inner);
    let (sheet, anchored_pos) = crate::views::modals::apply_modal_resize(
        raw_sheet,
        crate::app::ResizableModal::ReviewLeech,
        app,
        window,
        th,
        cx,
    );

    crate::views::modals::bind_modal_resize_scrim(
        div()
            .id("review-leech-over")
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
            app.reset_modal_pos(crate::app::ResizableModal::ReviewLeech);
            app.leech_seen(cx);
        }
    }))
    .child(sheet.when_some(anchored_pos, |d, [x, y]| {
        d.absolute().left(th.sz(x)).top(th.sz(y))
    }))
}

/// A picture of a card over everything else.
fn enlarged(
    app: &YeduApp,
    picture: &hanstat_review::card::Picture,
    window: &Window,
    th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> Stateful<Div> {
    let view = window.viewport_size();
    let (w, h) = (f32::from(view.width) - 64.0, f32::from(view.height) - 64.0);
    let (pw, ph) = (picture.width.max(1) as f32, picture.height.max(1) as f32);
    // Small ones not more than three times as large.
    let zoom = (w / pw).min(h / ph).min(3.0);
    let (w, h) = (pw * zoom, ph * zoom);
    let image = app.review.study.as_ref().and_then(|s| {
        let file = picture.file.as_ref()?;
        let across = (w * window.scale_factor()).round() as u32;
        let svg = picture.ending == "svg";
        s.art
            .update(cx, |a, cx| a.picture(file, svg, across, false, cx))
            .0
    });
    div()
        .id("review-enlarged")
        .absolute()
        .inset_0()
        .occlude()
        .bg(th.scrim)
        .flex()
        .items_center()
        .justify_center()
        .cursor(CursorStyle::PointingHand)
        .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
        .on_click(cx.listener(|app, _, _, cx| {
            if let Some(s) = app.review.study.as_mut() {
                s.large = None;
            }
            cx.notify();
        }))
        .children(image.map(|i| img(i).w(px(w)).h(px(h)).rounded(px(8.0))))
}

// ------------------------------------------------------------------ done

/// After the last card.
pub fn finished(
    app: &mut YeduApp,
    window: &mut Window,
    cx: &mut Context<YeduApp>,
) -> Stateful<Div> {
    let th = app.theme();
    let page = div()
        .id("review-done")
        .flex_1()
        .min_h_0()
        .w_full()
        .overflow_y_scroll();
    let Some(s) = app.review.study.as_ref() else {
        return page;
    };
    let t = s.view.tally;
    let summary = app.review.summary.clone();
    let left = summary.as_ref().map_or(0, |s| s.counts.all());
    let minutes = lasting(((t.took_ms + 30_000) / 60_000).max(1) as u32);
    let mut about = if t.cards == 0 {
        "There was nothing to study.".to_owned()
    } else {
        let cards = many(t.cards, "card");
        format!("{cards} in {minutes}. {} remembered.", t.remembered)
    };
    let later = match s.view.step {
        Step::Done { later } => later,
        _ => None,
    };
    if let Some(at) = later {
        about += &format!(" The next card comes back at {}.", clock(at));
    }
    let head = if s.view.practice {
        "Practice finished"
    } else if left > 0 || s.is_deck() {
        "This round is done"
    } else if later.is_some() {
        "Done for now"
    } else {
        "Done for today"
    };
    let tile = |glyph: Icon, value: String, what: &'static str| {
        card(&th)
            .w(th.sz(180.0))
            .p(th.sz(18.0))
            .flex()
            .flex_col()
            .items_center()
            .gap(px(4.0))
            .child(icon(glyph, 20.0, false, th.mauve_ink))
            .child(
                div()
                    .text_size(rems(22.0 / 16.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(value),
            )
            .child(
                div()
                    .text_size(rems(13.0 / 16.0))
                    .text_color(th.muted)
                    .child(what),
            )
    };
    let mut tiles = div()
        .pt(th.sz(10.0))
        .flex()
        .flex_wrap()
        .justify_center()
        .gap(th.sz(14.0));
    if let Some(s) = &summary
        && s.streak > 0
    {
        let streak = fmt_int(u64::from(s.streak));
        tiles = tiles.child(tile(Icon::Streak, streak, "day streak"));
    }
    if t.cards > 0 {
        let part = f64::from(t.remembered) / f64::from(t.cards);
        tiles = tiles.child(tile(
            Icon::Accuracy,
            format!("{:.0}%", part * 100.0),
            "remembered",
        ));
    }
    if t.known > 0 {
        tiles = tiles.child(tile(Icon::Learned, format!("+{}", t.known), "words known"));
    }
    let mut next = div()
        .pt(th.sz(14.0))
        .flex()
        .flex_wrap()
        .justify_center()
        .gap(px(10.0));
    if left > 0 {
        let label = format!("Go on with {}", many(left, "card"));
        next = next.child(
            button(
                "done-on",
                label,
                Some(Icon::Play),
                ButtonVariant::Primary,
                false,
                &th,
            )
            .h(th.sz(40.0))
            .on_click(cx.listener(move |app, _, _, cx| {
                // The same round, if what is left has come back.
                if later.is_some_and(|at| at <= now_ms()) {
                    app.go_on_studying(cx);
                } else {
                    app.study(What::All, cx);
                }
            })),
        );
    } else if let Some(book) = app.store.hero_book() {
        let (id, name) = (book.id.clone(), book.title.clone());
        next = next.child(
            button(
                "done-book",
                SharedString::from(format!("Continue {name}")),
                Some(Icon::Reader),
                ButtonVariant::Primary,
                false,
                &th,
            )
            .h(th.sz(40.0))
            .max_w(th.sz(420.0))
            .on_click(cx.listener(move |app, _, _, cx| {
                app.leave_study(cx);
                app.open_book_in_reader(&id, cx);
            })),
        );
    }
    if summary.as_ref().is_some_and(|s| s.new_left() > 0) {
        next = next.child(more_new(&th, cx));
    }
    next = next.child(
        button(
            "done-back",
            "Back to decks",
            None,
            ButtonVariant::Secondary,
            false,
            &th,
        )
        .h(th.sz(40.0))
        .on_click(cx.listener(|app, _, _, cx| app.leave_study(cx))),
    );
    let rules = summary
        .as_ref()
        .map(|s| s.rules.clone())
        .unwrap_or_default();
    let streak = summary.as_ref().map_or(0, |s| s.streak);
    let new_medals = if rules.medals {
        s.view.new_medals.clone()
    } else {
        Vec::new()
    };
    let mascot_el = rules.mascot.then(|| {
        let pic = finish_mascot_picture(app, 150.0 * th.ui_scale);
        let mood = hanstat_reading_core::mascot::review_mood(
            t.cards,
            t.remembered,
            s.view.practice || s.is_deck(),
            !new_medals.is_empty(),
            streak,
        );
        let speech = (t.cards > 0).then(|| {
            hanstat_reading_core::mascot::review_finish_text(
                app.store.settings.mascot_design.number(),
                mood,
                s.finish_seed,
            )
        });
        div()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(6.0))
            .children(pic)
            .children(speech.map(|line| {
                div()
                    .px(px(14.0))
                    .py(px(6.0))
                    .rounded_full()
                    .bg(th.card_bg)
                    .border_1()
                    .border_color(th.card_border)
                    .text_size(rems(13.5 / 16.0))
                    .text_color(th.subtext1)
                    .child(line)
            }))
    });

    let medal_card = new_medals.first().map(|m| {
        card(&th)
            .mt(th.sz(6.0))
            .px(th.sz(18.0))
            .py(th.sz(12.0))
            .rounded(px(14.0))
            .flex()
            .items_center()
            .gap(th.sz(12.0))
            .child(icon(Icon::Medal, 24.0, false, th.yellow))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_start()
                    .text_left()
                    .child(
                        div()
                            .text_size(rems(15.0 / 16.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(th.text)
                            .child(m.title.clone()),
                    )
                    .child(
                        div()
                            .text_size(rems(12.5 / 16.0))
                            .text_color(th.muted)
                            .child(if new_medals.len() > 1 {
                                format!("New medal (+{} more)", new_medals.len() - 1)
                            } else {
                                "New medal".to_owned()
                            }),
                    ),
            )
    });

    let confetti_el = s
        .confetti_started
        .filter(|_| rules.confetti && !app.reduce_motion && t.cards > 0)
        .and_then(|started| {
            let elapsed = started.elapsed().as_secs_f32();
            (elapsed < 1.5).then(|| confetti_overlay(elapsed, s.finish_seed, &th))
        });

    let tomorrow = summary
        .as_ref()
        .filter(|_| left == 0 && later.is_none())
        .and_then(|s| next_time(s));
    let high = f32::from(window.viewport_size().height);
    page.relative().children(confetti_el).child(
        div()
            .w_full()
            .px(px(32.0))
            .pt(px((high * 0.08).min(90.0)))
            .pb(px(32.0))
            .flex()
            .flex_col()
            .items_center()
            .gap(th.sz(10.0))
            .text_center()
            .children(mascot_el)
            .child(
                div()
                    .text_size(rems(28.0 / 16.0))
                    .line_height(rems(36.0 / 16.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(head),
            )
            .child(
                div()
                    .text_size(rems(15.0 / 16.0))
                    .text_color(th.subtext1)
                    .child(about),
            )
            .child(tiles)
            .children(medal_card)
            .child(next)
            .children(tomorrow.map(|t| {
                div()
                    .pt(px(6.0))
                    .text_size(rems(13.0 / 16.0))
                    .text_color(th.muted)
                    .child(t)
            })),
    )
}

fn finish_mascot_picture(app: &YeduApp, height: f32) -> Option<Div> {
    if let Some(pic) = mascot_picture(app, height) {
        return Some(pic);
    }
    // Even if the floating reader mascot is off, Fun -> Mascot renders the
    // selected mascot design on the Review finish screen.
    let settings = &app.store.settings;
    let night = crate::mascot::is_night_now(settings);
    Some(div().flex_none().child(crate::mascot::preview(
        settings.mascot_design,
        night,
        height,
    )))
}

/// 1.5-second celebratory confetti burst (`done.png`).
fn confetti_overlay(elapsed: f32, seed: u64, th: &YeduTheme) -> Div {
    let progress = (elapsed / 1.5).clamp(0.0, 1.0);
    let fade = if progress > 0.72 {
        (1.0 - (progress - 0.72) / 0.28).clamp(0.0, 1.0)
    } else {
        1.0
    };
    let palette = [
        th.mauve, th.yellow, th.green, th.blue, th.pink, th.peach, th.teal,
    ];
    let draw = canvas(
        |_, _, _| {},
        move |b, (), window, _| {
            let mut rng = seed ^ 0x9e37_79b9_7f4a_7c15;
            let mut next = || {
                rng ^= rng << 13;
                rng ^= rng >> 7;
                rng ^= rng << 17;
                (rng as f64 / u64::MAX as f64) as f32
            };
            let w = f32::from(b.size.width).max(1.0);
            let h = f32::from(b.size.height).max(1.0);
            for i in 0..72usize {
                let x0 = next() * w;
                let y0 = -20.0 + next() * (h * 0.45);
                let vx = (next() - 0.5) * 140.0;
                let vy = 110.0 + next() * 240.0;
                let sw = 5.0 + next() * 6.0;
                let sh = 3.0 + next() * 5.0;
                let x = x0 + vx * elapsed + (elapsed * 5.0 + i as f32).sin() * 14.0;
                let y = y0 + vy * elapsed + 160.0 * elapsed * elapsed;
                if y < -20.0 || y > h + 20.0 {
                    continue;
                }
                let col = with_alpha(palette[i % palette.len()], 0.85 * fade);
                let rect = Bounds::new(
                    point(b.left() + px(x), b.top() + px(y)),
                    size(px(sw), px(sh)),
                );
                window.paint_quad(fill(rect, col).corner_radii(px(1.5)));
            }
        },
    );
    div().absolute().inset_0().child(draw.size_full())
}

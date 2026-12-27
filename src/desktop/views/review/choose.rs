//! "Choose cards" dialog: forgotten lately, from one book, get ahead,
//! more new cards, or any set from the Cards page.

use super::parts::{EDGE, dialog, foot, named, small, stepper};
use super::today::{lasting, many};
use crate::app::YeduApp;
use crate::components::{
    ButtonVariant, button, icon_button, menu_row_trailing, popover_surface, toggle_switch,
};
use crate::icons::{Icon, icon};
use crate::review_browse::ChoosePick;
use crate::theme::{YeduTheme, with_alpha};
use gpui::{
    Context, CursorStyle, Div, FontWeight, MouseButton, deferred, div, prelude::*, px, rems,
};

pub fn render(app: &YeduApp, th: &YeduTheme, cx: &mut Context<YeduApp>) -> Div {
    let close = icon_button("choose-close", Icon::Close, false, None, th)
        .on_click(cx.listener(|app, _, _, cx| app.close_choose_cards(cx)));

    let head = div()
        .flex_none()
        .px(th.sz(EDGE))
        .pt(th.sz(22.0))
        .pb(th.sz(10.0))
        .flex()
        .items_center()
        .justify_between()
        .child(
            div()
                .text_size(rems(21.0 / 16.0))
                .font_weight(FontWeight::SEMIBOLD)
                .child("Choose cards"),
        )
        .child(close);

    let Some(state) = app.review.choose.as_ref() else {
        return dialog(520.0, th).child(head);
    };

    if state.loading {
        return dialog(520.0, th).child(head).child(
            div()
                .px(th.sz(EDGE))
                .py(th.sz(28.0))
                .text_color(th.muted)
                .child("Checking your cards…"),
        );
    }

    if let Some(why) = &state.problem {
        return dialog(520.0, th).child(head).child(
            div()
                .px(th.sz(EDGE))
                .py(th.sz(20.0))
                .text_color(th.red_ink)
                .child(why.clone()),
        );
    }

    let Some(choices) = state.choices.as_ref() else {
        return dialog(520.0, th).child(head);
    };

    let daily_new = app.review.summary.as_ref().map_or(10, |s| s.rules.new);

    let forgotten_n = choices.forgotten.len() as u32;
    let forgotten_sub = if forgotten_n == 0 {
        "none forgotten in the last 7 days".into()
    } else {
        format!(
            "{} you got wrong in the last 7 days",
            many(forgotten_n, "card")
        )
    };

    let book_sub = match choices.books.get(state.book_idx) {
        Some((bid, n)) => format!("{}, {}", app.book_title_for(bid), many(*n, "card")),
        None => "no cards linked to a book yet".into(),
    };

    let ahead_n = choices.ahead.len() as u32;
    let ahead_sub = if ahead_n == 0 {
        "no cards coming up yet".into()
    } else {
        format!("{} nearly due; free up tomorrow", many(ahead_n, "card"))
    };

    let new_sub = if choices.new_left == 0 {
        "no new cards left".into()
    } else {
        format!("on top of today's {daily_new}")
    };

    let cards_page_count = if !app.review.browse.selected.is_empty() {
        app.review.browse.selected.len() as u32
    } else if app.review.browse.filter.is_set() {
        app.review.browse.found.cards.len() as u32
    } else {
        0
    };
    let cards_page_sub = if cards_page_count > 0 {
        format!("{} from the Cards page", many(cards_page_count, "card"))
    } else {
        "any set from the Cards page".into()
    };

    let option_row = |id: &'static str,
                      pick: ChoosePick,
                      glyph: Icon,
                      title: &'static str,
                      sub: String,
                      enabled: bool,
                      extra: Option<Div>,
                      cx: &mut Context<YeduApp>| {
        let on = state.pick == pick;
        let bg = if on {
            with_alpha(th.mauve, if th.dark { 0.16 } else { 0.10 })
        } else {
            th.card_bg
        };
        let border = if on {
            with_alpha(th.mauve, 0.55)
        } else {
            th.card_border
        };
        let radio = div()
            .size(th.sz(19.0))
            .flex_none()
            .rounded_full()
            .border_2()
            .border_color(if on { th.mauve } else { th.muted })
            .flex()
            .items_center()
            .justify_center()
            .when(on, |d| {
                d.bg(th.mauve)
                    .child(div().size(th.sz(7.0)).rounded_full().bg(th.on_accent))
            });

        div()
            .id(id)
            .w_full()
            .rounded(px(11.0))
            .bg(bg)
            .border_1()
            .border_color(border)
            .px(th.sz(14.0))
            .py(th.sz(11.0))
            .flex()
            .flex_col()
            .gap(px(8.0))
            .when(!enabled, |d| d.opacity(0.45))
            .when(enabled, |d| {
                d.cursor(CursorStyle::PointingHand)
                    .hover(|s| s.border_color(with_alpha(th.mauve, 0.6)))
                    .on_click(cx.listener(move |app, _, _, cx| {
                        if let Some(s) = app.review.choose.as_mut() {
                            s.pick = pick;
                            s.book_menu = false;
                        }
                        cx.notify();
                    }))
            })
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(th.sz(12.0))
                    .child(icon(
                        glyph,
                        18.0,
                        false,
                        if on { th.mauve_ink } else { th.subtext1 },
                    ))
                    .child(named(title, sub, th))
                    .child(radio),
            )
            .children(extra)
    };

    // Extra book selector when "From one book" is chosen and there are multiple books.
    let book_extra = (state.pick == ChoosePick::Book && choices.books.len() > 1).then(|| {
        let open = state.book_menu;
        let current = choices
            .books
            .get(state.book_idx)
            .map(|(bid, n)| format!("{} ({})", app.book_title_for(bid), many(*n, "card")))
            .unwrap_or_default();
        div()
            .relative()
            .pl(th.sz(30.0))
            .child(
                button(
                    "choose-book-pick",
                    current,
                    Some(Icon::Expand),
                    ButtonVariant::Secondary,
                    false,
                    th,
                )
                .h(th.sz(32.0))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |app, _, _, cx| {
                    cx.stop_propagation();
                    if let Some(s) = app.review.choose.as_mut() {
                        s.book_menu = !open;
                    }
                    cx.notify();
                })),
            )
            .when(open, |d| {
                let mut m = popover_surface(th)
                    .id("choose-book-menu")
                    .absolute()
                    .top(th.sz(36.0))
                    .left(th.sz(30.0))
                    .w(th.sz(320.0))
                    .max_h(th.sz(220.0))
                    .overflow_y_scroll()
                    .occlude()
                    .on_mouse_down_out(cx.listener(|app, _, _, cx| {
                        if let Some(s) = app.review.choose.as_mut() {
                            s.book_menu = false;
                        }
                        cx.notify();
                    }));
                for (i, (bid, n)) in choices.books.iter().enumerate() {
                    let title = format!("{} ({})", app.book_title_for(bid), many(*n, "card"));
                    m = m.child(
                        menu_row_trailing(
                            ("choose-book-opt", i),
                            title,
                            None,
                            (state.book_idx == i).then_some(Icon::Confirm),
                            th,
                        )
                        .on_click(cx.listener(move |app, _, _, cx| {
                            if let Some(s) = app.review.choose.as_mut() {
                                s.book_idx = i;
                                s.book_menu = false;
                            }
                            cx.notify();
                        })),
                    );
                }
                d.child(deferred(m).with_priority(2))
            })
    });

    // Extra stepper when "More new cards" is selected.
    let new_extra = (state.pick == ChoosePick::MoreNew && choices.new_left > 0).then(|| {
        let max = choices.new_left;
        let cur = state.more_new.min(max);
        div()
            .pl(th.sz(30.0))
            .flex()
            .items_center()
            .gap(px(10.0))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(small("How many", th))
            .child(stepper(
                "choose-more-new",
                cur.to_string(),
                (cur > 1, cur < max),
                th,
                cx,
                move |app, by, cx| {
                    if let Some(s) = app.review.choose.as_mut() {
                        let step = if by > 0 { 5 } else { -5 };
                        let next = (s.more_new as i32 + step).clamp(1, max as i32) as u32;
                        s.more_new = next;
                        cx.notify();
                    }
                },
            ))
    });

    let locked_count = state.pick == ChoosePick::MoreNew;
    let count_on = state.effective_count_answers();
    let count_row = div()
        .w_full()
        .pt(th.sz(8.0))
        .flex()
        .items_center()
        .gap(th.sz(14.0))
        .child(named(
            "Count these answers",
            if locked_count {
                "New cards always count"
            } else {
                "Off: practise only, dates stay as they are"
            },
            th,
        ))
        .child(
            toggle_switch("choose-count", count_on, th)
                .when(locked_count, |d| d.opacity(0.6))
                .when(!locked_count, |d| {
                    d.on_click(cx.listener(|app, _, _, cx| {
                        if let Some(s) = app.review.choose.as_mut() {
                            s.count_answers = !s.count_answers;
                        }
                        cx.notify();
                    }))
                }),
        );

    let selected_count: u32 = match state.pick {
        ChoosePick::Forgotten => forgotten_n,
        ChoosePick::Book => choices.books.get(state.book_idx).map_or(0, |b| b.1),
        ChoosePick::Ahead => ahead_n,
        ChoosePick::MoreNew => state.more_new.min(choices.new_left),
        ChoosePick::CardsPage => cards_page_count,
    };

    let footer_text = if state.pick == ChoosePick::CardsPage && cards_page_count == 0 {
        "Opens the Cards page".into()
    } else if selected_count == 0 {
        "No cards to study".into()
    } else if let Some(mins) = choices.minutes(selected_count) {
        format!("{}, about {}", many(selected_count, "card"), lasting(mins))
    } else {
        many(selected_count, "card")
    };

    let can_start = selected_count > 0 || state.pick == ChoosePick::CardsPage;
    let go_label = if state.pick == ChoosePick::CardsPage && cards_page_count == 0 {
        "Open Cards"
    } else {
        "Start"
    };

    dialog(520.0, th)
        .child(head)
        .child(
            div()
                .id("choose-body")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .px(th.sz(EDGE))
                .py(th.sz(8.0))
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(option_row(
                    "choose-forgotten",
                    ChoosePick::Forgotten,
                    Icon::Undo,
                    "Forgotten lately",
                    forgotten_sub,
                    forgotten_n > 0,
                    None,
                    cx,
                ))
                .child(option_row(
                    "choose-book",
                    ChoosePick::Book,
                    Icon::Reader,
                    "From one book",
                    book_sub,
                    !choices.books.is_empty(),
                    book_extra,
                    cx,
                ))
                .child(option_row(
                    "choose-ahead",
                    ChoosePick::Ahead,
                    Icon::Time,
                    "Get ahead",
                    ahead_sub,
                    ahead_n > 0,
                    None,
                    cx,
                ))
                .child(option_row(
                    "choose-new",
                    ChoosePick::MoreNew,
                    Icon::Add,
                    "More new cards",
                    new_sub,
                    choices.new_left > 0,
                    new_extra,
                    cx,
                ))
                .child(option_row(
                    "choose-cards",
                    ChoosePick::CardsPage,
                    Icon::Tags,
                    "By tag, state or search",
                    cards_page_sub,
                    true,
                    None,
                    cx,
                ))
                .child(count_row),
        )
        .child(
            foot(footer_text, th)
                .child(
                    button(
                        "choose-cancel",
                        "Cancel",
                        None,
                        ButtonVariant::Secondary,
                        false,
                        th,
                    )
                    .h(th.sz(36.0))
                    .on_click(cx.listener(|app, _, _, cx| app.close_choose_cards(cx))),
                )
                .child(
                    button(
                        "choose-start",
                        go_label,
                        None,
                        ButtonVariant::Primary,
                        !can_start,
                        th,
                    )
                    .h(th.sz(36.0))
                    .when(can_start, |b| {
                        b.on_click(cx.listener(|app, _, _, cx| app.start_choose_cards(cx)))
                    }),
                ),
        )
}

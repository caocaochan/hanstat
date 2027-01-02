//! Chapter preparation modal (`prepare.png` left): unknown words in a chapter
//! sorted by usefulness (or chapter order), live coverage before/after, pulling
//! existing new cards forward instead of duplicating them.

use crate::app::{ActiveModal, YeduApp};
use crate::components::{ButtonVariant, button, icon_button, popover_surface, tip};
use crate::icons::{Icon, icon};
use crate::theme::{YeduTheme, with_alpha};
use gpui::{
    Context, CursorStyle, Div, FontWeight, MouseButton, SharedString, deferred, div, prelude::*,
    px, rems,
};

pub fn render_prepare_modal(app: &mut YeduApp, th: &YeduTheme, cx: &mut Context<YeduApp>) -> Div {
    let Some(st) = app.review.prepare.clone() else {
        return div();
    };
    let ch_num = st.chapter + 1;
    let ch_title = st
        .plan
        .as_ref()
        .map(|p| p.chapter_title.clone())
        .or_else(|| {
            st.chapters
                .iter()
                .find(|(i, _)| *i == st.chapter)
                .map(|(_, s)| s.clone())
        })
        .unwrap_or_else(|| format!("Chapter {ch_num}"));

    let header = div()
        .flex()
        .items_start()
        .justify_between()
        .gap(px(12.0))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(3.0))
                .child(
                    div()
                        .text_size(rems(20.0 / 16.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(th.text)
                        .child(format!("Prepare Chapter {ch_num}")),
                )
                .child(
                    div()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(rems(13.0 / 16.0))
                                .text_color(th.muted)
                                .truncate()
                                .child(format!("{} · {}", st.book_title, ch_title)),
                        )
                        .when(st.chapters.len() > 1, |row| {
                            let ch_open = st.chapter_menu_open;
                            let chapter_menu = ch_open.then(|| {
                                let mut menu = popover_surface(th)
                                    .id("prepare-ch-menu")
                                    .occlude()
                                    .absolute()
                                    .top(th.sz(28.0))
                                    .left(px(0.0))
                                    .w(th.sz(300.0))
                                    .max_h(th.sz(260.0))
                                    .overflow_y_scroll()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation()
                                    })
                                    .on_mouse_down_out(cx.listener(|app, _, _, cx| {
                                        if let Some(p) = app.review.prepare.as_mut() {
                                            p.chapter_menu_open = false;
                                        }
                                        cx.notify();
                                    }));
                                for (i, lbl) in &st.chapters {
                                    let idx = *i;
                                    let active = idx == st.chapter;
                                    menu = menu.child(
                                        div()
                                            .id(("prep-ch-opt", idx))
                                            .px(px(10.0))
                                            .py(px(6.0))
                                            .rounded(px(6.0))
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .gap(px(8.0))
                                            .cursor(CursorStyle::PointingHand)
                                            .bg(if active {
                                                with_alpha(th.mauve, 0.16)
                                            } else {
                                                gpui::transparent_black()
                                            })
                                            .hover(|s| s.bg(th.hover_fill))
                                            .text_size(rems(13.0 / 16.0))
                                            .text_color(if active { th.mauve_ink } else { th.text })
                                            .on_click(cx.listener(move |app, _, _, cx| {
                                                if let Some(p) = app.review.prepare.as_mut() {
                                                    p.chapter = idx;
                                                    p.chapter_menu_open = false;
                                                }
                                                app.load_chapter_prepare_plan(cx);
                                                cx.notify();
                                            }))
                                            .child(
                                                div().flex_1().min_w_0().truncate().child(format!(
                                                    "{}. {}",
                                                    idx + 1,
                                                    lbl
                                                )),
                                            )
                                            .when(active, |d| {
                                                d.child(icon(
                                                    Icon::Confirm,
                                                    13.0,
                                                    true,
                                                    th.mauve_ink,
                                                ))
                                            }),
                                    );
                                }
                                deferred(menu).with_priority(4)
                            });
                            row.child(
                                div()
                                    .relative()
                                    .child(
                                        div()
                                            .id("prepare-ch-pick")
                                            .px(px(8.0))
                                            .py(px(2.0))
                                            .rounded(px(6.0))
                                            .bg(th.surface0)
                                            .border_1()
                                            .border_color(if ch_open {
                                                th.mauve
                                            } else {
                                                th.card_border
                                            })
                                            .flex()
                                            .items_center()
                                            .gap(px(4.0))
                                            .cursor(CursorStyle::PointingHand)
                                            .text_size(rems(11.5 / 16.0))
                                            .text_color(th.subtext1)
                                            .hover(|s| s.bg(th.hover_fill))
                                            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                                cx.stop_propagation()
                                            })
                                            .on_click(cx.listener(|app, _, _, cx| {
                                                if let Some(p) = app.review.prepare.as_mut() {
                                                    p.chapter_menu_open = !p.chapter_menu_open;
                                                    p.deck_menu_open = false;
                                                }
                                                cx.notify();
                                            }))
                                            .child("Change chapter")
                                            .child(icon(Icon::Expand, 11.0, false, th.subtext1)),
                                    )
                                    .children(chapter_menu),
                            )
                        }),
                ),
        )
        .child(
            icon_button("prepare-close", Icon::Close, false, None, th)
                .tooltip(tip("Close (Esc)", th.dark))
                .on_click(cx.listener(|app, _, window, cx| {
                    app.review.prepare = None;
                    if app.active_modal == Some(ActiveModal::ReviewPrepare) {
                        app.close_active_modal(Some(window), cx);
                    }
                    cx.notify();
                })),
        );

    let mut body = div()
        .relative()
        .w(th.sz(620.0))
        .max_w_full()
        .flex()
        .flex_col()
        .gap(px(14.0))
        .child(header);

    if st.loading {
        body = body.child(
            div()
                .py(px(40.0))
                .flex()
                .items_center()
                .justify_center()
                .text_size(rems(14.0 / 16.0))
                .text_color(th.muted)
                .child("Finding unknown words in this chapter…"),
        );
    } else if let Some(err) = &st.error {
        body = body.child(
            div()
                .p(px(14.0))
                .rounded(px(10.0))
                .bg(with_alpha(th.red, 0.12))
                .border_1()
                .border_color(with_alpha(th.red, 0.35))
                .text_size(rems(13.5 / 16.0))
                .text_color(th.red_ink)
                .child(err.clone()),
        );
    } else if let Some(plan) = &st.plan {
        let base_pct = plan.base_coverage_pct();
        let after_pct = plan.with_selected_pct(&st.selected);
        let sel_count = st.selected.len();
        let pull_count = st
            .selected
            .iter()
            .filter(|&&i| plan.words.get(i).is_some_and(|w| w.existing.is_some()))
            .count();

        // Live coverage banner (matching prepare.png left)
        let coverage_banner = div()
            .w_full()
            .px(px(16.0))
            .py(px(12.0))
            .rounded(px(10.0))
            .bg(with_alpha(th.green, if th.dark { 0.14 } else { 0.10 }))
            .border_1()
            .border_color(with_alpha(th.green, 0.35))
            .flex()
            .items_center()
            .gap(px(10.0))
            .child(icon(Icon::Learned, 18.0, false, th.green_ink))
            .child(
                div()
                    .flex_1()
                    .text_size(rems(14.0 / 16.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(th.text)
                    .child(if sel_count == 0 {
                        format!("You already know {base_pct:.0}% of this chapter.")
                    } else {
                        let card_word = if sel_count == 1 { "card" } else { "cards" };
                        format!(
                            "With these {sel_count} {card_word} you will know {after_pct:.0}% of the chapter, up from {base_pct:.0}%."
                        )
                    }),
            );

        // Sort + selection controls row
        let sort_label = if st.by_chapter_order {
            "Sorted by chapter order"
        } else {
            "Sorted by usefulness in this chapter"
        };
        let effective_deck = st.deck.or_else(|| {
            app.review
                .summary
                .as_ref()
                .and_then(|s| s.rules.plus_deck(st.lang))
        });
        let deck_label = effective_deck
            .and_then(|id| st.decks.iter().find(|d| d.id == id))
            .map(|d| d.name.clone())
            .unwrap_or_else(|| "Words from books".to_owned());

        let deck_open = st.deck_menu_open;
        let deck_menu = deck_open.then(|| {
            let mut menu = popover_surface(th)
                .id("prepare-deck-menu")
                .occlude()
                .absolute()
                .top(th.sz(30.0))
                .right(px(0.0))
                .w(th.sz(260.0))
                .max_h(th.sz(240.0))
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_mouse_down_out(cx.listener(|app, _, _, cx| {
                    if let Some(p) = app.review.prepare.as_mut() {
                        p.deck_menu_open = false;
                    }
                    cx.notify();
                }));
            for d in &st.decks {
                let did = d.id;
                let active = effective_deck == Some(did);
                menu = menu.child(
                    div()
                        .id(("prep-deck-opt", did as usize))
                        .px(px(10.0))
                        .py(px(6.0))
                        .rounded(px(6.0))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .cursor(CursorStyle::PointingHand)
                        .bg(if active {
                            with_alpha(th.mauve, 0.16)
                        } else {
                            gpui::transparent_black()
                        })
                        .hover(|s| s.bg(th.hover_fill))
                        .text_size(rems(13.0 / 16.0))
                        .text_color(if active { th.mauve_ink } else { th.text })
                        .on_click(cx.listener(move |app, _, _, cx| {
                            if let Some(p) = app.review.prepare.as_mut() {
                                p.deck = Some(did);
                                p.deck_menu_open = false;
                            }
                            cx.notify();
                        }))
                        .child(div().flex_1().min_w_0().truncate().child(d.path.clone()))
                        .when(active, |d| {
                            d.child(icon(Icon::Confirm, 13.0, true, th.mauve_ink))
                        }),
                );
            }
            deferred(menu).with_priority(4)
        });

        let controls = div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .child(
                div()
                    .id("prepare-sort-toggle")
                    .flex()
                    .items_center()
                    .gap(px(5.0))
                    .px(px(8.0))
                    .py(px(4.0))
                    .rounded(px(6.0))
                    .cursor(CursorStyle::PointingHand)
                    .text_size(rems(12.5 / 16.0))
                    .text_color(th.subtext1)
                    .hover(|s| s.bg(th.hover_fill).text_color(th.text))
                    .on_click(cx.listener(|app, _, _, cx| {
                        if let Some(p) = app.review.prepare.as_mut() {
                            p.by_chapter_order = !p.by_chapter_order;
                        }
                        cx.notify();
                    }))
                    .child(icon(Icon::Sort, 13.0, false, th.muted))
                    .child(sort_label),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .when(!st.decks.is_empty(), |row| {
                        row.child(
                            div()
                                .relative()
                                .child(
                                    div()
                                        .id("prepare-deck-btn")
                                        .px(px(8.0))
                                        .py(px(3.0))
                                        .rounded(px(6.0))
                                        .bg(th.surface0)
                                        .border_1()
                                        .border_color(if deck_open {
                                            th.mauve
                                        } else {
                                            th.card_border
                                        })
                                        .flex()
                                        .items_center()
                                        .gap(px(4.0))
                                        .cursor(CursorStyle::PointingHand)
                                        .text_size(rems(12.0 / 16.0))
                                        .text_color(th.subtext1)
                                        .hover(|s| s.bg(th.hover_fill))
                                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                            cx.stop_propagation()
                                        })
                                        .on_click(cx.listener(|app, _, _, cx| {
                                            if let Some(p) = app.review.prepare.as_mut() {
                                                p.deck_menu_open = !p.deck_menu_open;
                                                p.chapter_menu_open = false;
                                            }
                                            cx.notify();
                                        }))
                                        .child(format!("Deck: {deck_label}"))
                                        .child(icon(Icon::Expand, 11.0, false, th.subtext1)),
                                )
                                .children(deck_menu),
                        )
                    })
                    .child(
                        div()
                            .id("prepare-sel-all")
                            .cursor(CursorStyle::PointingHand)
                            .text_size(rems(12.5 / 16.0))
                            .text_color(th.mauve_ink)
                            .on_click(cx.listener(|app, _, _, cx| {
                                if let Some(p) = app.review.prepare.as_mut()
                                    && let Some(plan) = &p.plan
                                {
                                    if p.selected.len() == plan.words.len() {
                                        p.selected.clear();
                                    } else {
                                        p.selected = (0..plan.words.len()).collect();
                                    }
                                }
                                cx.notify();
                            }))
                            .child(if sel_count == plan.words.len() && !plan.words.is_empty() {
                                "Clear all"
                            } else {
                                "Select all"
                            }),
                    ),
            );

        // Word list
        let mut order: Vec<usize> = (0..plan.words.len()).collect();
        if st.by_chapter_order {
            order.sort_by_key(|&i| plan.words[i].first_pos);
        } else {
            order.sort_by(|&a, &b| {
                plan.words[b]
                    .count
                    .cmp(&plan.words[a].count)
                    .then(plan.words[a].first_pos.cmp(&plan.words[b].first_pos))
            });
        }

        let list = if order.is_empty() {
            div()
                .flex_1()
                .w_full()
                .px(px(22.0))
                .py(px(28.0))
                .text_center()
                .text_size(rems(14.0 / 16.0))
                .text_color(th.muted)
                .child("No unknown words left in this chapter — you are ready to read!")
                .into_any_element()
        } else {
            let mut rows = div()
                .id("prepare-word-list")
                .w_full()
                .flex_1()
                .min_h(th.sz(120.0))
                .overflow_y_scroll()
                .px(px(22.0))
                .pb(px(14.0))
                .flex()
                .flex_col()
                .gap(px(4.0));
            for idx in order {
                let w = &plan.words[idx];
                let checked = st.selected.contains(&idx);
                let existing_badge = w.existing.as_ref().map(|ex| {
                    if ex.is_new {
                        "Already a new card · will come first"
                    } else {
                        "Already in Review"
                    }
                });
                rows = rows.child(
                    div()
                        .id(("prep-word-row", idx))
                        .w_full()
                        .px(px(12.0))
                        .py(px(9.0))
                        .rounded(px(9.0))
                        .bg(if checked {
                            with_alpha(th.mauve, if th.dark { 0.11 } else { 0.07 })
                        } else {
                            th.card_bg
                        })
                        .border_1()
                        .border_color(if checked {
                            with_alpha(th.mauve, 0.35)
                        } else {
                            th.card_border
                        })
                        .hover(|s| s.bg(th.hover_fill))
                        .cursor(CursorStyle::PointingHand)
                        .flex()
                        .items_center()
                        .gap(px(12.0))
                        .on_click(cx.listener(move |app, _, _, cx| {
                            if let Some(p) = app.review.prepare.as_mut()
                                && !p.selected.remove(&idx)
                            {
                                p.selected.insert(idx);
                            }
                            cx.notify();
                        }))
                        .child(
                            div()
                                .flex_none()
                                .w(th.sz(18.0))
                                .h(th.sz(18.0))
                                .rounded(px(5.0))
                                .border_1()
                                .border_color(if checked { th.mauve } else { th.card_border })
                                .bg(if checked {
                                    th.mauve
                                } else {
                                    gpui::transparent_black()
                                })
                                .flex()
                                .items_center()
                                .justify_center()
                                .when(checked, |b| {
                                    b.child(icon(Icon::Confirm, 12.0, true, th.base))
                                }),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .flex()
                                        .items_baseline()
                                        .gap(px(8.0))
                                        .child(
                                            div()
                                                .text_size(rems(15.5 / 16.0))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(th.text)
                                                .child(w.word.clone()),
                                        )
                                        .when(!w.reading.is_empty(), |r| {
                                            r.child(
                                                div()
                                                    .text_size(rems(12.5 / 16.0))
                                                    .text_color(th.muted)
                                                    .truncate()
                                                    .child(w.reading.clone()),
                                            )
                                        })
                                        .when_some(existing_badge, |r, badge| {
                                            r.child(
                                                div()
                                                    .px(px(6.0))
                                                    .py(px(1.0))
                                                    .rounded(px(5.0))
                                                    .bg(with_alpha(th.blue, 0.14))
                                                    .text_size(rems(11.0 / 16.0))
                                                    .text_color(th.blue_ink)
                                                    .child(badge),
                                            )
                                        }),
                                )
                                .when(!w.meaning.is_empty(), |c| {
                                    c.child(
                                        div()
                                            .text_size(rems(12.5 / 16.0))
                                            .text_color(th.subtext1)
                                            .truncate()
                                            .child(w.meaning.clone()),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .flex_none()
                                .px(px(7.0))
                                .py(px(2.0))
                                .rounded(px(6.0))
                                .bg(th.surface0)
                                .text_size(rems(12.0 / 16.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(th.subtext1)
                                .child(format!("{}×", w.count)),
                        ),
                );
            }
            rows.into_any_element()
        };

        let new_count = sel_count.saturating_sub(pull_count);
        let go_label: SharedString = if st.submitting {
            "Preparing…".into()
        } else if pull_count > 0 && new_count == 0 {
            let cw = if pull_count == 1 { "card" } else { "cards" };
            format!("Bring {pull_count} {cw} forward and start").into()
        } else if sel_count == 1 {
            "Add 1 card and start".into()
        } else if pull_count > 0 {
            format!("Add {new_count} new & start").into()
        } else {
            format!("Add {new_count} cards and start").into()
        };

        let footer = div()
            .flex_none()
            .px(px(22.0))
            .py(px(14.0))
            .border_t_1()
            .border_color(th.hairline)
            .bg(th.mantle)
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(10.0))
            .child(
                div()
                    .flex_1()
                    .min_w(th.sz(140.0))
                    .text_size(rems(12.0 / 16.0))
                    .text_color(th.muted)
                    .child(if pull_count > 0 {
                        format!("{new_count} new · {pull_count} existing pulled forward")
                    } else {
                        "Names and known words are left out.".to_owned()
                    }),
            )
            .child(
                div()
                    .ml_auto()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_end()
                    .gap(px(8.0))
                    .child(
                        button(
                            "prepare-cancel",
                            "Cancel",
                            None,
                            ButtonVariant::Secondary,
                            false,
                            th,
                        )
                        .on_click(cx.listener(|app, _, window, cx| {
                            app.review.prepare = None;
                            if app.active_modal == Some(ActiveModal::ReviewPrepare) {
                                app.close_active_modal(Some(window), cx);
                            }
                            cx.notify();
                        })),
                    )
                    .child(
                        button(
                            "prepare-go",
                            go_label,
                            Some(Icon::Play),
                            ButtonVariant::Primary,
                            sel_count == 0 || st.submitting,
                            th,
                        )
                        .when(sel_count > 0 && !st.submitting, |b| {
                            b.on_click(cx.listener(|app, _, _, cx| {
                                app.commit_chapter_prepare(cx);
                            }))
                        }),
                    ),
            );

        let top = body
            .w_full()
            .flex_none()
            .px(px(22.0))
            .pt(px(22.0))
            .pb(px(12.0))
            .child(coverage_banner)
            .child(controls);

        return div()
            .w(th.sz(660.0))
            .h(th.sz(560.0))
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
            .child(top)
            .child(list)
            .child(footer);
    }

    div()
        .w(th.sz(660.0))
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
        .child(
            div()
                .id("prepare-modal-scroll")
                .w_full()
                .flex_auto()
                .min_h_0()
                .overflow_y_scroll()
                .p(px(22.0))
                .child(body.w_full()),
        )
}

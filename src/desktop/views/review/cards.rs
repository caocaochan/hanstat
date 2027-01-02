//! Review > Cards: search, filter, sort, preview, and change many cards at once.

use super::parts::{rows as framed_rows, small as part_small, tick};
use super::study::{FLAGS, flag_color};
use super::today::{header_tabs, many, new_card_button};
use crate::app::YeduApp;
use crate::components::{
    ButtonVariant, button, compact_button, divider_h, icon_button, kicker, menu_row,
    menu_row_trailing, pill_badge, placeholder_message, popover_surface, text_input, tip,
    two_step_danger_button,
};
use crate::icons::{Icon, icon};
use crate::review_browse::CardsPopover;
use crate::store::fmt_int;
use crate::theme::{YeduTheme, with_alpha};
use gpui::{
    Context, CursorStyle, Div, FontWeight, Hsla, MouseButton, SharedString, Stateful, Window,
    deferred, div, prelude::*, px, rems, uniform_list,
};
use hanstat_review::browse::{Change, Look, Row, Sort, State};
use hanstat_review::own::{Own, TEXT_KINDS};
use hanstat_review::study::What;

const ROW_H: f32 = 42.0;

pub fn state_colors(state: State, th: &YeduTheme) -> (Hsla, Hsla) {
    match state {
        State::New => (th.blue, th.blue_ink),
        State::Learning => (th.yellow, th.yellow_ink),
        State::Young => (th.teal, th.teal_ink),
        State::Mature => (th.green, th.green_ink),
        State::Leech => (th.red, th.red_ink),
        State::Paused => (th.surface2, th.muted),
    }
}

fn short_day(ms: i64) -> String {
    let at = hanstat::reading_stats::local(ms);
    at.strftime("%-d %b %Y").to_string()
}

pub fn render(
    app: &mut YeduApp,
    width: f32,
    window: &mut Window,
    cx: &mut Context<YeduApp>,
) -> Div {
    let th = app.theme();
    let search = app.ensure_cards_search(cx);
    if !app.review.browse.loaded && !app.review.browse.loading {
        app.refresh_cards(cx);
    }

    let show_sidebar = width >= 820.0 * th.ui_scale;
    let show_preview = width >= 1040.0 * th.ui_scale;

    // Prepare CardView width and live theme for the preview pane if present.
    if show_preview && let Some(look_card) = app.review.browse.look_card.clone() {
        let preview_w = 280.0 * th.ui_scale;
        let card_look = app.review.browse.look.as_ref().map(|l| {
            app.card_look_for(
                l.drawn.lang,
                l.drawn.traditional,
                Some(l.card.deck),
                None,
                false,
            )
        });
        look_card.update(cx, |v, cx| {
            if let Some(cl) = card_look {
                v.set_look(cl, cx);
            }
            v.set_width(preview_w, cx);
        });
    }

    let header = top_bar(app, &search, !show_sidebar, &th, window, cx);
    let chips = active_chips(app, &th, cx);

    let body = div()
        .flex_1()
        .min_h_0()
        .w_full()
        .flex()
        .gap(px(14.0))
        .when(show_sidebar, |d| d.child(sidebar(app, &th, cx)))
        .child(center_table(app, !show_sidebar, &th, window, cx))
        .when(show_preview, |d| d.child(preview_panel(app, &th, cx)));

    div()
        .size_full()
        .flex()
        .flex_col()
        .gap(px(14.0))
        .child(header)
        .children(chips)
        .child(body)
}

fn top_bar(
    app: &YeduApp,
    search: &gpui::Entity<crate::text_input::TextInput>,
    compact: bool,
    th: &YeduTheme,
    window: &Window,
    cx: &mut Context<YeduApp>,
) -> Div {
    let f = &app.review.browse.filter;
    let extra_filters = usize::from(f.flag.is_some())
        + usize::from(f.tag.is_some())
        + usize::from(f.lang.is_some())
        + usize::from(f.kind.is_some())
        + usize::from(f.book.is_some())
        + if compact {
            usize::from(f.deck.is_some()) + usize::from(f.state.is_some())
        } else {
            0
        };
    let filter_open = app.review.browse.popover == Some(CardsPopover::Filter);
    let filter_label = if extra_filters > 0 {
        format!("Filter ({extra_filters})")
    } else {
        "Filter".to_owned()
    };

    let search_box = div()
        .w(th.sz(if compact { 200.0 } else { 270.0 }))
        .flex()
        .items_center()
        .gap(px(6.0))
        .child(icon(Icon::Find, 15.0, false, th.muted))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(text_input(search, th, window, cx)),
        )
        .when(!f.text.is_empty(), |d| {
            d.child(
                icon_button("cards-search-clear", Icon::Close, false, None, th)
                    .size(th.sz(24.0))
                    .on_click(cx.listener(|app, _, _, cx| {
                        app.review.browse.filter.text.clear();
                        if let Some(s) = &app.review.browse.search {
                            s.update(cx, |i, cx| {
                                i.set_value(String::new());
                                cx.notify();
                            });
                        }
                        app.refresh_cards(cx);
                    })),
            )
        });

    let filter_btn = div()
        .relative()
        .child(
            button(
                "cards-filter-btn",
                filter_label,
                Some(Icon::Filter),
                if extra_filters > 0 || filter_open {
                    ButtonVariant::Secondary
                } else {
                    ButtonVariant::Ghost
                },
                false,
                th,
            )
            .h(th.sz(36.0))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |app, _, _, cx| {
                app.review.browse.popover = (!filter_open).then_some(CardsPopover::Filter);
                cx.notify();
            })),
        )
        .when(filter_open, |d| {
            d.child(deferred(filter_popover(app, compact, th, window, cx)).with_priority(2))
        });

    let sort = f.sort;
    let sort_open = app.review.browse.popover == Some(CardsPopover::Sort);
    let sort_btn = div()
        .relative()
        .child(
            button(
                "cards-sort-btn",
                sort.name(),
                Some(Icon::Sort),
                if sort_open {
                    ButtonVariant::Secondary
                } else {
                    ButtonVariant::Ghost
                },
                false,
                th,
            )
            .h(th.sz(36.0))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |app, _, _, cx| {
                app.review.browse.popover = (!sort_open).then_some(CardsPopover::Sort);
                cx.notify();
            })),
        )
        .when(sort_open, |d| {
            let mut m = popover_surface(th)
                .id("cards-sort-menu")
                .absolute()
                .top(th.sz(42.0))
                .right(px(0.0))
                .w(th.sz(210.0))
                .occlude()
                .on_mouse_down_out(cx.listener(|app, _, _, cx| {
                    app.review.browse.popover = None;
                    cx.notify();
                }));
            for (i, s) in Sort::MENU.into_iter().enumerate() {
                m = m.child(
                    menu_row_trailing(
                        ("cards-sort-opt", i),
                        s.name(),
                        None,
                        (sort == s).then_some(Icon::Confirm),
                        th,
                    )
                    .on_click(cx.listener(move |app, _, _, cx| app.set_cards_sort(s, cx))),
                );
            }
            d.child(deferred(m).with_priority(2))
        });

    div()
        .w_full()
        .flex_none()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(10.0))
        .child(header_tabs(app, th, cx))
        .child(div().flex_1())
        .child(search_box)
        .child(sort_btn)
        .child(filter_btn)
        .child(new_card_button(th, cx))
}

fn active_chips(app: &YeduApp, th: &YeduTheme, cx: &mut Context<YeduApp>) -> Option<Div> {
    type ChipAction = Box<dyn Fn(&mut YeduApp, &mut Context<YeduApp>)>;
    let f = &app.review.browse.filter;
    let mut chips: Vec<gpui::AnyElement> = vec![];
    let chip =
        |id: &'static str, glyph: Option<(Icon, Hsla)>, label: String, on_remove: ChipAction| {
            div()
                .id(id)
                .flex()
                .items_center()
                .gap(px(6.0))
                .px(px(10.0))
                .py(px(4.0))
                .rounded_full()
                .bg(with_alpha(th.mauve, if th.dark { 0.16 } else { 0.12 }))
                .border_1()
                .border_color(with_alpha(th.mauve, 0.35))
                .text_size(rems(12.5 / 16.0))
                .text_color(th.text)
                .cursor(CursorStyle::PointingHand)
                .children(glyph.map(|(g, c)| icon(g, 13.0, false, c)))
                .child(label)
                .child(icon(Icon::Close, 12.0, false, th.muted))
                .on_click(cx.listener(move |app, _, _, cx| on_remove(app, cx)))
                .into_any_element()
        };

    if let Some(flag) = f.flag {
        let color = flag_color(flag, th).unwrap_or(th.mauve_ink);
        chips.push(chip(
            "chip-flag",
            Some((Icon::Flag, color)),
            format!(
                "Flag: {}",
                FLAGS.get(usize::from(flag)).copied().unwrap_or("")
            ),
            Box::new(|app, cx| {
                app.review.browse.filter.flag = None;
                app.refresh_cards(cx);
            }),
        ));
    }
    if let Some(tag) = &f.tag {
        chips.push(chip(
            "chip-tag",
            Some((Icon::Tags, th.mauve_ink)),
            format!("Tag: {tag}"),
            Box::new(|app, cx| {
                app.review.browse.filter.tag = None;
                app.refresh_cards(cx);
            }),
        ));
    }
    if let Some(lang) = f.lang {
        chips.push(chip(
            "chip-lang",
            Some((Icon::Languages, th.mauve_ink)),
            lang.spec().name.to_owned(),
            Box::new(|app, cx| {
                app.review.browse.filter.lang = None;
                app.refresh_cards(cx);
            }),
        ));
    }
    if let Some(kind_id) = f.kind {
        let name = app
            .review
            .browse
            .offered
            .kinds
            .iter()
            .find(|k| k.0 == kind_id)
            .map(|k| k.1.clone())
            .unwrap_or_else(|| "Note type".to_owned());
        chips.push(chip(
            "chip-kind",
            Some((Icon::CardType, th.mauve_ink)),
            name,
            Box::new(|app, cx| {
                app.review.browse.filter.kind = None;
                app.refresh_cards(cx);
            }),
        ));
    }
    if let Some(book) = &f.book {
        let title = app.book_title_for(book);
        chips.push(chip(
            "chip-book",
            Some((Icon::Reader, th.mauve_ink)),
            title,
            Box::new(|app, cx| {
                app.review.browse.filter.book = None;
                app.refresh_cards(cx);
            }),
        ));
    }
    if chips.is_empty() {
        return None;
    }
    let mut row = div()
        .flex_none()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(8.0));
    for c in chips {
        row = row.child(c);
    }
    row = row.child(
        compact_button(
            "cards-clear-filters",
            "Clear all",
            None,
            None,
            false,
            false,
            th,
        )
        .on_click(cx.listener(|app, _, _, cx| app.clear_cards_filters(cx))),
    );
    Some(row)
}

fn filter_popover(
    app: &YeduApp,
    include_deck_state: bool,
    th: &YeduTheme,
    window: &Window,
    cx: &mut Context<YeduApp>,
) -> Stateful<Div> {
    let o = &app.review.browse.offered;
    let f = &app.review.browse.filter;
    let pop_max_h = (460.0 * th.ui_scale)
        .min((f32::from(window.viewport_size().height) - 160.0 * th.ui_scale).max(180.0));
    let mut box_ = popover_surface(th)
        .id("cards-filter-popover")
        .absolute()
        .top(th.sz(42.0))
        .right(px(0.0))
        .w(th.sz(300.0))
        .max_h(px(pop_max_h))
        .overflow_y_scroll()
        .p(px(10.0))
        .flex()
        .flex_col()
        .gap(px(10.0))
        .occlude()
        .on_mouse_down_out(cx.listener(|app, _, _, cx| {
            app.review.browse.popover = None;
            cx.notify();
        }));

    if include_deck_state {
        box_ = box_.child(kicker("STATE", th.muted));
        let mut states = div().flex().flex_wrap().gap(px(6.0));
        for s in State::ALL {
            let on = f.state == Some(s);
            let n = app.review.browse.found.states[s as usize];
            states = states.child(
                compact_button(
                    ("flt-state", s as usize),
                    format!("{} ({})", s.name(), fmt_int(u64::from(n))),
                    None,
                    None,
                    on,
                    false,
                    th,
                )
                .on_click(cx.listener(move |app, _, _, cx| app.toggle_cards_state(s, cx))),
            );
        }
        box_ = box_.child(states);
    }

    // Flags with Icon::Flag
    box_ = box_.child(kicker("FLAG", th.muted));
    let mut flags = div().flex().flex_wrap().gap(px(6.0));
    for n in 1..=7u8 {
        let on = f.flag == Some(n);
        let color = flag_color(n, th).unwrap_or(th.muted);
        let btn = div()
            .id(("flt-flag", usize::from(n)))
            .size(th.sz(28.0))
            .rounded(px(7.0))
            .flex()
            .items_center()
            .justify_center()
            .cursor(CursorStyle::PointingHand)
            .when(on, |d| {
                d.bg(with_alpha(color, 0.22)).border_1().border_color(color)
            })
            .when(!on, |d| d.hover(|s| s.bg(th.hover_fill)))
            .tooltip(tip(FLAGS[usize::from(n)], th.dark))
            .child(icon(Icon::Flag, 15.0, on, color))
            .on_click(cx.listener(move |app, _, _, cx| {
                app.review.browse.filter.flag = if on { None } else { Some(n) };
                app.review.browse.popover = None;
                app.refresh_cards(cx);
            }));
        flags = flags.child(btn);
    }
    box_ = box_.child(flags);

    if !o.langs.is_empty() {
        box_ = box_.child(kicker("LANGUAGE", th.muted));
        let mut langs = div().flex().flex_wrap().gap(px(6.0));
        for (i, &lang) in o.langs.iter().enumerate() {
            let on = f.lang == Some(lang);
            langs = langs.child(
                compact_button(("flt-lang", i), lang.spec().name, None, None, on, false, th)
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.review.browse.filter.lang = if on { None } else { Some(lang) };
                        app.review.browse.popover = None;
                        app.refresh_cards(cx);
                    })),
            );
        }
        box_ = box_.child(langs);
    }

    if !o.tags.is_empty() {
        box_ = box_.child(kicker("TAGS", th.muted));
        let mut list = div().flex().flex_col().gap(px(2.0));
        for (i, (tag, n)) in o.tags.iter().take(40).enumerate() {
            let on = f.tag.as_deref() == Some(tag.as_str());
            let t = tag.clone();
            list = list.child(
                menu_row_trailing(
                    ("flt-tag", i),
                    format!("{tag} ({n})"),
                    Some(Icon::Tags),
                    on.then_some(Icon::Confirm),
                    th,
                )
                .on_click(cx.listener(move |app, _, _, cx| {
                    app.review.browse.filter.tag = if on { None } else { Some(t.clone()) };
                    app.review.browse.popover = None;
                    app.refresh_cards(cx);
                })),
            );
        }
        box_ = box_.child(list);
    }

    if !o.kinds.is_empty() {
        box_ = box_.child(kicker("CARD TYPE", th.muted));
        let mut list = div().flex().flex_col().gap(px(2.0));
        for (i, (kid, name)) in o.kinds.iter().enumerate() {
            let kid = *kid;
            let on = f.kind == Some(kid);
            list = list.child(
                menu_row_trailing(
                    ("flt-kind", i),
                    name.clone(),
                    Some(Icon::CardType),
                    on.then_some(Icon::Confirm),
                    th,
                )
                .on_click(cx.listener(move |app, _, _, cx| {
                    app.review.browse.filter.kind = if on { None } else { Some(kid) };
                    app.review.browse.popover = None;
                    app.refresh_cards(cx);
                })),
            );
        }
        box_ = box_.child(list);
    }

    if !o.books.is_empty() {
        box_ = box_.child(kicker("BOOK", th.muted));
        let mut list = div().flex().flex_col().gap(px(2.0));
        for (i, (book_id, n)) in o.books.iter().enumerate() {
            let on = f.book.as_deref() == Some(book_id.as_str());
            let bid = book_id.clone();
            let title = app.book_title_for(book_id);
            list = list.child(
                menu_row_trailing(
                    ("flt-book", i),
                    format!("{title} ({n})"),
                    Some(Icon::Reader),
                    on.then_some(Icon::Confirm),
                    th,
                )
                .on_click(cx.listener(move |app, _, _, cx| {
                    app.review.browse.filter.book = if on { None } else { Some(bid.clone()) };
                    app.review.browse.popover = None;
                    app.refresh_cards(cx);
                })),
            );
        }
        box_ = box_.child(list);
    }

    if f.is_set() {
        box_ = box_.child(divider_h(th)).child(
            button(
                "flt-reset",
                "Clear all filters",
                None,
                ButtonVariant::Secondary,
                false,
                th,
            )
            .w_full()
            .on_click(cx.listener(|app, _, _, cx| app.clear_cards_filters(cx))),
        );
    }

    box_
}

fn sidebar(app: &YeduApp, th: &YeduTheme, cx: &mut Context<YeduApp>) -> Stateful<Div> {
    let b = &app.review.browse;
    let active_bg = with_alpha(th.mauve, if th.dark { 0.16 } else { 0.12 });
    let active_border = with_alpha(th.mauve, 0.35);

    let item = |id: SharedString, label: String, count: Option<u32>, active: bool, indent: f32| {
        div()
            .id(id)
            .w_full()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .pl(px(10.0 + indent))
            .pr(px(10.0))
            .py(px(7.0))
            .rounded(px(8.0))
            .cursor(CursorStyle::PointingHand)
            .text_size(rems(13.5 / 16.0))
            .when(active, |d| {
                d.bg(active_bg)
                    .border_1()
                    .border_color(active_border)
                    .text_color(th.text)
                    .font_weight(FontWeight::SEMIBOLD)
            })
            .when(!active, |d| {
                d.text_color(th.subtext1)
                    .hover(|s| s.bg(th.hover_fill).text_color(th.text))
            })
            .child(div().flex_1().min_w_0().truncate().child(label))
            .children(count.map(|c| {
                div()
                    .flex_none()
                    .text_size(rems(12.0 / 16.0))
                    .text_color(if active { th.mauve_ink } else { th.muted })
                    .child(fmt_int(u64::from(c)))
            }))
    };

    let mut decks_col = div().flex().flex_col().gap(px(2.0)).child(
        item(
            "cards-deck-all".into(),
            "All decks".into(),
            Some(b.found.all_decks),
            b.filter.deck.is_none(),
            0.0,
        )
        .on_click(cx.listener(|app, _, _, cx| app.set_cards_deck(None, cx))),
    );
    if let Some(summary) = &app.review.summary {
        for r in &summary.decks {
            let id = r.id;
            let count = b.found.decks.get(&id).copied().unwrap_or(0);
            decks_col = decks_col.child(
                item(
                    SharedString::from(format!("cards-deck-{id}")),
                    r.name.clone(),
                    Some(count),
                    b.filter.deck == Some(id),
                    12.0 * r.depth.min(5) as f32,
                )
                .on_click(cx.listener(move |app, _, _, cx| app.set_cards_deck(Some(id), cx))),
            );
        }
    }

    let mut states_col = div().flex().flex_col().gap(px(2.0));
    for s in State::ALL {
        let count = b.found.states[s as usize];
        states_col = states_col.child(
            item(
                SharedString::from(format!("cards-state-{}", s as usize)),
                s.name().into(),
                Some(count),
                b.filter.state == Some(s),
                0.0,
            )
            .on_click(cx.listener(move |app, _, _, cx| app.toggle_cards_state(s, cx))),
        );
    }

    div()
        .id("cards-sidebar")
        .flex_none()
        .w(th.sz(210.0))
        .h_full()
        .overflow_y_scroll()
        .pr(px(4.0))
        .flex()
        .flex_col()
        .gap(px(16.0))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(kicker("DECKS", th.muted).px(px(10.0)))
                .child(decks_col),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(kicker("STATE", th.muted).px(px(10.0)))
                .child(states_col),
        )
}

fn center_table(
    app: &mut YeduApp,
    compact: bool,
    th: &YeduTheme,
    window: &Window,
    cx: &mut Context<YeduApp>,
) -> Div {
    let total = app.review.browse.found.cards.len();
    let selected_n = app.review.browse.selected.len();
    let all_selected = total > 0 && selected_n == total;
    let sort = app.review.browse.filter.sort;
    let word_w = if compact { 150.0 } else { 210.0 };

    let col_head = |id: &'static str, label: &'static str, to: Sort| {
        let active = sort == to;
        div()
            .id(id)
            .cursor(CursorStyle::PointingHand)
            .text_size(rems(12.5 / 16.0))
            .font_weight(if active {
                FontWeight::SEMIBOLD
            } else {
                FontWeight::MEDIUM
            })
            .text_color(if active { th.mauve_ink } else { th.muted })
            .hover(|s| s.text_color(th.text))
            .child(label)
            .on_click(cx.listener(move |app, _, _, cx| app.set_cards_sort(to, cx)))
    };

    let header_row =
        div()
            .flex_none()
            .w_full()
            .px(px(14.0))
            .py(px(9.0))
            .border_b_1()
            .border_color(th.hairline)
            .flex()
            .items_center()
            .gap(px(12.0))
            .child(
                div()
                    .id("cards-select-all")
                    .cursor(CursorStyle::PointingHand)
                    .tooltip(tip(
                        if all_selected {
                            "Clear selection"
                        } else {
                            "Select all shown"
                        },
                        th.dark,
                    ))
                    .child(tick(all_selected, th))
                    .on_click(cx.listener(|app, _, _, cx| app.toggle_select_all_cards(cx))),
            )
            .child(div().w(th.sz(word_w)).flex_none().child(col_head(
                "sort-word",
                "Card",
                Sort::Word,
            )))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(rems(12.5 / 16.0))
                    .text_color(th.muted)
                    .child("Meaning"),
            )
            .child(div().w(th.sz(88.0)).flex_none().child(col_head(
                "sort-state",
                "State",
                Sort::State,
            )))
            .child(
                div()
                    .w(th.sz(78.0))
                    .flex_none()
                    .flex()
                    .justify_end()
                    .child(col_head("sort-next", "Next", Sort::Next)),
            );

    let list_body: gpui::AnyElement = if let Some(why) = app.review.browse.problem.clone() {
        div()
            .flex_1()
            .p(px(24.0))
            .child(placeholder_message(
                Icon::Warning,
                "Could not load cards",
                why,
                None,
                th,
            ))
            .into_any_element()
    } else if total == 0 {
        let filtered = app.review.browse.filter.is_set();
        let clear = filtered.then(|| {
            button(
                "cards-empty-clear",
                "Clear filters",
                None,
                ButtonVariant::Secondary,
                false,
                th,
            )
            .on_click(cx.listener(|app, _, _, cx| app.clear_cards_filters(cx)))
            .into_any_element()
        });
        div()
            .flex_1()
            .p(px(24.0))
            .child(placeholder_message(
                Icon::Find,
                if app.review.browse.loading {
                    "Searching…"
                } else {
                    "No cards match"
                },
                if filtered {
                    "Try a shorter word or remove a filter."
                } else {
                    "Add a card or import a deck to get started."
                },
                clear,
                th,
            ))
            .into_any_element()
    } else {
        let th_copy = *th;
        let scroll = app.review.browse.list_scroll.clone();
        let view = cx.entity().clone();
        uniform_list("cards-virtual-list", total, move |range, _win, cx| {
            let mut missing = vec![];
            let items: Vec<Stateful<Div>> = {
                let app = view.read(cx);
                let b = &app.review.browse;
                range
                    .clone()
                    .map(|idx| {
                        let id = b.found.cards[idx];
                        let row = b.rows.get(&id);
                        if row.is_none() {
                            missing.push(id);
                        }
                        let selected = b.selected.contains(&id);
                        let active = b.look_id == Some(id);
                        card_row((idx, id), row, (selected, active), word_w, &th_copy, &view)
                    })
                    .collect()
            };
            if !missing.is_empty() {
                let view = view.clone();
                cx.defer(move |cx| {
                    view.update(cx, |app, cx| app.fetch_card_rows(missing, cx));
                });
            }
            items
        })
        .flex_1()
        .min_h_0()
        .w_full()
        .track_scroll(scroll)
        .into_any_element()
    };

    let footer = bottom_bar(app, total, selected_n, th, window, cx);

    div()
        .flex_1()
        .min_w_0()
        .h_full()
        .rounded(px(14.0))
        .border_1()
        .border_color(th.card_border)
        .bg(th.card_bg)
        .flex()
        .flex_col()
        .child(header_row)
        .child(list_body)
        .child(footer)
}

fn card_row(
    (idx, id): (usize, i64),
    row: Option<&Row>,
    (selected, active): (bool, bool),
    word_w: f32,
    th: &YeduTheme,
    view: &gpui::Entity<YeduApp>,
) -> Stateful<Div> {
    let active_bg = with_alpha(th.mauve, if th.dark { 0.14 } else { 0.10 });
    let word = row
        .map(|r| {
            if r.brief.word.is_empty() {
                "—"
            } else {
                r.brief.word.as_str()
            }
        })
        .unwrap_or("…")
        .to_owned();
    let reading = row.map(|r| r.brief.reading.clone()).unwrap_or_default();
    let meaning = row.map(|r| r.brief.meaning.clone()).unwrap_or_default();
    let flag = row.map_or(0, |r| r.flag);
    let next = row.map(|r| r.next.clone()).unwrap_or_default();
    let state_pill = row.map(|r| {
        let (tint, ink) = state_colors(r.state, th);
        pill_badge(r.state_name, tint, ink, th.dark)
    });

    let v_check = view.clone();
    let v_click = view.clone();
    div()
        .id(("card-row", idx))
        .w_full()
        .h(th.sz(ROW_H))
        .px(px(14.0))
        .border_b_1()
        .border_color(th.hairline)
        .flex()
        .items_center()
        .gap(px(12.0))
        .cursor(CursorStyle::PointingHand)
        .when(active, |d| d.bg(active_bg))
        .when(!active, |d| d.hover(|s| s.bg(th.hover_fill)))
        .on_click(move |_, _, cx| {
            v_click.update(cx, |app, cx| app.select_look_card(id, cx));
        })
        .child(
            div()
                .id(("card-tick", idx))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(move |ev, _, cx| {
                    cx.stop_propagation();
                    let shift = ev.modifiers().shift;
                    v_check.update(cx, |app, cx| app.toggle_card_selected(idx, id, shift, cx));
                })
                .child(tick(selected, th)),
        )
        .child(
            div()
                .w(th.sz(word_w))
                .flex_none()
                .min_w_0()
                .overflow_hidden()
                .flex()
                .items_baseline()
                .gap(px(6.0))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_size(rems(14.5 / 16.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(th.text)
                        .child(word),
                )
                .when(!reading.is_empty(), |d| {
                    d.child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(rems(12.0 / 16.0))
                            .text_color(th.muted)
                            .child(reading),
                    )
                })
                .children(flag_color(flag, th).map(|color| icon(Icon::Flag, 13.0, true, color))),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(rems(13.5 / 16.0))
                .text_color(th.subtext1)
                .child(meaning),
        )
        .child(
            div()
                .w(th.sz(88.0))
                .flex_none()
                .flex()
                .items_center()
                .children(state_pill),
        )
        .child(
            div()
                .w(th.sz(78.0))
                .flex_none()
                .overflow_hidden()
                .truncate()
                .text_right()
                .text_size(rems(12.5 / 16.0))
                .text_color(th.muted)
                .child(next),
        )
}

fn bottom_bar(
    app: &YeduApp,
    total: usize,
    selected_n: usize,
    th: &YeduTheme,
    window: &Window,
    cx: &mut Context<YeduApp>,
) -> Div {
    let mut summary_text = many(total as u32, "card");
    if selected_n > 0 {
        summary_text += &format!(" · {} selected", fmt_int(selected_n as u64));
    }

    let mut bar = div()
        .flex_none()
        .w_full()
        .px(px(14.0))
        .py(px(9.0))
        .border_t_1()
        .border_color(th.hairline)
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(8.0))
        .child(part_small(summary_text, th));

    if selected_n == 0 {
        bar = bar.child(div().flex_1());
        if total > 0 && app.review.browse.filter.is_set() {
            let cards = app.review.browse.found.cards.clone();
            bar = bar.child(
                compact_button(
                    "cards-study-shown",
                    format!("Study these ({})", fmt_int(total as u64)),
                    Some(Icon::Play),
                    None,
                    false,
                    false,
                    th,
                )
                .on_click(cx.listener(move |app, _, _, cx| {
                    app.study(What::Cards(cards.clone()), cx);
                })),
            );
        }
        return bar;
    }

    let sel_ids = |app: &YeduApp| -> Vec<i64> {
        app.review
            .browse
            .found
            .cards
            .iter()
            .copied()
            .filter(|id| app.review.browse.selected.contains(id))
            .collect()
    };
    let pop = app.review.browse.popover;

    // Move
    let move_open = pop == Some(CardsPopover::Move);
    let move_btn = div()
        .relative()
        .child(
            compact_button(
                "bulk-move",
                "Move",
                Some(Icon::Move),
                None,
                move_open,
                false,
                th,
            )
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |app, _, _, cx| {
                app.review.browse.popover = (!move_open).then_some(CardsPopover::Move);
                cx.notify();
            })),
        )
        .when(move_open, |d| {
            let mut m = popover_surface(th)
                .id("bulk-move-menu")
                .absolute()
                .bottom(th.sz(34.0))
                .left(px(0.0))
                .w(th.sz(230.0))
                .max_h(th.sz(280.0))
                .overflow_y_scroll()
                .occlude()
                .on_mouse_down_out(cx.listener(|app, _, _, cx| {
                    app.review.browse.popover = None;
                    cx.notify();
                }));
            if let Some(summary) = &app.review.summary {
                for (i, r) in summary.decks.iter().enumerate() {
                    let did = r.id;
                    m = m.child(
                        menu_row(("bulk-move-deck", i), r.name.clone(), None, None, th)
                            .pl(px(10.0 + 12.0 * r.depth.min(5) as f32))
                            .on_click(cx.listener(move |app, _, _, cx| {
                                let ids = sel_ids(app);
                                app.apply_cards_change(ids, Change::Move(did), cx);
                            })),
                    );
                }
            }
            d.child(deferred(m).with_priority(2))
        });

    // Tags
    let tag_open = pop == Some(CardsPopover::Tag);
    let tag_btn = div()
        .relative()
        .child(
            compact_button(
                "bulk-tag",
                "Tags",
                Some(Icon::Tags),
                None,
                tag_open,
                false,
                th,
            )
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |app, _, window, cx| {
                if tag_open {
                    app.review.browse.popover = None;
                    cx.notify();
                } else {
                    app.open_bulk_tag_input(window, cx);
                }
            })),
        )
        .when(tag_open, |d| {
            let mut m = popover_surface(th)
                .id("bulk-tag-menu")
                .absolute()
                .bottom(th.sz(34.0))
                .left(px(0.0))
                .w(th.sz(260.0))
                .p(px(10.0))
                .flex()
                .flex_col()
                .gap(px(8.0))
                .occlude()
                .on_mouse_down_out(cx.listener(|app, _, _, cx| {
                    app.review.browse.popover = None;
                    cx.notify();
                }))
                .child(kicker("ADD TAGS", th.muted));
            if let Some(input) = &app.review.browse.tag_input {
                m = m.child(app.field(input, window, cx));
            }
            m = m.child(part_small("Enter adds tags to selected cards", th));
            if !app.review.browse.offered.tags.is_empty() {
                m = m.child(divider_h(th)).child(kicker("REMOVE TAG", th.muted));
                let mut rem = div()
                    .id("bulk-rem-tags-scroll")
                    .max_h(th.sz(140.0))
                    .overflow_y_scroll()
                    .flex()
                    .flex_col();
                for (i, (tag, _)) in app.review.browse.offered.tags.iter().take(20).enumerate() {
                    let t = tag.clone();
                    rem = rem.child(
                        menu_row(
                            ("bulk-rem-tag", i),
                            tag.clone(),
                            Some(Icon::Remove),
                            None,
                            th,
                        )
                        .on_click(cx.listener(move |app, _, _, cx| {
                            let ids = sel_ids(app);
                            app.apply_cards_change(ids, Change::RemoveTag(t.clone()), cx);
                        })),
                    );
                }
                m = m.child(rem);
            }
            d.child(deferred(m).with_priority(2))
        });

    // Flag (using Icon::Flag)
    let flag_open = pop == Some(CardsPopover::Flag);
    let flag_btn = div()
        .relative()
        .child(
            compact_button(
                "bulk-flag",
                "Flag",
                Some(Icon::Flag),
                None,
                flag_open,
                false,
                th,
            )
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |app, _, _, cx| {
                app.review.browse.popover = (!flag_open).then_some(CardsPopover::Flag);
                cx.notify();
            })),
        )
        .when(flag_open, |d| {
            let mut m = popover_surface(th)
                .id("bulk-flag-menu")
                .absolute()
                .bottom(th.sz(34.0))
                .left(px(0.0))
                .w(th.sz(180.0))
                .occlude()
                .on_mouse_down_out(cx.listener(|app, _, _, cx| {
                    app.review.browse.popover = None;
                    cx.notify();
                }));
            for n in 0..=7u8 {
                let color = flag_color(n, th).unwrap_or(th.muted);
                m = m.child(
                    div()
                        .id(("bulk-flag-opt", usize::from(n)))
                        .w_full()
                        .px(px(10.0))
                        .py(px(6.0))
                        .rounded(px(6.0))
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .cursor(CursorStyle::PointingHand)
                        .hover(|s| s.bg(th.hover_fill))
                        .child(icon(Icon::Flag, 14.0, n > 0, color))
                        .child(
                            div()
                                .text_size(rems(13.0 / 16.0))
                                .child(FLAGS[usize::from(n)]),
                        )
                        .on_click(cx.listener(move |app, _, _, cx| {
                            let ids = sel_ids(app);
                            app.apply_cards_change(ids, Change::Flag(n), cx);
                        })),
                );
            }
            d.child(deferred(m).with_priority(2))
        });

    // Card type (batch conversion)
    let kind_open = pop == Some(CardsPopover::Kind);
    let kind_btn = div()
        .relative()
        .child(
            compact_button(
                "bulk-kind",
                "Card type",
                Some(Icon::CardType),
                None,
                kind_open,
                false,
                th,
            )
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |app, _, _, cx| {
                app.review.browse.popover = (!kind_open).then_some(CardsPopover::Kind);
                cx.notify();
            })),
        )
        .when(kind_open, |d| {
            let mut m = popover_surface(th)
                .id("bulk-kind-menu")
                .absolute()
                .bottom(th.sz(34.0))
                .left(px(0.0))
                .w(th.sz(210.0))
                .occlude()
                .on_mouse_down_out(cx.listener(|app, _, _, cx| {
                    app.review.browse.popover = None;
                    cx.notify();
                }))
                .child(
                    div()
                        .px(px(10.0))
                        .py(px(4.0))
                        .child(kicker("CHANGE CARD TYPE", th.muted)),
                );
            for (i, own) in TEXT_KINDS.into_iter().enumerate() {
                m = m.child(
                    menu_row(
                        ("bulk-kind-opt", i),
                        own.label(),
                        Some(match own {
                            Own::Word => Icon::Words,
                            Own::Write => Icon::Draw,
                            Own::Sides => Icon::CardType,
                            Own::Gaps => Icon::MakeCloze,
                            Own::Picture => Icon::Picture,
                        }),
                        None,
                        th,
                    )
                    .on_click(cx.listener(move |app, _, _, cx| {
                        let ids = sel_ids(app);
                        app.apply_cards_change(ids, Change::Kind(own), cx);
                    })),
                );
            }
            d.child(deferred(m).with_priority(2))
        });

    // Determine whether selected cards are paused: if filtered to State::Paused
    // all selected cards are paused; otherwise inspect loaded rows (ignoring
    // unloaded virtual-list rows rather than treating them as unpaused).
    let all_paused = app.review.browse.filter.state == Some(State::Paused) || {
        let mut seen_any = false;
        let mut paused_ok = true;
        for id in &app.review.browse.selected {
            if let Some(row) = app.review.browse.rows.get(id) {
                seen_any = true;
                if row.state != State::Paused {
                    paused_ok = false;
                    break;
                }
            }
        }
        seen_any && paused_ok
    };
    let pause_btn = compact_button(
        "bulk-pause",
        if all_paused { "Resume" } else { "Pause" },
        Some(if all_paused { Icon::Play } else { Icon::Pause }),
        None,
        false,
        false,
        th,
    )
    .on_click(cx.listener(move |app, _, _, cx| {
        let ids = sel_ids(app);
        app.apply_cards_change(ids, Change::Pause(!all_paused), cx);
    }));

    // Start over (Icon::ResetCard!)
    let reset_sure = pop == Some(CardsPopover::ConfirmReset);
    let reset_btn = compact_button(
        "bulk-reset",
        if reset_sure {
            "Confirm start over"
        } else {
            "Start over"
        },
        Some(Icon::ResetCard),
        None,
        reset_sure,
        false,
        th,
    )
    .on_click(cx.listener(move |app, _, _, cx| {
        if reset_sure {
            let ids = sel_ids(app);
            app.apply_cards_change(ids, Change::StartOver, cx);
        } else {
            app.review.browse.popover = Some(CardsPopover::ConfirmReset);
            cx.notify();
        }
    }));

    let export_btn = compact_button(
        "bulk-export",
        "Export",
        Some(Icon::Export),
        None,
        false,
        false,
        th,
    )
    .on_click(cx.listener(move |app, _, _, cx| {
        let ids = sel_ids(app);
        app.export_selected_cards(ids, cx);
    }));

    let study_btn = compact_button(
        "bulk-study",
        "Study",
        Some(Icon::Play),
        None,
        false,
        false,
        th,
    )
    .on_click(cx.listener(move |app, _, _, cx| {
        let ids = sel_ids(app);
        app.study(What::Cards(ids), cx);
    }));

    let del_sure = pop == Some(CardsPopover::ConfirmDelete);
    let delete_btn = two_step_danger_button(
        "bulk-delete",
        "Delete",
        "Delete selected?",
        Some(Icon::Delete),
        del_sure,
        th,
    )
    .on_click(cx.listener(move |app, _, _, cx| {
        if del_sure {
            let ids = sel_ids(app);
            app.review.browse.clear_selection();
            app.apply_cards_change(ids, Change::Delete, cx);
        } else {
            app.review.browse.popover = Some(CardsPopover::ConfirmDelete);
            cx.notify();
        }
    }));

    bar.child(div().flex_1())
        .child(move_btn)
        .child(tag_btn)
        .child(flag_btn)
        .child(kind_btn)
        .child(pause_btn)
        .child(reset_btn)
        .child(export_btn)
        .child(study_btn)
        .child(delete_btn)
        .child(
            icon_button("bulk-clear", Icon::Close, false, None, th)
                .tooltip(tip("Clear selection", th.dark))
                .on_click(cx.listener(|app, _, _, cx| {
                    app.review.browse.clear_selection();
                    cx.notify();
                })),
        )
}

fn preview_panel(app: &YeduApp, th: &YeduTheme, cx: &mut Context<YeduApp>) -> Div {
    let shell = div()
        .flex_none()
        .w(th.sz(330.0))
        .h_full()
        .rounded(px(14.0))
        .border_1()
        .border_color(th.card_border)
        .bg(th.card_bg)
        .flex()
        .flex_col();

    let Some(look) = app.review.browse.look.as_ref() else {
        return shell
            .items_center()
            .justify_center()
            .p(px(24.0))
            .child(part_small("Select a card to inspect it.", th));
    };

    let card_id = look.card.id;
    let note_id = look.card.note;
    let paused = look.card.paused;
    let kind_id = look.kind;
    let menu_open = matches!(
        app.review.browse.popover,
        Some(
            CardsPopover::CardMenu
                | CardsPopover::LookKind
                | CardsPopover::ConfirmLookDelete
                | CardsPopover::ConfirmLookReset
        )
    );

    let head = div()
        .flex_none()
        .px(px(18.0))
        .pt(px(14.0))
        .pb(px(10.0))
        .border_b_1()
        .border_color(th.hairline)
        .flex()
        .items_center()
        .gap(px(6.0))
        .child(kicker("CARD", th.muted))
        .children(flag_color(look.card.flag, th).map(|c| icon(Icon::Flag, 13.0, true, c)))
        .child(div().flex_1())
        .child(
            icon_button("look-edit", Icon::Edit, false, None, th)
                .tooltip(tip("Edit card", th.dark))
                .on_click(cx.listener(move |app, _, _, cx| app.edit_card(note_id, cx))),
        )
        .child(
            div()
                .relative()
                .child(
                    icon_button("look-more", Icon::More, menu_open, None, th)
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(move |app, _, _, cx| {
                            app.review.browse.popover =
                                (!menu_open).then_some(CardsPopover::CardMenu);
                            cx.notify();
                        })),
                )
                .when(menu_open, |d| {
                    d.child(
                        deferred(look_menu(app, card_id, note_id, paused, kind_id, th, cx))
                            .with_priority(2),
                    )
                }),
        );

    let meta = look_meta(app, look, th, cx);
    let body = div()
        .id("cards-preview-scroll")
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .p(px(18.0))
        .flex()
        .flex_col()
        .gap(px(16.0))
        .children(app.review.browse.look_card.clone())
        .child(divider_h(th))
        .child(meta);

    shell.child(head).child(body)
}

fn look_menu(
    app: &YeduApp,
    card_id: i64,
    note_id: i64,
    paused: bool,
    kind_id: Option<i64>,
    th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> Stateful<Div> {
    let pop = app.review.browse.popover;
    let reset_sure = pop == Some(CardsPopover::ConfirmLookReset);
    let del_sure = pop == Some(CardsPopover::ConfirmLookDelete);

    let mut m = popover_surface(th)
        .id("look-card-menu")
        .absolute()
        .top(th.sz(36.0))
        .right(px(0.0))
        .w(th.sz(220.0))
        .occlude()
        .on_mouse_down_out(cx.listener(|app, _, _, cx| {
            app.review.browse.popover = None;
            cx.notify();
        }));
    if pop == Some(CardsPopover::LookKind) {
        m = m.child(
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
                        .id("look-kind-back")
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .cursor(CursorStyle::PointingHand)
                        .text_size(rems(12.0 / 16.0))
                        .text_color(th.mauve_ink)
                        .child(icon(Icon::Back, 12.0, false, th.mauve_ink))
                        .child("Back")
                        .on_click(cx.listener(|app, _, _, cx| {
                            app.review.browse.popover = Some(CardsPopover::CardMenu);
                            cx.notify();
                        })),
                ),
        );
        let cur_own = kind_id.and_then(Own::of);
        for (i, own) in TEXT_KINDS.into_iter().enumerate() {
            let is_cur = cur_own == Some(own);
            m = m.child(
                menu_row_trailing(
                    ("look-kind-opt", i),
                    own.label(),
                    Some(match own {
                        Own::Word => Icon::Words,
                        Own::Write => Icon::Draw,
                        Own::Sides => Icon::CardType,
                        Own::Gaps => Icon::MakeCloze,
                        Own::Picture => Icon::Picture,
                    }),
                    is_cur.then_some(Icon::Confirm),
                    th,
                )
                .on_click(cx.listener(move |app, _, _, cx| {
                    app.apply_cards_change(vec![card_id], Change::Kind(own), cx);
                })),
            );
        }
        return m;
    }
    m = m
        .child(
            menu_row_trailing(
                "look-change-kind",
                "Change card type…",
                Some(Icon::CardType),
                Some(Icon::Next),
                th,
            )
            .on_click(cx.listener(|app, _, _, cx| {
                cx.stop_propagation();
                app.review.browse.popover = Some(CardsPopover::LookKind);
                cx.notify();
            })),
        )
        .child(
            menu_row(
                "look-pause",
                if paused { "Resume" } else { "Pause" },
                Some(if paused { Icon::Play } else { Icon::Pause }),
                None,
                th,
            )
            .on_click(cx.listener(move |app, _, _, cx| {
                app.apply_cards_change(vec![card_id], Change::Pause(!paused), cx);
            })),
        )
        .child(
            menu_row(
                "look-reset",
                if reset_sure {
                    "Confirm start over"
                } else {
                    "Start over"
                },
                Some(Icon::ResetCard),
                None,
                th,
            )
            .on_click(cx.listener(move |app, _, _, cx| {
                if reset_sure {
                    app.apply_cards_change(vec![card_id], Change::StartOver, cx);
                } else {
                    app.review.browse.popover = Some(CardsPopover::ConfirmLookReset);
                    cx.notify();
                }
            })),
        )
        .child(
            menu_row("look-export", "Export…", Some(Icon::Export), None, th).on_click(cx.listener(
                move |app, _, _, cx| {
                    app.review.browse.popover = None;
                    app.export_selected_cards(vec![card_id], cx);
                },
            )),
        );
    if let Some(kid) = kind_id {
        m = m.child(
            menu_row("look-fields", "Check fields…", Some(Icon::List), None, th).on_click(
                cx.listener(move |app, _, _, cx| {
                    app.review.browse.popover = None;
                    app.bring_cards(crate::review_import::Start::Kind(kid, note_id), cx);
                }),
            ),
        );
    }
    m.child(divider_h(th)).child(
        menu_row(
            "look-delete",
            if del_sure { "Confirm delete" } else { "Delete" },
            Some(Icon::Delete),
            None,
            th,
        )
        .on_click(cx.listener(move |app, _, _, cx| {
            if del_sure {
                app.apply_cards_change(vec![card_id], Change::Delete, cx);
            } else {
                app.review.browse.popover = Some(CardsPopover::ConfirmLookDelete);
                cx.notify();
            }
        })),
    )
}

fn look_meta(app: &YeduApp, look: &Look, th: &YeduTheme, cx: &mut Context<YeduApp>) -> Div {
    let kv = |k: &'static str, v: String| {
        div()
            .w_full()
            .flex()
            .justify_between()
            .gap(px(12.0))
            .text_size(rems(13.0 / 16.0))
            .child(div().text_color(th.subtext1).child(k))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(th.text)
                    .child(v),
            )
    };

    let mut out = div().flex().flex_col().gap(px(8.0));
    if let Some(now) = look.now {
        out = out.child(kv("Chance you know it now", format!("{:.0}%", now * 100.0)));
    }
    out = out
        .child(kv(
            "Reviews · forgotten",
            format!("{} · {}", look.card.reps, look.card.lapses),
        ))
        .child(kv("Added", short_day(look.added)));

    if !look.tags.is_empty() {
        let mut tags = div().pt(px(4.0)).flex().flex_wrap().gap(px(6.0));
        for tag in &look.tags {
            tags = tags.child(pill_badge(tag.clone(), th.surface2, th.subtext1, th.dark));
        }
        out = out.child(tags);
    }

    if let Some(source) = &look.source {
        let title = app.book_title_for(&source.book);
        out = out.child(
            div()
                .id("look-open-book")
                .pt(px(4.0))
                .flex()
                .items_center()
                .gap(px(4.0))
                .cursor(CursorStyle::PointingHand)
                .text_size(rems(13.0 / 16.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(th.mauve_ink)
                .hover(|s| s.underline())
                .child(format!("Open in {title}"))
                .child(icon(Icon::Next, 13.0, false, th.mauve_ink))
                .on_click(cx.listener(|app, _, window, cx| app.open_look_source(window, cx))),
        );
    }

    let _ = framed_rows;
    out
}

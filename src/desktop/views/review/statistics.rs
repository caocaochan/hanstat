//! Review > Statistics: remembered, streak, time, heatmap, coming up,
//! true retention, characters, answers by hour, and prediction fit.
//! Every chart has a table form (`Icon::Table`).

use super::today::{date, header_tabs, many};
use crate::app::YeduApp;
use crate::components::{
    ButtonVariant, button, card, compact_button, icon_button, menu_row_trailing,
    placeholder_message, popover_surface, rich_tip, tip,
};
use crate::icons::Icon;
use crate::review_browse::StatsPopover;
use crate::store::fmt_int;
use crate::theme::{YeduTheme, with_alpha};
use gpui::{
    Context, CursorStyle, Div, FontWeight, Hsla, MouseButton, Stateful, div, prelude::*, px,
    relative, rems,
};
use hanstat_review::browse::State;
use hanstat_review::statistics::{AHEAD, Characters, Kept, Prediction, SPANS, Scope, Statistics};

const CHAR_PREVIEW: usize = 240;

fn fmt_duration(ms: u64) -> String {
    let mins = (ms + 30_000) / 60_000;
    if ms > 0 && mins == 0 {
        return "1 min".into();
    }
    let h = mins / 60;
    let m = mins % 60;
    match (h, m) {
        (0, m) => format!("{m} min"),
        (h, 0) => format!("{h} h"),
        (h, m) => format!("{h} h {m} min"),
    }
}

fn fmt_pct(kept: Kept) -> String {
    kept.part()
        .map_or("—".into(), |p| format!("{:.1}%", p * 100.0))
}

pub fn render(app: &mut YeduApp, width: f32, cx: &mut Context<YeduApp>) -> Div {
    let th = app.theme();
    if app.review.stats.stats.is_none() && !app.review.stats.loading {
        app.refresh_stats(cx);
    }
    let wide = width >= 880.0 * th.ui_scale;

    let mut col = div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(18.0))
        .child(top_bar(app, &th, cx));

    if let Some(why) = app.review.stats.problem.clone() {
        let again = button(
            "stats-retry",
            "Try again",
            Some(Icon::Refresh),
            ButtonVariant::Secondary,
            false,
            &th,
        )
        .on_click(cx.listener(|app, _, _, cx| app.refresh_stats(cx)));
        return col.child(placeholder_message(
            Icon::Warning,
            "Could not load statistics",
            why,
            Some(again.into_any_element()),
            &th,
        ));
    }

    let Some(s) = app.review.stats.stats.clone() else {
        return col.child(
            card(&th)
                .p(px(28.0))
                .text_color(th.muted)
                .child("Reading your review history…"),
        );
    };

    col = col
        .child(summary_tiles(&s, wide, &th))
        .child(activity_card(app, &s, width, &th, cx))
        .child(
            div()
                .w_full()
                .flex()
                .when(!wide, Div::flex_col)
                .gap(px(18.0))
                .child(coming_up_card(app, &s, &th, cx))
                .child(true_retention_card(&s, &th)),
        );

    if let Some(ch) = &s.characters {
        col = col.child(characters_card(app, ch, &th, cx));
    }

    let pred = app.review.stats.prediction.clone();
    col = col.child(
        div()
            .w_full()
            .flex()
            .when(!wide, Div::flex_col)
            .gap(px(18.0))
            .child(hours_card(app, &s, &th, cx))
            .child(prediction_card(app, pred.as_deref(), &th, cx)),
    );

    col
}

fn top_bar(app: &YeduApp, th: &YeduTheme, cx: &mut Context<YeduApp>) -> Div {
    let scope = app.review.stats.scope;
    let pop = app.review.stats.popover;
    let deck_open = pop == Some(StatsPopover::Deck);
    let lang_open = pop == Some(StatsPopover::Lang);

    let deck_name = scope
        .deck
        .map(|id| app.deck_name(id))
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| "All decks".into());
    let lang_name = scope
        .lang
        .map(|l| l.spec().name.to_owned())
        .unwrap_or_else(|| "All languages".into());

    let deck_picker = div()
        .relative()
        .child(
            compact_button(
                "stats-deck",
                deck_name,
                Some(Icon::Decks),
                Some(Icon::Expand),
                deck_open,
                false,
                th,
            )
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |app, _, _, cx| {
                app.review.stats.popover = (!deck_open).then_some(StatsPopover::Deck);
                cx.notify();
            })),
        )
        .when(deck_open, |d| {
            let mut m = popover_surface(th)
                .id("stats-deck-menu")
                .absolute()
                .top(th.sz(34.0))
                .right(px(0.0))
                .w(th.sz(230.0))
                .max_h(th.sz(320.0))
                .overflow_y_scroll()
                .occlude()
                .on_mouse_down_out(cx.listener(|app, _, _, cx| {
                    app.review.stats.popover = None;
                    cx.notify();
                }))
                .child(
                    menu_row_trailing(
                        "stats-deck-all",
                        "All decks",
                        None,
                        scope.deck.is_none().then_some(Icon::Confirm),
                        th,
                    )
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.set_stats_scope(
                            Scope {
                                deck: None,
                                ..scope
                            },
                            cx,
                        );
                    })),
                );
            if let Some(summary) = &app.review.summary {
                for (i, r) in summary.decks.iter().enumerate() {
                    let id = r.id;
                    m = m.child(
                        menu_row_trailing(
                            ("stats-deck-opt", i),
                            r.name.clone(),
                            None,
                            (scope.deck == Some(id)).then_some(Icon::Confirm),
                            th,
                        )
                        .pl(px(10.0 + 12.0 * r.depth.min(5) as f32))
                        .on_click(cx.listener(move |app, _, _, cx| {
                            app.set_stats_scope(
                                Scope {
                                    deck: Some(id),
                                    ..scope
                                },
                                cx,
                            );
                        })),
                    );
                }
            }
            d.child(deferred_popover(m))
        });

    let lang_picker = div()
        .relative()
        .child(
            compact_button(
                "stats-lang",
                lang_name,
                Some(Icon::Languages),
                Some(Icon::Expand),
                lang_open,
                false,
                th,
            )
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |app, _, _, cx| {
                app.review.stats.popover = (!lang_open).then_some(StatsPopover::Lang);
                cx.notify();
            })),
        )
        .when(lang_open, |d| {
            let mut m = popover_surface(th)
                .id("stats-lang-menu")
                .absolute()
                .top(th.sz(34.0))
                .right(px(0.0))
                .w(th.sz(190.0))
                .occlude()
                .on_mouse_down_out(cx.listener(|app, _, _, cx| {
                    app.review.stats.popover = None;
                    cx.notify();
                }))
                .child(
                    menu_row_trailing(
                        "stats-lang-all",
                        "All languages",
                        None,
                        scope.lang.is_none().then_some(Icon::Confirm),
                        th,
                    )
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.set_stats_scope(
                            Scope {
                                lang: None,
                                ..scope
                            },
                            cx,
                        );
                    })),
                );
            for (i, &lang) in app.review.stats.offered_langs.iter().enumerate() {
                m = m.child(
                    menu_row_trailing(
                        ("stats-lang-opt", i),
                        lang.spec().name,
                        None,
                        (scope.lang == Some(lang)).then_some(Icon::Confirm),
                        th,
                    )
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.set_stats_scope(
                            Scope {
                                lang: Some(lang),
                                ..scope
                            },
                            cx,
                        );
                    })),
                );
            }
            d.child(deferred_popover(m))
        });

    div()
        .w_full()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(14.0))
        .child(header_tabs(app, th, cx))
        .child(div().flex_1())
        .child(deck_picker)
        .child(lang_picker)
}

fn deferred_popover(m: Stateful<Div>) -> gpui::Deferred {
    gpui::deferred(m).with_priority(2)
}

fn summary_tiles(s: &Statistics, wide: bool, th: &YeduTheme) -> Div {
    let tile = |label: &'static str, big: String, sub: String| {
        card(th)
            .flex_1()
            .min_w(th.sz(if wide { 180.0 } else { 150.0 }))
            .p(th.sz(18.0))
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(
                div()
                    .text_size(rems(13.0 / 16.0))
                    .text_color(th.subtext1)
                    .child(label),
            )
            .child(
                div()
                    .text_size(rems(26.0 / 16.0))
                    .line_height(rems(32.0 / 16.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(th.text)
                    .child(big),
            )
            .child(
                div()
                    .text_size(rems(12.5 / 16.0))
                    .text_color(th.muted)
                    .child(sub),
            )
    };

    let remembered_big = fmt_pct(s.remembered);
    let remembered_sub = format!("your target: {:.0}%", s.target * 100.0);

    let streak_big = match s.streak {
        0 => "0 days".into(),
        n => many(n, "day"),
    };
    let streak_sub = format!("best: {}", fmt_int(u64::from(s.best)));

    let time_big = fmt_duration(s.week_ms);
    let sec_per_card = if let Some(p) = s.pace {
        format!("{:.1} s per card", f64::from(p) / 1000.0)
    } else if s.week_answers > 0 {
        format!(
            "{:.1} s per card",
            s.week_ms as f64 / f64::from(s.week_answers) / 1000.0
        )
    } else {
        "no answers yet".into()
    };

    let mature_big = fmt_int(u64::from(s.states[State::Mature as usize]));
    let mature_sub = match s.matured.cmp(&0) {
        std::cmp::Ordering::Greater => format!("+{} this month", fmt_int(s.matured as u64)),
        std::cmp::Ordering::Less => {
            format!("−{} this month", fmt_int(s.matured.unsigned_abs() as u64))
        }
        std::cmp::Ordering::Equal => "no change this month".into(),
    };

    div()
        .w_full()
        .flex()
        .flex_wrap()
        .gap(px(14.0))
        .child(tile(
            "Remembered this month",
            remembered_big,
            remembered_sub,
        ))
        .child(tile("Streak", streak_big, streak_sub))
        .child(tile("Time this week", time_big, sec_per_card))
        .child(tile("Mature cards", mature_big, mature_sub))
}

fn table_toggle(
    id: &'static str,
    as_table: bool,
    th: &YeduTheme,
    cx: &mut Context<YeduApp>,
    flip: impl Fn(&mut YeduApp) + 'static,
) -> Stateful<Div> {
    icon_button(id, Icon::Table, as_table, None, th)
        .tooltip(tip(
            if as_table {
                "Show chart"
            } else {
                "Show as table"
            },
            th.dark,
        ))
        .on_click(cx.listener(move |app, _, _, cx| {
            flip(app);
            cx.notify();
        }))
}

fn coming_colors(level: u8, th: &YeduTheme) -> (Hsla, Hsla) {
    let fill = [0.0, 0.16, 0.32, 0.5, 0.72][usize::from(level.min(4))];
    let edge = if level == 0 { 0.22 } else { 0.55 };
    (with_alpha(th.blue, fill), with_alpha(th.blue, edge))
}

fn activity_card(
    app: &YeduApp,
    s: &Statistics,
    width: f32,
    th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> Div {
    let as_table = app.review.stats.tables.activity;
    let toggle = table_toggle("stats-activity-tbl", as_table, th, cx, |app| {
        app.review.stats.tables.activity = !app.review.stats.tables.activity;
    });

    let edge = 20.0 * th.ui_scale;
    let square = |fill: Hsla| div().size(th.sz(11.0)).rounded(px(3.0)).bg(fill);
    let legend = div()
        .flex()
        .items_center()
        .gap(px(5.0))
        .text_size(rems(12.0 / 16.0))
        .text_color(th.muted)
        .child("Less")
        .children((0..5).map(|l| square(th.heatmap_cell(l))))
        .child("More")
        .child(div().w(px(10.0)))
        .child("Coming up")
        .children([1, 3, 4].map(|l| {
            let (fill, edge) = coming_colors(l, th);
            square(fill).border_1().border_color(edge)
        }));

    let head = div()
        .w_full()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(10.0))
        .child(
            div()
                .text_size(rems(1.0))
                .font_weight(FontWeight::SEMIBOLD)
                .child("Activity"),
        )
        .child(
            div()
                .text_size(rems(12.5 / 16.0))
                .text_color(th.muted)
                .child("Select a day to see its cards"),
        )
        .child(div().flex_1())
        .when(!as_table, |d| d.child(legend))
        .child(toggle);

    let body: gpui::AnyElement = if as_table {
        let mut rows_div = div()
            .id("stats-activity-table")
            .max_h(th.sz(220.0))
            .overflow_y_scroll()
            .flex()
            .flex_col();
        rows_div = rows_div.child(table_header(&["Day", "Type", "Cards"], th));
        let active_days: Vec<_> = s
            .calendar
            .iter()
            .filter(|d| d.count > 0)
            .rev()
            .take(60)
            .collect();
        if active_days.is_empty() {
            rows_div = rows_div.child(
                div()
                    .py(px(12.0))
                    .text_size(rems(13.0 / 16.0))
                    .text_color(th.muted)
                    .child("No activity in this range yet."),
            );
        } else {
            for d in active_days {
                let kind = if d.day > s.day {
                    "Coming up"
                } else {
                    "Studied"
                };
                let day = d.day;
                rows_div = rows_div.child(
                    table_row(&[date(d.day), kind.into(), fmt_int(u64::from(d.count))], th)
                        .id(("stats-act-row", day as usize))
                        .cursor(CursorStyle::PointingHand)
                        .hover(|st| st.bg(th.hover_fill))
                        .on_click(cx.listener(move |app, _, _, cx| app.open_review_day(day, cx))),
                );
            }
        }
        rows_div.into_any_element()
    } else {
        let ws = hanstat::reading_stats::with(|st| st.settings.week_start_day.min(6)) as usize;
        let lead = s
            .calendar
            .first()
            .map(|d| {
                (hanstat::reading_stats::weekday(d.day) as i32 - ws as i32).rem_euclid(7) as usize
            })
            .unwrap_or(0);
        let mut padded: Vec<Option<&_>> = vec![None; lead];
        padded.extend(s.calendar.iter().map(Some));
        let (side, gap) = (13.0 * th.ui_scale, 3.0 * th.ui_scale);
        let wd_w = (26.0 * th.ui_scale).round();
        let room = ((width - 2.0 * edge - wd_w - 6.0 + gap) / (side + gap)).floor() as usize;
        let all_weeks: Vec<_> = padded.chunks(7).collect();
        let skip = all_weeks.len().saturating_sub(room.max(1));
        let visible_weeks = &all_weeks[skip..];

        const MONTHS_SHORT: [&str; 12] = [
            "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
        ];
        const WD_SHORT: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
        let stride = side + gap;
        let mut month_row = div()
            .relative()
            .h(px((14.0 * th.ui_scale).round()))
            .ml(px(wd_w + 4.0))
            .w(px(visible_weeks.len() as f32 * stride));
        let mut last_m_col: Option<usize> = None;
        for (wi, week) in visible_weeks.iter().enumerate() {
            if let Some(d) = week.iter().flatten().find(|d| {
                let (_, _, dom) = hanstat::reading_stats::civil(d.day as i64);
                dom == 1 || (wi == 0)
            }) {
                let (_, m, dom) = hanstat::reading_stats::civil(d.day as i64);
                if (dom == 1 || wi == 0) && last_m_col.is_none_or(|p| wi >= p + 3) {
                    month_row = month_row.child(
                        div()
                            .absolute()
                            .left(px(wi as f32 * stride))
                            .top_0()
                            .whitespace_nowrap()
                            .text_size(rems(10.0 / 16.0))
                            .text_color(th.muted)
                            .child(MONTHS_SHORT[(m - 1).clamp(0, 11) as usize]),
                    );
                    last_m_col = Some(wi);
                }
            }
        }
        let mut wd_col = div().w(px(wd_w)).flex_none().flex().flex_col().gap(px(gap));
        for r in 0..7 {
            wd_col = wd_col.child(
                div()
                    .h(px(side))
                    .flex()
                    .items_center()
                    .justify_end()
                    .pr(px(4.0))
                    .text_size(rems(9.5 / 16.0))
                    .text_color(th.muted)
                    .child(if r % 2 == 0 {
                        WD_SHORT[(ws + r) % 7]
                    } else {
                        ""
                    }),
            );
        }

        let mut grid = div().flex().gap(px(gap));
        for week in visible_weeks {
            let mut col = div().flex().flex_col().gap(px(gap));
            for slot in week.iter() {
                let Some(d) = slot else {
                    col = col.child(div().size(px(side)));
                    continue;
                };
                let day = d.day;
                let ahead = day > s.day;
                let cell = if ahead {
                    let (fill, border) = coming_colors(d.level, th);
                    div()
                        .size(px(side))
                        .rounded(px(3.5))
                        .bg(fill)
                        .border_1()
                        .border_color(border)
                } else {
                    div()
                        .size(px(side))
                        .rounded(px(3.5))
                        .bg(th.heatmap_cell(d.level))
                        .when(day == s.day, |c| c.border_1().border_color(th.text))
                };
                let what = match (ahead, d.count) {
                    (true, 0) => "No cards come back".to_owned(),
                    (true, 1) => "1 card comes back".to_owned(),
                    (true, n) => format!("{} come back", many(n, "card")),
                    (false, 0) => "Nothing studied".to_owned(),
                    (false, n) => many(n, "answer"),
                };
                col = col.child(
                    cell.id(("stats-day", day as usize))
                        .tooltip(rich_tip(date(day), vec![what], None, th.dark))
                        .when(d.count > 0, |c| {
                            c.cursor(CursorStyle::PointingHand).on_click(
                                cx.listener(move |app, _, _, cx| app.open_review_day(day, cx)),
                            )
                        }),
                );
            }
            grid = grid.child(col);
        }
        div()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(month_row)
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(4.0))
                    .child(wd_col)
                    .child(grid),
            )
            .into_any_element()
    };

    card(th)
        .w_full()
        .px(px(edge))
        .py(th.sz(16.0))
        .flex()
        .flex_col()
        .gap(th.sz(12.0))
        .child(head)
        .child(body)
}

fn coming_up_card(app: &YeduApp, s: &Statistics, th: &YeduTheme, cx: &mut Context<YeduApp>) -> Div {
    let as_table = app.review.stats.tables.coming;
    let toggle = table_toggle("stats-coming-tbl", as_table, th, cx, |app| {
        app.review.stats.tables.coming = !app.review.stats.tables.coming;
    });

    let head = div()
        .w_full()
        .flex()
        .items_center()
        .gap(px(10.0))
        .child(
            div()
                .text_size(rems(1.0))
                .font_weight(FontWeight::SEMIBOLD)
                .child("Coming up"),
        )
        .child(div().flex_1())
        .child(
            div()
                .text_size(rems(12.5 / 16.0))
                .text_color(th.muted)
                .child(format!(
                    "{AHEAD} days · about {} cards a day",
                    fmt_int(u64::from(s.coming_mean))
                )),
        )
        .child(toggle);

    let body: gpui::AnyElement =
        if as_table {
            let mut tbl = div()
                .id("stats-coming-table")
                .max_h(th.sz(180.0))
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .child(table_header(&["Day", "Cards"], th));
            for (i, &n) in s.coming.iter().enumerate() {
                let label = match i {
                    0 => "Today".into(),
                    1 => "Tomorrow".into(),
                    _ => date(s.day + i as i32),
                };
                tbl = tbl.child(table_row(&[label, fmt_int(u64::from(n))], th));
            }
            tbl.into_any_element()
        } else {
            let raw_max = s.coming.iter().copied().max().unwrap_or(0);
            let (y_top, raw_ticks) = hanstat_stats::stats::nice_y_ticks(f64::from(raw_max.max(1)));
            let y_top = y_top.max(1.0) as f32;
            let ticks: Vec<(f32, String)> = raw_ticks
                .into_iter()
                .map(|t| {
                    (
                        (t as f32 / y_top).clamp(0.0, 1.0),
                        fmt_int(t.round() as u64),
                    )
                })
                .collect();
            let wide_tick = ticks
                .iter()
                .map(|(_, l)| l.chars().count())
                .max()
                .unwrap_or(1) as f32;
            let y_w = (wide_tick * 7.2 * th.ui_scale + 6.0).max(28.0);
            let chart_h = 124.0 * th.ui_scale;
            let grid_c = with_alpha(th.surface1, 0.55);
            let peak_idx = s
                .coming
                .iter()
                .enumerate()
                .filter(|(_, n)| **n > 0)
                .max_by_key(|(_, n)| **n)
                .map(|(i, _)| i);

            let mut y_col = div().relative().w(px(y_w)).h(px(chart_h)).flex_none();
            let mut grid_layer = div().absolute().inset_0();
            for (frac, lbl) in &ticks {
                let y = chart_h * (1.0 - frac);
                y_col = y_col.child(
                    div()
                        .absolute()
                        .right(px(6.0))
                        .top(px(y - 6.0 * th.ui_scale))
                        .whitespace_nowrap()
                        .text_size(rems(10.5 / 16.0))
                        .text_color(th.muted)
                        .child(lbl.clone()),
                );
                grid_layer = grid_layer.child(
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .top(px(y))
                        .h(px(1.0))
                        .bg(grid_c),
                );
            }

            let mut bars = div()
                .relative()
                .w_full()
                .h(px(chart_h))
                .flex()
                .items_end()
                .gap(px(4.0));
            for (i, &n) in s.coming.iter().enumerate() {
                let frac = (n as f32 / y_top).clamp(0.0, 1.0);
                let day = s.day + i as i32;
                let bar_h = if n == 0 { 0.02 } else { frac.max(0.05) };
                let mut bar =
                    div()
                        .id(("coming-bar", i))
                        .relative()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .flex()
                        .items_end()
                        .tooltip(rich_tip(
                            if i == 0 { "Today".into() } else { date(day) },
                            vec![many(n, "card")],
                            None,
                            th.dark,
                        ))
                        .child(div().w_full().h(relative(bar_h)).rounded_t(px(3.0)).bg(
                            if n == 0 {
                                with_alpha(th.surface2, 0.5)
                            } else if i == 0 {
                                th.mauve
                            } else {
                                with_alpha(th.mauve, 0.72)
                            },
                        ));
                if peak_idx == Some(i) {
                    bar = bar.child(
                        div()
                            .absolute()
                            .left(px(-14.0))
                            .right(px(-14.0))
                            .bottom(px(bar_h * chart_h + 2.0))
                            .text_center()
                            .whitespace_nowrap()
                            .text_size(rems(10.0 / 16.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(th.text)
                            .child(fmt_int(u64::from(n))),
                    );
                }
                bars = bars.child(bar);
            }
            let end_date = date(s.day + (s.coming.len().saturating_sub(1)) as i32);
            div()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .pt(px(14.0))
                .child(
                    div()
                        .w_full()
                        .flex()
                        .items_start()
                        .gap(px(4.0))
                        .child(y_col)
                        .child(
                            div()
                                .relative()
                                .flex_1()
                                .min_w_0()
                                .child(grid_layer)
                                .child(bars),
                        ),
                )
                .child(
                    div()
                        .w_full()
                        .pl(px(y_w + 4.0))
                        .flex()
                        .justify_between()
                        .text_size(rems(12.0 / 16.0))
                        .text_color(th.muted)
                        .child("Today")
                        .child(end_date),
                )
                .into_any_element()
        };

    card(th)
        .flex_1()
        .min_w_0()
        .p(th.sz(20.0))
        .flex()
        .flex_col()
        .gap(th.sz(14.0))
        .child(head)
        .child(body)
}

fn true_retention_card(s: &Statistics, th: &YeduTheme) -> Div {
    let head = div()
        .w_full()
        .flex()
        .items_center()
        .justify_between()
        .child(
            div()
                .text_size(rems(1.0))
                .font_weight(FontWeight::SEMIBOLD)
                .child("True retention"),
        )
        .child(
            div()
                .text_size(rems(12.5 / 16.0))
                .text_color(th.muted)
                .child("first answer of the day"),
        );

    let mut tbl = div().w_full().flex().flex_col().gap(px(4.0));
    let mut header = div()
        .w_full()
        .flex()
        .items_center()
        .pb(px(6.0))
        .border_b_1()
        .border_color(th.hairline)
        .child(div().w(th.sz(84.0)));
    for col in SPANS {
        header = header.child(
            div()
                .flex_1()
                .text_right()
                .text_size(rems(12.5 / 16.0))
                .text_color(th.muted)
                .child(col),
        );
    }
    tbl = tbl.child(header);

    for (ri, name) in ["Young", "Mature", "All"].into_iter().enumerate() {
        let mut r = div()
            .w_full()
            .flex()
            .items_center()
            .py(px(7.0))
            .when(ri == 2, |d| d.border_t_1().border_color(th.hairline))
            .child(
                div()
                    .w(th.sz(84.0))
                    .text_size(rems(13.5 / 16.0))
                    .font_weight(if ri == 2 {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::NORMAL
                    })
                    .text_color(if ri == 2 { th.text } else { th.subtext1 })
                    .child(name),
            );
        for (ci, &kept) in s.retention[ri].iter().enumerate() {
            let cell = div()
                .id(("ret-cell", ri * 4 + ci))
                .flex_1()
                .text_right()
                .text_size(rems(13.5 / 16.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(if kept.all == 0 { th.muted } else { th.text })
                .when(kept.all > 0, |d| {
                    d.tooltip(tip(
                        format!(
                            "{} of {} remembered",
                            fmt_int(u64::from(kept.known)),
                            fmt_int(u64::from(kept.all))
                        ),
                        th.dark,
                    ))
                })
                .child(fmt_pct(kept));
            r = r.child(cell);
        }
        tbl = tbl.child(r);
    }

    card(th)
        .flex_1()
        .min_w_0()
        .p(th.sz(20.0))
        .flex()
        .flex_col()
        .gap(th.sz(14.0))
        .child(head)
        .child(tbl)
}

fn char_tile_colors(how: u8, th: &YeduTheme) -> (Hsla, Hsla, &'static str) {
    match how {
        3 => (
            with_alpha(th.green, if th.dark { 0.34 } else { 0.25 }),
            th.green_ink,
            "Mature",
        ),
        2 => (
            with_alpha(th.teal, if th.dark { 0.30 } else { 0.22 }),
            th.teal_ink,
            "Young",
        ),
        1 => (
            with_alpha(th.yellow, if th.dark { 0.30 } else { 0.22 }),
            th.yellow_ink,
            "Learning",
        ),
        _ => (with_alpha(th.surface1, 0.7), th.muted, "No card"),
    }
}

fn characters_card(
    app: &YeduApp,
    ch: &Characters,
    th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> Div {
    let as_table = app.review.stats.tables.characters;
    let total = ch.how.len();
    let toggle = table_toggle("stats-chars-tbl", as_table, th, cx, |app| {
        app.review.stats.tables.characters = !app.review.stats.tables.characters;
    });

    let pill = |how: u8, label: &'static str| {
        let (bg, fg, _) = char_tile_colors(how, th);
        div()
            .px(px(8.0))
            .py(px(3.0))
            .rounded(px(6.0))
            .bg(bg)
            .text_size(rems(11.5 / 16.0))
            .font_weight(FontWeight::MEDIUM)
            .text_color(fg)
            .child(label)
    };

    let head = div()
        .w_full()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(10.0))
        .child(
            div()
                .text_size(rems(1.0))
                .font_weight(FontWeight::SEMIBOLD)
                .child("Characters"),
        )
        .child(
            div()
                .text_size(rems(12.5 / 16.0))
                .text_color(th.muted)
                .child(format!(
                    "{} of the {} most frequent",
                    fmt_int(u64::from(ch.begun())),
                    fmt_int(total as u64)
                )),
        )
        .child(div().flex_1())
        .when(!as_table, |d| {
            d.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(pill(3, "Mature"))
                    .child(pill(2, "Young"))
                    .child(pill(1, "Learning"))
                    .child(pill(0, "No card")),
            )
        })
        .child(toggle);

    let body: gpui::AnyElement = if as_table {
        let mut tbl = div()
            .flex()
            .flex_col()
            .child(table_header(&["State", "Characters", "Share"], th));
        for (idx, label) in [(3, "Mature"), (2, "Young"), (1, "Learning"), (0, "No card")] {
            let n = ch.counts[idx];
            let pct = if total > 0 {
                format!("{:.1}%", f64::from(n) / total as f64 * 100.0)
            } else {
                "—".into()
            };
            tbl = tbl.child(table_row(&[label.into(), fmt_int(u64::from(n)), pct], th));
        }
        tbl.into_any_element()
    } else {
        let show_all = app.review.stats.show_all_chars;
        let limit = if show_all {
            total
        } else {
            total.min(CHAR_PREVIEW)
        };
        let mut grid = div().w_full().flex().flex_wrap().gap(px(4.0));
        for (i, (c, &how)) in ch.all.chars().zip(ch.how.iter()).take(limit).enumerate() {
            let (bg, fg, state_name) = char_tile_colors(how, th);
            grid = grid.child(
                div()
                    .id(("char-tile", i))
                    .size(th.sz(26.0))
                    .rounded(px(5.0))
                    .bg(bg)
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(rems(13.5 / 16.0))
                    .text_color(fg)
                    .tooltip(tip(format!("{c} · {state_name}"), th.dark))
                    .child(c.to_string()),
            );
        }
        let mut wrap = div().flex().flex_col().gap(px(10.0)).child(grid);
        if total > CHAR_PREVIEW {
            wrap = wrap.child(
                compact_button(
                    "stats-chars-more",
                    if show_all {
                        "Show fewer".into()
                    } else {
                        format!("Show all {}", fmt_int(total as u64))
                    },
                    None,
                    None,
                    false,
                    false,
                    th,
                )
                .on_click(cx.listener(|app, _, _, cx| {
                    app.review.stats.show_all_chars = !app.review.stats.show_all_chars;
                    cx.notify();
                })),
            );
        }
        wrap.into_any_element()
    };

    card(th)
        .w_full()
        .p(th.sz(20.0))
        .flex()
        .flex_col()
        .gap(th.sz(14.0))
        .child(head)
        .child(body)
}

fn hours_card(app: &YeduApp, s: &Statistics, th: &YeduTheme, cx: &mut Context<YeduApp>) -> Div {
    let as_table = app.review.stats.tables.hours;
    let toggle = table_toggle("stats-hours-tbl", as_table, th, cx, |app| {
        app.review.stats.tables.hours = !app.review.stats.tables.hours;
    });

    let head = div()
        .w_full()
        .flex()
        .items_center()
        .gap(px(10.0))
        .child(
            div()
                .text_size(rems(1.0))
                .font_weight(FontWeight::SEMIBOLD)
                .child("Answers by hour"),
        )
        .child(div().flex_1())
        .child(
            div()
                .text_size(rems(12.5 / 16.0))
                .text_color(th.muted)
                .child("last year"),
        )
        .child(toggle);

    let body: gpui::AnyElement = if as_table {
        let mut tbl = div()
            .id("stats-hours-table")
            .max_h(th.sz(180.0))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .child(table_header(&["Hour", "Answers", "Remembered"], th));
        for (h, k) in s.hours.iter().enumerate() {
            if k.all == 0 {
                continue;
            }
            tbl = tbl.child(table_row(
                &[format!("{h:02}:00"), fmt_int(u64::from(k.all)), fmt_pct(*k)],
                th,
            ));
        }
        tbl.into_any_element()
    } else {
        let raw_max = s.hours.iter().map(|h| h.all).max().unwrap_or(0);
        let (y_top, raw_ticks) = hanstat_stats::stats::nice_y_ticks(f64::from(raw_max.max(1)));
        let y_top = y_top.max(1.0) as f32;
        let ticks: Vec<(f32, String)> = raw_ticks
            .into_iter()
            .map(|t| {
                (
                    (t as f32 / y_top).clamp(0.0, 1.0),
                    fmt_int(t.round() as u64),
                )
            })
            .collect();
        let wide_tick = ticks
            .iter()
            .map(|(_, l)| l.chars().count())
            .max()
            .unwrap_or(1) as f32;
        let y_w = (wide_tick * 7.2 * th.ui_scale + 6.0).max(28.0);
        let chart_h = 116.0 * th.ui_scale;
        let grid_c = with_alpha(th.surface1, 0.55);
        let peak_idx = s
            .hours
            .iter()
            .enumerate()
            .filter(|(_, k)| k.all > 0)
            .max_by_key(|(_, k)| k.all)
            .map(|(i, _)| i);

        let mut y_col = div().relative().w(px(y_w)).h(px(chart_h)).flex_none();
        let mut grid_layer = div().absolute().inset_0();
        for (frac, lbl) in &ticks {
            let y = chart_h * (1.0 - frac);
            y_col = y_col.child(
                div()
                    .absolute()
                    .right(px(6.0))
                    .top(px(y - 6.0 * th.ui_scale))
                    .whitespace_nowrap()
                    .text_size(rems(10.5 / 16.0))
                    .text_color(th.muted)
                    .child(lbl.clone()),
            );
            grid_layer = grid_layer.child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(px(y))
                    .h(px(1.0))
                    .bg(grid_c),
            );
        }

        let mut bars = div()
            .relative()
            .w_full()
            .h(px(chart_h))
            .flex()
            .items_end()
            .gap(px(4.0));
        for (h, k) in s.hours.iter().enumerate() {
            let frac = (k.all as f32 / y_top).clamp(0.0, 1.0);
            let bar_h = if k.all == 0 { 0.02 } else { frac.max(0.05) };
            let pct_line = k
                .part()
                .map(|p| format!("{:.0}% remembered", p * 100.0))
                .unwrap_or_default();
            let mut lines = vec![many(k.all, "answer")];
            if !pct_line.is_empty() {
                lines.push(pct_line);
            }
            let mut bar =
                div()
                    .id(("hour-bar", h))
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .items_end()
                    .tooltip(rich_tip(
                        format!("{h:02}:00–{h:02}:59"),
                        lines,
                        None,
                        th.dark,
                    ))
                    .child(div().w_full().h(relative(bar_h)).rounded_t(px(3.0)).bg(
                        if k.all == 0 {
                            with_alpha(th.surface2, 0.5)
                        } else {
                            with_alpha(th.teal, 0.78)
                        },
                    ));
            if peak_idx == Some(h) {
                bar = bar.child(
                    div()
                        .absolute()
                        .left(px(-14.0))
                        .right(px(-14.0))
                        .bottom(px(bar_h * chart_h + 2.0))
                        .text_center()
                        .whitespace_nowrap()
                        .text_size(rems(10.0 / 16.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(th.text)
                        .child(fmt_int(u64::from(k.all))),
                );
            }
            bars = bars.child(bar);
        }
        div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .pt(px(14.0))
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_start()
                    .gap(px(4.0))
                    .child(y_col)
                    .child(
                        div()
                            .relative()
                            .flex_1()
                            .min_w_0()
                            .child(grid_layer)
                            .child(bars),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .pl(px(y_w + 4.0))
                    .flex()
                    .justify_between()
                    .text_size(rems(12.0 / 16.0))
                    .text_color(th.muted)
                    .child("00:00")
                    .child("06:00")
                    .child("12:00")
                    .child("18:00")
                    .child("23:00"),
            )
            .into_any_element()
    };

    card(th)
        .flex_1()
        .min_w_0()
        .p(th.sz(20.0))
        .flex()
        .flex_col()
        .gap(th.sz(14.0))
        .child(head)
        .child(body)
}

fn prediction_card(
    app: &YeduApp,
    pred: Option<&Prediction>,
    th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> Div {
    let as_table = app.review.stats.tables.prediction;
    let toggle = table_toggle("stats-pred-tbl", as_table, th, cx, |app| {
        app.review.stats.tables.prediction = !app.review.stats.tables.prediction;
    });

    let sub = if app.review.stats.pred_loading {
        "Checking your answers…".to_owned()
    } else if let Some(p) = pred.filter(|p| p.answers > 0) {
        format!(
            "{} · off by {:.1}% on average",
            many(p.answers, "repeat"),
            p.off
        )
    } else {
        "Not enough repeats yet".to_owned()
    };

    let head = div()
        .w_full()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(10.0))
        .child(
            div()
                .text_size(rems(1.0))
                .font_weight(FontWeight::SEMIBOLD)
                .child("How well the prediction fits"),
        )
        .child(div().flex_1())
        .child(
            div()
                .text_size(rems(12.5 / 16.0))
                .text_color(th.muted)
                .child(sub),
        )
        .child(toggle);

    let body: gpui::AnyElement = match pred {
        None if app.review.stats.pred_loading => div()
            .py(px(24.0))
            .text_size(rems(13.0 / 16.0))
            .text_color(th.muted)
            .child("Comparing predicted chances with your answers…")
            .into_any_element(),
        Some(p) if !p.bands.is_empty() => {
            if as_table {
                let mut tbl = div().flex().flex_col().child(table_header(
                    &["Chance", "Predicted", "Remembered", "Answers"],
                    th,
                ));
                for b in &p.bands {
                    tbl = tbl.child(table_row(
                        &[
                            format!("{}–{}%", b.from, b.to),
                            format!("{:.1}%", b.said * 100.0),
                            fmt_pct(b.was),
                            fmt_int(u64::from(b.was.all)),
                        ],
                        th,
                    ));
                }
                tbl.into_any_element()
            } else {
                let mut rows = div().flex().flex_col().gap(px(8.0));
                for (i, b) in p.bands.iter().enumerate() {
                    let actual = b.was.part().unwrap_or(0.0);
                    let said = b.said;
                    rows = rows.child(
                        div()
                            .id(("pred-band", i))
                            .w_full()
                            .flex()
                            .items_center()
                            .gap(px(10.0))
                            .tooltip(rich_tip(
                                format!("{}–{}% chance", b.from, b.to),
                                vec![
                                    format!("Predicted: {:.1}%", said * 100.0),
                                    format!("Remembered: {:.1}%", actual * 100.0),
                                    many(b.was.all, "repeat"),
                                ],
                                None,
                                th.dark,
                            ))
                            .child(
                                div()
                                    .w(th.sz(62.0))
                                    .flex_none()
                                    .text_size(rems(12.0 / 16.0))
                                    .text_color(th.muted)
                                    .child(format!("{}–{}%", b.from, b.to)),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .flex()
                                    .flex_col()
                                    .gap(px(3.0))
                                    .child(
                                        div()
                                            .w_full()
                                            .h(px(6.0))
                                            .rounded_full()
                                            .bg(with_alpha(th.surface1, 0.7))
                                            .child(
                                                div()
                                                    .h_full()
                                                    .w(relative(said.clamp(0.0, 1.0) as f32))
                                                    .rounded_full()
                                                    .bg(with_alpha(th.blue, 0.75)),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .w_full()
                                            .h(px(6.0))
                                            .rounded_full()
                                            .bg(with_alpha(th.surface1, 0.7))
                                            .child(
                                                div()
                                                    .h_full()
                                                    .w(relative(actual.clamp(0.0, 1.0) as f32))
                                                    .rounded_full()
                                                    .bg(th.green),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .w(th.sz(48.0))
                                    .flex_none()
                                    .text_right()
                                    .text_size(rems(12.0 / 16.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(format!("{:.0}%", actual * 100.0)),
                            ),
                    );
                }
                let legend = div()
                    .pt(px(4.0))
                    .flex()
                    .items_center()
                    .gap(px(14.0))
                    .text_size(rems(12.0 / 16.0))
                    .text_color(th.muted)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .size(px(8.0))
                                    .rounded_full()
                                    .bg(with_alpha(th.blue, 0.75)),
                            )
                            .child("Predicted"),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(div().size(px(8.0)).rounded_full().bg(th.green))
                            .child("Remembered"),
                    );
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(rows)
                    .child(legend)
                    .into_any_element()
            }
        }
        _ => div()
            .py(px(16.0))
            .text_size(rems(13.0 / 16.0))
            .text_color(th.muted)
            .child("Answer more repeats to see how closely predictions match your memory.")
            .into_any_element(),
    };

    card(th)
        .flex_1()
        .min_w_0()
        .p(th.sz(20.0))
        .flex()
        .flex_col()
        .gap(th.sz(14.0))
        .child(head)
        .child(body)
}

fn table_header(cols: &[&str], th: &YeduTheme) -> Div {
    let mut r = div()
        .w_full()
        .flex()
        .items_center()
        .py(px(6.0))
        .border_b_1()
        .border_color(th.hairline);
    for (i, c) in cols.iter().enumerate() {
        r = r.child(
            div()
                .flex_1()
                .when(i > 0, Div::text_right)
                .text_size(rems(12.0 / 16.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(th.muted)
                .child((*c).to_owned()),
        );
    }
    r
}

fn table_row(cols: &[String], th: &YeduTheme) -> Div {
    let mut r = div()
        .w_full()
        .flex()
        .items_center()
        .py(px(6.0))
        .border_b_1()
        .border_color(th.hairline);
    for (i, c) in cols.iter().enumerate() {
        r = r.child(
            div()
                .flex_1()
                .when(i > 0, Div::text_right)
                .text_size(rems(13.0 / 16.0))
                .text_color(if i == 0 { th.text } else { th.subtext1 })
                .child(c.clone()),
        );
    }
    r
}

//! Full Library view: Books (live search, filters, style scores, sorting, mark
//! read), real `hanstat::plan` Reading Path (with collapsible Planning options
//! & always-visible Left-out restore strip), and complete Statistics
//! (Collection, Reading Activity with All/Year/Month/Week/Day stepper + full
//! year calendar, and cross-library Vocabulary stats + widespread unknown words).

use crate::app::{
    HomeCoverMenu, LibColResizeDrag, LibrarySort, LibraryStatsSub, LibraryTab, ReadingMeasure,
    ReadingUnit, StatsBookMenu, YeduApp,
};
use crate::charts::{
    BarChartScale, BarItem, CoverageCurveProps, RunningTotalBook, RunningTotalData, ScatterDot,
    SpeedTrendPoint, activity_heatmap_interactive, bar_chart_interactive, coverage_curve,
    running_total_chart, scatter_plot_interactive, speed_trend_chart, stacked_bar,
};
use crate::components::{
    ButtonVariant, bind_nested_uniform_list_scroll, book_cover, button, card, difficulty_pill,
    kicker, pill_badge, placeholder_message, progress_bar, segmented_item, segmented_track,
    sub_tab, tip,
};
use crate::icons::{Icon, icon};
use crate::store::{BookRow, book_fallback_accent, fmt_duration, fmt_int};
use crate::theme::{YeduTheme, with_alpha};
use crate::views::edit_book::{Whose, drop_label, takes_cover};
use gpui::{
    Context, CursorStyle, Div, FontWeight, MouseButton, SharedString, Window, div, prelude::*, px,
};
use hanstat::anki::Difficulty;
use hanstat::library_columns::{DEFAULTS, FieldType, HistCol, Key, STATS, Value as ColValue};
use hanstat::plan::{Mode as PlanMode, Objective as PlanObjective};
use hanstat::reading_stats as rs;
use hanstat::search::Query as SearchQuery;
use hanstat::settings::ReadFilter;
use hanstat_reading_core::lang::Lang;
use std::rc::Rc;

pub(crate) use book_columns::{series_from_title, series_names};

mod books;
mod path;
mod reading;
mod stats;

use books::*;
use path::*;
pub(in crate::views) use reading::*;
use stats::*;

mod book_columns;
use book_columns::{ColCtx, SeriesMap, Tone};

const MONTHS_SHORT: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];
const MONTHS_FULL: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

pub fn render_library(app: &mut YeduApp, window: &mut Window, cx: &mut Context<YeduApp>) -> Div {
    let th = app.theme();
    let lang = app.library_lang;
    let all_langs = app.library_all_langs && app.library_tab == LibraryTab::Books;
    let books: Vec<BookRow> = if all_langs {
        app.store.books.clone()
    } else {
        app.store
            .books_for_language(lang)
            .into_iter()
            .cloned()
            .collect()
    };
    let count = books.len();

    let sub_header = div()
        .w_full()
        .px(px(28.0))
        .pt(px(14.0))
        .pb(px(10.0))
        .bg(th.mantle)
        .border_b_1()
        .border_color(th.hairline)
        .flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(th.sz(10.0))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(4.0))
                .child(
                    sub_tab(
                        "lib-tab-books",
                        "Books",
                        Some(count.to_string()),
                        app.library_tab == LibraryTab::Books,
                        &th,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.library_tab = LibraryTab::Books;
                        cx.notify();
                    })),
                )
                .child(
                    sub_tab(
                        "lib-tab-path",
                        "Reading path",
                        None,
                        app.library_tab == LibraryTab::Path,
                        &th,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.library_tab = LibraryTab::Path;
                        cx.notify();
                    })),
                )
                .child(
                    sub_tab(
                        "lib-tab-stats",
                        "Statistics",
                        None,
                        app.library_tab == LibraryTab::Stats,
                        &th,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.library_tab = LibraryTab::Stats;
                        cx.notify();
                    })),
                ),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(th.sz(12.0))
                .child({
                    // Studied languages, languages with books, and the one shown.
                    let mut langs: Vec<hanstat_reading_core::lang::Lang> = Vec::new();
                    for &l in &app.store.settings.studied_languages {
                        if !langs.contains(&l) {
                            langs.push(l);
                        }
                    }
                    for l in app.store.book_langs() {
                        if !langs.contains(&l) {
                            langs.push(l);
                        }
                    }
                    if !langs.contains(&lang) {
                        langs.push(lang);
                    }
                    let mut track = segmented_track(&th);
                    if app.library_tab == LibraryTab::Books {
                        track = track.child(
                            segmented_item("lang-all", "All languages", app.library_all_langs, &th)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if !this.library_all_langs {
                                        this.library_all_langs = true;
                                        this.lib_selected_ids.clear();
                                        cx.notify();
                                    }
                                })),
                        );
                    }
                    for l in langs {
                        track = track.child(
                            segmented_item(
                                gpui::SharedString::from(format!("lang-{}", l.tag())),
                                l.name(),
                                !all_langs && l == lang,
                                &th,
                            )
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if this.library_all_langs || this.library_lang != l {
                                    this.library_all_langs = false;
                                    this.library_lang = l;
                                    this.lib_selected_ids.clear();
                                    this.store.settings.set_library_lang(l);
                                    let _ = this.store.settings.save();
                                    this.trigger_library_recompute(cx);
                                }
                            })),
                        );
                    }
                    track
                })
                .when(app.library_tab == LibraryTab::Books && !books.is_empty(), |d| {
                    let batch_busy = app.batch_cancel.is_some();
                    if batch_busy {
                        d.child(
                            button(
                                "lib-stop-batch-btn",
                                "Stop analysis",
                                Some(Icon::Stop),
                                ButtonVariant::Danger,
                                false,
                                &th,
                            )
                            .h(th.sz(30.0))
                            .px(th.sz(11.0))
                            .text_size(gpui::rems(12.5 / 16.0))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.stop_batch_analysis(cx);
                            })),
                        )
                    } else {
                        d.child(
                            button(
                                "lib-reanalyse-btn",
                                "Reanalyse all",
                                Some(Icon::Refresh),
                                ButtonVariant::Secondary,
                                false,
                                &th,
                            )
                            .h(th.sz(30.0))
                            .px(th.sz(11.0))
                            .text_size(gpui::rems(12.5 / 16.0))
                            .tooltip(tip(
                                "Reanalyse every book in this Library tab with current settings and dictionary",
                                th.dark,
                            ))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.start_reanalyse_books(None, cx);
                            })),
                        )
                    }
                })
                .child(
                    button(
                        "lib-add-btn",
                        "Add books…",
                        Some(Icon::AddBooks),
                        ButtonVariant::Secondary,
                        false,
                        &th,
                    )
                    .h(th.sz(30.0))
                    .px(th.sz(11.0))
                    .text_size(gpui::rems(12.5 / 16.0))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.pick_and_open_book(cx);
                    })),
                ),
        );

    let body = match app.library_tab {
        LibraryTab::Books => render_books_tab(app, &books, &th, window, cx),
        LibraryTab::Path => render_path_tab(app, &books, &th, cx),
        LibraryTab::Stats => render_stats_tab(app, &books, &th, window, cx),
    };

    let body_wrap = match app.library_tab {
        LibraryTab::Books => div().w_full(),
        LibraryTab::Path => div().w_full().max_w(th.sz(1600.0)).mx_auto(),
        LibraryTab::Stats => div().w_full().max_w(th.sz(1280.0)).mx_auto(),
    };

    div()
        .flex_1()
        .min_h_0()
        .size_full()
        .flex()
        .flex_col()
        .bg(th.mantle)
        .child(sub_header)
        .child(
            div()
                .id("library-body-scroll")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .px(px(28.0))
                .py(px(22.0))
                .child(body_wrap.child(body)),
        )
}

mod activity;
use activity::Activity;

fn parse_ymd_days(s: &str) -> Option<i32> {
    let mut parts = s.trim().split('-');
    let y: i32 = parts.next()?.parse().ok()?;
    let m: u32 = parts.next()?.parse().ok()?;
    let d: u32 = parts.next()?.parse().ok()?;
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    let y = y - i32::from(m <= 2);
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400) as u32;
    let m_adj = if m > 2 { m - 3 } else { m + 9 };
    let doy = (153 * m_adj + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some(era * 146_097 + doe as i32 - 719_468)
}

fn cmp_marked_read(a: &BookRow, b: &BookRow, asc: bool) -> std::cmp::Ordering {
    let primary = a
        .marked_read
        .cmp(&b.marked_read)
        .then_with(|| a.marked_read_at.cmp(&b.marked_read_at));
    let directed = if asc { primary } else { primary.reverse() };
    directed.then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
}

#[cfg(test)]
mod tests;

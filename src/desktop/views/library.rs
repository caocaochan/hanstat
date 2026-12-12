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
    BarItem, CoverageCurveProps, RunningTotalBook, RunningTotalData, ScatterDot,
    activity_heatmap_interactive, bar_chart_interactive, coverage_curve, running_total_chart,
    scatter_plot_interactive, speed_trend_chart, stacked_bar,
};
use crate::components::{
    ButtonVariant, bind_nested_uniform_list_scroll, book_cover, button, card, difficulty_pill,
    kicker, pill_badge, progress_bar, segmented_item, segmented_track, sub_tab, tip,
};
use crate::icons::{Icon, icon};
use crate::store::{BookRow, book_fallback_accent, fmt_duration, fmt_int};
use crate::theme::{YeduTheme, with_alpha};
use gpui::{
    Context, CursorStyle, Div, FontWeight, MouseButton, SharedString, Window, div, prelude::*, px,
};
use hanstat::anki::Difficulty;
use hanstat::library_columns::{Field, FieldType, HistCol, Value as ColValue};
use hanstat::plan::{Mode as PlanMode, Objective as PlanObjective};
use hanstat::reading_stats as rs;
use hanstat::search::Query as SearchQuery;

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
    let korean = app.library_korean;
    let books: Vec<BookRow> = app
        .store
        .books_for_language(korean)
        .into_iter()
        .cloned()
        .collect();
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
                .child(
                    segmented_track(&th)
                        .child(segmented_item("lang-zh", "Chinese", !korean, &th).on_click(
                            cx.listener(|this, _, _, cx| {
                                if this.library_korean {
                                    this.library_korean = false;
                                    this.lib_selected_ids.clear();
                                    this.store.settings.library_korean = false;
                                    let _ = this.store.settings.save();
                                    this.trigger_library_recompute(cx);
                                }
                            }),
                        ))
                        .child(segmented_item("lang-ko", "Korean", korean, &th).on_click(
                            cx.listener(|this, _, _, cx| {
                                if !this.library_korean {
                                    this.library_korean = true;
                                    this.lib_selected_ids.clear();
                                    this.store.settings.library_korean = true;
                                    let _ = this.store.settings.save();
                                    this.trigger_library_recompute(cx);
                                }
                            }),
                        )),
                )
                .when(!books.is_empty(), |d| {
                    let batch_busy = app.batch_cancel.is_some();
                    let sel_n = app.lib_selected_ids.len();
                    if batch_busy {
                        d.child(
                            button(
                                "lib-stop-batch-btn",
                                "Stop analysis",
                                None,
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
                        let label = if sel_n > 0 {
                            format!("Reanalyse ({sel_n})")
                        } else {
                            "Reanalyse all".to_owned()
                        };
                        d.child(
                            button(
                                "lib-reanalyse-btn",
                                label,
                                Some(Icon::ArrowClockwise),
                                ButtonVariant::Secondary,
                                false,
                                &th,
                            )
                            .h(th.sz(30.0))
                            .px(th.sz(11.0))
                            .text_size(gpui::rems(12.5 / 16.0))
                            .tooltip(tip(
                                if sel_n > 0 {
                                    "Re-analyse the selected books with current settings and dictionary"
                                } else {
                                    "Re-analyse every book in this Library tab with current settings and dictionary"
                                },
                                th.dark,
                            ))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let ids = if this.lib_selected_ids.is_empty() {
                                    None
                                } else {
                                    Some(this.lib_selected_ids.clone())
                                };
                                this.start_reanalyse_books(ids, cx);
                            })),
                        )
                    }
                })
                .child(
                    button(
                        "lib-add-btn",
                        "Add books…",
                        Some(Icon::FolderOpen),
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
        LibraryTab::Stats => render_stats_tab(app, &books, &th, cx),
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

/// Default, minimum, and maximum unscaled widths (in base pixels) for resizable
/// Library Books table columns.
fn lib_col_width_bounds(col: HistCol, custom_ty: Option<FieldType>) -> (f32, f32, f32) {
    match col {
        HistCol::Title => (200.0, 160.0, 1600.0),
        HistCol::Chars => (94.0, 64.0, 260.0),
        HistCol::Unique => (80.0, 60.0, 260.0),
        HistCol::Progress => (84.0, 64.0, 260.0),
        HistCol::TimeRead => (88.0, 68.0, 260.0),
        HistCol::Known => (136.0, 90.0, 360.0),
        HistCol::Difficulty => (116.0, 80.0, 280.0),
        HistCol::Style => (72.0, 54.0, 220.0),
        HistCol::Field(_) => match custom_ty {
            Some(FieldType::Text) => (156.0, 80.0, 600.0),
            _ => (124.0, 76.0, 360.0),
        },
        HistCol::Time => (88.0, 68.0, 260.0),
        HistCol::Read => (68.0, 48.0, 180.0),
        _ => (116.0, 72.0, 360.0),
    }
}

fn render_books_tab(
    app: &YeduApp,
    books: &[BookRow],
    th: &YeduTheme,
    window: &Window,
    cx: &mut Context<YeduApp>,
) -> Div {
    let query = app.lib_search.read(cx).value.trim().to_lowercase();
    let vocab_stats = app
        .lib_vocab_stats
        .as_ref()
        .filter(|s| s.korean == app.library_korean);
    let style_on = app.store.settings.writing_style;

    let effective_known = |b: &BookRow| -> Option<f64> {
        vocab_stats
            .and_then(|s| s.book_known_now.get(&b.id).copied())
            .or(b.known_pct)
    };
    let effective_diff = |b: &BookRow| -> Option<Difficulty> {
        let p = effective_known(b)?;
        let offset = if style_on {
            vocab_stats
                .and_then(|s| s.style_offsets.get(&b.id).copied())
                .unwrap_or(0.0)
        } else {
            0.0
        };
        Some(Difficulty::from_percent(p - offset))
    };

    type LibFilterCacheKey = (
        u64,
        bool,
        String,
        Option<Difficulty>,
        LibrarySort,
        bool,
        usize,
        bool,
        i32,
        usize,
        u64,
    );
    thread_local! {
        static LIB_FILTER_CACHE: std::cell::RefCell<Option<(LibFilterCacheKey, Vec<usize>)>> =
            const { std::cell::RefCell::new(None) };
    }
    let filter_cache_key: LibFilterCacheKey = (
        app.store.books_rev,
        app.library_korean,
        query.clone(),
        app.library_diff_filter,
        app.library_sort,
        app.library_sort_asc,
        vocab_stats.map(|s| s as *const _ as usize).unwrap_or(0),
        app.store.settings.writing_style,
        (app.store.settings.style_weight * 100.0).round() as i32,
        app.store.columns.fields.len(),
        app.store.columns_rev,
    );
    let filtered_indices: Vec<usize> = LIB_FILTER_CACHE.with(|c| {
        if let Some((k, v)) = c.borrow().as_ref()
            && *k == filter_cache_key
        {
            return v.clone();
        }
        let parsed_q = SearchQuery::new(&query);
        let mut idxs: Vec<usize> = books
            .iter()
            .enumerate()
            .filter_map(|(i, b)| {
                if !query.is_empty()
                    && !parsed_q.matches(
                        std::iter::once(b.title.as_str()).chain(app.store.columns.texts(&b.id)),
                    )
                {
                    return None;
                }
                let ok = match app.library_diff_filter {
                    None => true,
                    Some(d) => effective_diff(b) == Some(d),
                };
                ok.then_some(i)
            })
            .collect();

        let diff_rank = |d: Option<Difficulty>| -> u8 {
            match d {
                Some(Difficulty::Easy) => 1,
                Some(Difficulty::Moderate) => 2,
                Some(Difficulty::Challenging) => 3,
                Some(Difficulty::Hard) => 4,
                Some(Difficulty::VeryHard) => 5,
                None => 0,
            }
        };
        let custom_cmp = |a: &BookRow, b: &BookRow, fid: u32| -> std::cmp::Ordering {
            let va = app.store.columns.value(&a.id, fid);
            let vb = app.store.columns.value(&b.id, fid);
            match (va, vb) {
                (Some(ColValue::Number(x)), Some(ColValue::Number(y))) => x.total_cmp(y),
                (Some(ColValue::Stars(x)), Some(ColValue::Stars(y))) => x.cmp(y),
                (Some(ColValue::Yes(x)), Some(ColValue::Yes(y))) => x.cmp(y),
                (Some(ColValue::Date(x)), Some(ColValue::Date(y))) => x.cmp(y),
                (Some(ColValue::Text(x)), Some(ColValue::Text(y))) => {
                    x.to_lowercase().cmp(&y.to_lowercase())
                }
                (Some(_), None) => std::cmp::Ordering::Greater,
                (None, Some(_)) => std::cmp::Ordering::Less,
                _ => std::cmp::Ordering::Equal,
            }
        };
        let asc = app.library_sort_asc;
        let apply_dir = |ord: std::cmp::Ordering| if asc { ord } else { ord.reverse() };
        match app.library_sort {
            LibrarySort::Recent => {
                idxs.sort_by(|&ai, &bi| apply_dir(books[ai].analysed.cmp(&books[bi].analysed)));
            }
            LibrarySort::Title => {
                idxs.sort_by(|&ai, &bi| {
                    apply_dir(
                        books[ai]
                            .title
                            .to_lowercase()
                            .cmp(&books[bi].title.to_lowercase()),
                    )
                });
            }
            LibrarySort::Length => {
                idxs.sort_by(|&ai, &bi| apply_dir(books[ai].han_total.cmp(&books[bi].han_total)));
            }
            LibrarySort::UniqueWords => {
                idxs.sort_by(|&ai, &bi| {
                    apply_dir(books[ai].words_unique.cmp(&books[bi].words_unique))
                });
            }
            LibrarySort::Progress => {
                idxs.sort_by(|&ai, &bi| {
                    let pa = if books[ai].is_completed() {
                        1.0
                    } else {
                        books[ai].progress
                    };
                    let pb = if books[bi].is_completed() {
                        1.0
                    } else {
                        books[bi].progress
                    };
                    apply_dir(pa.total_cmp(&pb))
                });
            }
            LibrarySort::TimeRead => {
                idxs.sort_by(|&ai, &bi| {
                    apply_dir(books[ai].read_secs.total_cmp(&books[bi].read_secs))
                });
            }
            LibrarySort::Known => {
                idxs.sort_by(|&ai, &bi| {
                    let ka = effective_known(&books[ai]).unwrap_or(-1.0);
                    let kb = effective_known(&books[bi]).unwrap_or(-1.0);
                    apply_dir(ka.total_cmp(&kb))
                });
            }
            LibrarySort::Difficulty => {
                idxs.sort_by(|&ai, &bi| {
                    apply_dir(
                        diff_rank(effective_diff(&books[ai]))
                            .cmp(&diff_rank(effective_diff(&books[bi]))),
                    )
                });
            }
            LibrarySort::Style => {
                idxs.sort_by(|&ai, &bi| {
                    let sa = vocab_stats
                        .and_then(|s| s.style_scores.get(&books[ai].id).copied())
                        .unwrap_or(-1.0);
                    let sb = vocab_stats
                        .and_then(|s| s.style_scores.get(&books[bi].id).copied())
                        .unwrap_or(-1.0);
                    apply_dir(sa.total_cmp(&sb))
                });
            }
            LibrarySort::EstTime => {
                idxs.sort_by(|&ai, &bi| {
                    apply_dir(
                        books[ai]
                            .est_minutes_left
                            .total_cmp(&books[bi].est_minutes_left),
                    )
                });
            }
            LibrarySort::MarkedRead => {
                idxs.sort_by(|&ai, &bi| cmp_marked_read(&books[ai], &books[bi], asc));
            }
            LibrarySort::Custom(fid) => {
                idxs.sort_by(|&ai, &bi| apply_dir(custom_cmp(&books[ai], &books[bi], fid)));
            }
        }
        *c.borrow_mut() = Some((filter_cache_key, idxs.clone()));
        idxs
    });
    let filtered: Vec<&BookRow> = filtered_indices
        .into_iter()
        .filter_map(|i| books.get(i))
        .collect();

    let search_bar = app.lib_search.update(cx, |input, cx| {
        input.render_with_theme(th, window, cx).into_any_element()
    });

    let filter_chip = |id: &'static str, label: &'static str, target: Option<Difficulty>| {
        let active = app.library_diff_filter == target;
        let bg = if active {
            with_alpha(th.mauve, if th.dark { 0.20 } else { 0.14 })
        } else {
            th.card_bg
        };
        let border = if active {
            with_alpha(th.mauve, 0.45)
        } else {
            th.card_border
        };
        let fg = if active { th.mauve_ink } else { th.subtext1 };
        let desc = match target {
            None => "Show books of all difficulty bands",
            Some(Difficulty::Easy) => "Easy (98%+ known) — smooth extensive reading",
            Some(Difficulty::Moderate) => "Moderate (95–98% known) — ideal comfort zone",
            Some(Difficulty::Challenging) => "Challenging (90–95% known) — frequent lookups",
            Some(Difficulty::Hard) => "Hard (80–90% known) — intensive reading / pre-study",
            Some(Difficulty::VeryHard) => "Very hard (<80% known) — heavy unknown vocabulary",
        };
        div()
            .id(id)
            .px(th.sz(10.0))
            .py(th.sz(5.0))
            .rounded_full()
            .bg(bg)
            .border_1()
            .border_color(border)
            .cursor(CursorStyle::PointingHand)
            .tooltip(tip(desc, th.dark))
            .text_size(gpui::rems(12.0 / 16.0))
            .whitespace_nowrap()
            .font_weight(if active {
                FontWeight::SEMIBOLD
            } else {
                FontWeight::MEDIUM
            })
            .text_color(fg)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.library_diff_filter = target;
                cx.notify();
            }))
            .child(label)
    };

    let controls = div()
        .flex()
        .items_center()
        .justify_between()
        .flex_wrap()
        .gap(px(12.0))
        .pb(px(16.0))
        .child(
            div()
                .flex()
                .items_center()
                .flex_wrap()
                .gap(px(8.0))
                .child(div().w(th.sz(240.0)).child(search_bar))
                .child(filter_chip("flt-all", "All", None))
                .child(filter_chip("flt-easy", "Easy", Some(Difficulty::Easy)))
                .child(filter_chip(
                    "flt-mod",
                    "Moderate",
                    Some(Difficulty::Moderate),
                ))
                .child(filter_chip(
                    "flt-chal",
                    "Challenging",
                    Some(Difficulty::Challenging),
                ))
                .child(filter_chip("flt-hard", "Hard", Some(Difficulty::Hard)))
                .child(filter_chip(
                    "flt-vhard",
                    "Very hard",
                    Some(Difficulty::VeryHard),
                )),
        )
        .child(
            div().flex().items_center().gap(px(8.0)).child(
                button(
                    "lib-cols-btn",
                    "Columns",
                    Some(Icon::Columns),
                    if app.lib_columns_open {
                        ButtonVariant::Primary
                    } else {
                        ButtonVariant::Secondary
                    },
                    false,
                    th,
                )
                .h(th.sz(28.0))
                .px(th.sz(10.0))
                .text_size(gpui::rems(12.0 / 16.0))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.lib_columns_open = !this.lib_columns_open;
                    cx.notify();
                })),
            ),
        );

    let show_progress = app.store.columns.is_shown(HistCol::Progress);
    let show_time_read = app.store.columns.is_shown(HistCol::TimeRead);
    let show_unique = app.store.columns.is_shown(HistCol::Unique);
    let active_fields: Vec<Field> = app
        .store
        .columns
        .fields
        .iter()
        .filter(|f| app.store.columns.is_shown(HistCol::Field(f.id)))
        .cloned()
        .collect();

    let columns_drawer = if app.lib_columns_open {
        let new_col_input = app.lib_new_col_input.update(cx, |input, cx| {
            input.render_with_theme(th, window, cx).into_any_element()
        });
        let toggle_col = |id: &'static str, lbl: &'static str, col: HistCol, on: bool| {
            button(
                id,
                lbl,
                if on { Some(Icon::Check) } else { None },
                if on {
                    ButtonVariant::Primary
                } else {
                    ButtonVariant::Secondary
                },
                false,
                th,
            )
            .h(th.sz(26.0))
            .px(th.sz(9.0))
            .text_size(gpui::rems(11.5 / 16.0))
            .on_click(cx.listener(move |this, _, _, cx| {
                if this.store.columns.is_shown(col) {
                    if col.is_stat() {
                        this.store.columns.remove_stat(col);
                    } else if let Some((_, shown)) =
                        this.store.columns.order.iter_mut().find(|(c, _)| *c == col)
                    {
                        *shown = false;
                    }
                } else if col.is_stat() {
                    this.store.columns.add_stat(col);
                } else if let Some((_, shown)) =
                    this.store.columns.order.iter_mut().find(|(c, _)| *c == col)
                {
                    *shown = true;
                }
                let _ = this.store.columns.save();
                cx.notify();
            }))
        };

        let mut custom_chips = div().flex().items_center().flex_wrap().gap(px(6.0));
        for (fi, f) in app.store.columns.fields.iter().enumerate() {
            let fid = f.id;
            let on = app.store.columns.is_shown(HistCol::Field(fid));
            let fname = f.name.clone();
            custom_chips = custom_chips.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(2.0))
                    .rounded(px(7.0))
                    .bg(if on {
                        with_alpha(th.mauve, if th.dark { 0.22 } else { 0.14 })
                    } else {
                        th.mantle
                    })
                    .border_1()
                    .border_color(if on { th.mauve } else { th.hairline })
                    .child(
                        div()
                            .id(("col-cust-tog", fi))
                            .px(px(8.0))
                            .py(px(4.0))
                            .cursor(CursorStyle::PointingHand)
                            .text_size(gpui::rems(11.5 / 16.0))
                            .font_weight(if on {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::MEDIUM
                            })
                            .text_color(if on { th.mauve_ink } else { th.subtext1 })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some((_, shown)) = this
                                    .store
                                    .columns
                                    .order
                                    .iter_mut()
                                    .find(|(c, _)| *c == HistCol::Field(fid))
                                {
                                    *shown = !*shown;
                                } else {
                                    this.store.columns.order.push((HistCol::Field(fid), true));
                                }
                                let _ = this.store.columns.save();
                                cx.notify();
                            }))
                            .child(format!("{fname} ({})", f.ty.label())),
                    )
                    .child(
                        div()
                            .id(("col-cust-del", fi))
                            .px(px(6.0))
                            .py(px(4.0))
                            .cursor(CursorStyle::PointingHand)
                            .text_size(gpui::rems(11.0 / 16.0))
                            .text_color(th.muted)
                            .hover(|s| s.text_color(th.red_ink))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.store.columns.delete_field(fid);
                                let _ = this.store.columns.save();
                                if this
                                    .lib_editing_cell
                                    .as_ref()
                                    .is_some_and(|(_, f)| *f == fid)
                                {
                                    this.lib_editing_cell = None;
                                }
                                this.push_toast("Deleted custom column", cx);
                            }))
                            .child("×"),
                    ),
            );
        }

        let mut type_seg = segmented_track(th);
        for (ti, &ft) in FieldType::ALL.iter().enumerate() {
            let lbl = match ft {
                FieldType::Text => "Text",
                FieldType::Number => "Number",
                FieldType::YesNo => "Yes/No",
                FieldType::Rating => "Rating ★",
                FieldType::Date => "Date",
            };
            type_seg = type_seg.child(
                segmented_item(("col-ft", ti), lbl, app.lib_new_col_type == ft, th).on_click(
                    cx.listener(move |this, _, _, cx| {
                        this.lib_new_col_type = ft;
                        cx.notify();
                    }),
                ),
            );
        }

        Some(
            card(th)
                .mb(px(12.0))
                .p(px(14.0))
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .flex_wrap()
                        .gap(px(8.0))
                        .child(kicker(
                            "STAT & CUSTOM COLUMNS (library-columns.json)",
                            th.muted,
                        ))
                        .child(toggle_col(
                            "col-prog",
                            "Progress %",
                            HistCol::Progress,
                            show_progress,
                        ))
                        .child(toggle_col(
                            "col-uniq",
                            "Unique words",
                            HistCol::Unique,
                            show_unique,
                        ))
                        .child(toggle_col(
                            "col-tread",
                            "Time read",
                            HistCol::TimeRead,
                            show_time_read,
                        ))
                        .when(!app.store.columns.widths.is_empty(), |d| {
                            d.child(
                                button(
                                    "col-reset-widths",
                                    "Reset widths",
                                    Some(Icon::ArrowCounterClockwise),
                                    ButtonVariant::Ghost,
                                    false,
                                    th,
                                )
                                .h(th.sz(26.0))
                                .px(th.sz(9.0))
                                .text_size(gpui::rems(11.5 / 16.0))
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.store.columns.widths.clear();
                                        let _ = this.store.columns.save();
                                        this.push_toast("Reset column widths to default", cx);
                                    },
                                )),
                            )
                        }),
                )
                .when(!app.store.columns.fields.is_empty(), |d| {
                    d.child(custom_chips)
                })
                .child(
                    div()
                        .pt(px(8.0))
                        .border_t_1()
                        .border_color(with_alpha(th.hairline, 0.5))
                        .flex()
                        .items_center()
                        .flex_wrap()
                        .gap(px(8.0))
                        .child(
                            div()
                                .w(th.sz(260.0))
                                .min_w(th.sz(220.0))
                                .child(new_col_input),
                        )
                        .child(type_seg)
                        .child(
                            button(
                                "col-add-custom",
                                "+ Add column",
                                None,
                                ButtonVariant::Primary,
                                false,
                                th,
                            )
                            .h(th.sz(28.0))
                            .px(th.sz(10.0))
                            .text_size(gpui::rems(11.5 / 16.0))
                            .on_click(cx.listener(
                                |this, _, win, cx| {
                                    let name =
                                        this.lib_new_col_input.read(cx).value.trim().to_owned();
                                    if name.is_empty() {
                                        this.push_toast("Enter a column name first", cx);
                                        return;
                                    }
                                    if !this.store.columns.name_free(&name, None) {
                                        this.push_toast(
                                            "A column with that name already exists",
                                            cx,
                                        );
                                        return;
                                    }
                                    this.store.columns.add_field(&name, this.lib_new_col_type);
                                    let _ = this.store.columns.save();
                                    this.lib_new_col_input.update(cx, |i, cx| i.clear(win, cx));
                                    this.push_toast(format!("Added custom column “{name}”"), cx);
                                },
                            )),
                        ),
                ),
        )
    } else {
        None
    };

    let bulk_bar = if !app.lib_selected_ids.is_empty() {
        let sel_n = app.lib_selected_ids.len();
        Some(
            card(th)
                .mb(px(12.0))
                .px(px(14.0))
                .py(px(9.0))
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(th.sz(8.0))
                .child(
                    div()
                        .text_size(gpui::rems(12.5 / 16.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(th.mauve_ink)
                        .child(format!("{sel_n} book(s) selected")),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            button(
                                "bulk-mark-read",
                                "Mark read",
                                Some(Icon::Check),
                                ButtonVariant::Primary,
                                false,
                                th,
                            )
                            .h(th.sz(26.0))
                            .px(th.sz(10.0))
                            .text_size(gpui::rems(11.5 / 16.0))
                            .on_click(cx.listener(|this, _, _, cx| {
                                let ids: Vec<String> =
                                    this.lib_selected_ids.iter().cloned().collect();
                                let mut n = 0usize;
                                for id in ids {
                                    if let Some(b) = this.store.books.iter().find(|b| b.id == id)
                                        && !b.marked_read
                                    {
                                        this.toggle_book_read(&id);
                                        n += 1;
                                    }
                                }
                                this.lib_selected_ids.clear();
                                this.trigger_library_recompute(cx);
                                this.push_toast(format!("Marked {n} book(s) read"), cx);
                            })),
                        )
                        .child(
                            button(
                                "bulk-unmark",
                                "Unmark read",
                                None,
                                ButtonVariant::Secondary,
                                false,
                                th,
                            )
                            .h(th.sz(26.0))
                            .px(th.sz(10.0))
                            .text_size(gpui::rems(11.5 / 16.0))
                            .on_click(cx.listener(|this, _, _, cx| {
                                let ids: Vec<String> =
                                    this.lib_selected_ids.iter().cloned().collect();
                                let mut n = 0usize;
                                for id in ids {
                                    if let Some(b) = this.store.books.iter().find(|b| b.id == id)
                                        && b.marked_read
                                    {
                                        this.toggle_book_read(&id);
                                        n += 1;
                                    }
                                }
                                this.lib_selected_ids.clear();
                                this.trigger_library_recompute(cx);
                                this.push_toast(format!("Unmarked {n} book(s)"), cx);
                            })),
                        )
                        .child(
                            button(
                                "bulk-delete",
                                "Delete",
                                Some(Icon::Trash),
                                ButtonVariant::Danger,
                                false,
                                th,
                            )
                            .h(th.sz(26.0))
                            .px(th.sz(10.0))
                            .text_size(gpui::rems(11.5 / 16.0))
                            .on_click(cx.listener(|this, _, _, cx| {
                                let ids = this.lib_selected_ids.clone();
                                this.request_remove_books_from_library(&ids, cx);
                            })),
                        )
                        .child(
                            button("bulk-clear", "Clear", None, ButtonVariant::Ghost, false, th)
                                .h(th.sz(26.0))
                                .px(th.sz(8.0))
                                .text_size(gpui::rems(11.5 / 16.0))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.lib_selected_ids.clear();
                                    cx.notify();
                                })),
                        ),
                ),
        )
    } else {
        None
    };

    if filtered.is_empty() {
        return div()
            .w_full()
            .flex()
            .flex_col()
            .child(controls)
            .when_some(columns_drawer, |d, dr| d.child(dr))
            .when_some(bulk_bar, |d, bar| d.child(bar))
            .child(
                card(th)
                    .p(px(36.0))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(10.0))
                    .child(
                        div()
                            .text_size(gpui::rems(15.0 / 16.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(th.text)
                            .child("No books match this filter"),
                    )
                    .child(
                        div()
                            .text_size(gpui::rems(13.0 / 16.0))
                            .text_color(th.muted)
                            .child(
                                "Clear the search or difficulty filter, switch language, or add books.",
                            ),
                    ),
            );
    }

    let col_w = |col: HistCol, custom_ty: Option<FieldType>| -> f32 {
        let (def, min_w, max_w) = lib_col_width_bounds(col, custom_ty);
        app.store
            .columns
            .widths
            .get(&col)
            .copied()
            .map(|w| w.clamp(min_w, max_w))
            .unwrap_or(def)
    };
    let w_len = col_w(HistCol::Chars, None);
    let w_uniq = col_w(HistCol::Unique, None);
    let w_prog = col_w(HistCol::Progress, None);
    let w_tread = col_w(HistCol::TimeRead, None);
    let w_known = col_w(HistCol::Known, None);
    let w_diff = col_w(HistCol::Difficulty, None);
    let w_style = col_w(HistCol::Style, None);
    let custom_ws: Vec<f32> = active_fields
        .iter()
        .map(|f| col_w(HistCol::Field(f.id), Some(f.ty)))
        .collect();
    let w_est = col_w(HistCol::Time, None);
    let w_read = col_w(HistCol::Read, None);
    let w_actions = if cfg!(feature = "lastingtales") {
        108.0_f32
    } else {
        74.0_f32
    };

    let other_cols_base = 28.0
        + w_len
        + if show_unique { w_uniq } else { 0.0 }
        + if show_progress { w_prog } else { 0.0 }
        + if show_time_read { w_tread } else { 0.0 }
        + w_known
        + w_diff
        + if style_on { w_style } else { 0.0 }
        + custom_ws.iter().sum::<f32>()
        + w_est
        + w_read
        + w_actions;

    let scale = th.ui_scale.max(0.5);
    let viewport_w = f32::from(window.viewport_size().width);
    let inner_row_base = ((viewport_w - 56.0 - 2.0 - 32.0 * scale).max(0.0)) / scale;
    let auto_book_base = (inner_row_base - other_cols_base).max(200.0);
    let explicit_book_base: Option<f32> = app
        .store
        .columns
        .widths
        .get(&HistCol::Title)
        .copied()
        .map(|w| {
            let (_, min_w, max_w) = lib_col_width_bounds(HistCol::Title, None);
            w.clamp(min_w, max_w)
        })
        .or_else(|| app.lib_col_resize_drag.and_then(|d| d.frozen_title_width));
    let book_start_base = explicit_book_base.unwrap_or(auto_book_base);

    let dragging_divider = app.lib_col_resize_drag.map(|d| d.col);
    let active_divider = dragging_divider.or(app.lib_hovered_col_divider);
    let title_has_explicit_w = app.store.columns.widths.contains_key(&HistCol::Title);

    let header_divider = |id: gpui::ElementId,
                          col: HistCol,
                          start_w: f32,
                          custom_ty: Option<FieldType>,
                          cx: &mut Context<YeduApp>| {
        let (_, min_w, max_w) = lib_col_width_bounds(col, custom_ty);
        let is_dragging = dragging_divider == Some(col);
        let is_active = active_divider == Some(col);
        let freeze_title = if col == HistCol::Title || title_has_explicit_w {
            None
        } else {
            Some(auto_book_base)
        };
        let mut handle = div()
            .id(id)
            .absolute()
            .top_0()
            .bottom_0()
            .left(px(-6.0))
            .w(px(12.0))
            .cursor(CursorStyle::ResizeLeftRight)
            .flex()
            .items_center()
            .justify_center()
            .on_hover(cx.listener(move |this, is_hov: &bool, _, cx| {
                if *is_hov {
                    if this.lib_hovered_col_divider != Some(col) {
                        this.lib_hovered_col_divider = Some(col);
                        cx.notify();
                    }
                } else if this.lib_hovered_col_divider == Some(col) {
                    this.lib_hovered_col_divider = None;
                    cx.notify();
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, ev: &gpui::MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    window.prevent_default();
                    if ev.click_count >= 2 {
                        if this.store.columns.widths.remove(&col).is_some() {
                            let _ = this.store.columns.save();
                        }
                        this.lib_col_resize_drag = None;
                        cx.notify();
                        return;
                    }
                    this.begin_lib_col_resize(
                        LibColResizeDrag {
                            col,
                            start_mouse_x: f32::from(ev.position.x),
                            start_width: start_w,
                            min_width: min_w,
                            max_width: max_w,
                            frozen_title_width: freeze_title,
                            moved: false,
                        },
                        cx,
                    );
                }),
            )
            .on_click(|_, _, cx| cx.stop_propagation());

        if dragging_divider.is_none() {
            handle = handle.tooltip(tip("Drag to resize · Double-click to reset", th.dark));
        }

        if is_active {
            handle = handle.child(div().w(px(2.0)).h_full().bg(if is_dragging {
                th.mauve
            } else {
                with_alpha(th.mauve, 0.80)
            }));
        }

        handle
    };

    let header_cell_with_divider = |width: f32,
                                    prev: (HistCol, f32, Option<FieldType>),
                                    div_id: gpui::ElementId,
                                    inner: gpui::AnyElement,
                                    cx: &mut Context<YeduApp>| {
        div()
            .relative()
            .w(th.sz(width))
            .flex_shrink_0()
            .flex()
            .child(inner)
            .child(header_divider(div_id, prev.0, prev.1, prev.2, cx))
    };

    let sort_col_header = |id: gpui::ElementId,
                           label: String,
                           target: LibrarySort,
                           default_asc: bool,
                           right_align: bool,
                           cx: &mut Context<YeduApp>| {
        let active = app.library_sort == target;
        let text = if active {
            format!("{label} {}", if app.library_sort_asc { "▲" } else { "▼" })
        } else {
            label
        };
        let fg = if active { th.mauve_ink } else { th.muted };
        let hover_fg = th.text;
        let mut h = div()
            .id(id)
            .flex()
            .items_center()
            .py(th.sz(10.0))
            .overflow_hidden()
            .cursor(CursorStyle::PointingHand)
            .text_color(fg)
            .hover(move |s| s.text_color(hover_fg))
            .on_click(cx.listener(move |this, _, _, cx| {
                if this.library_sort == target {
                    this.library_sort_asc = !this.library_sort_asc;
                } else {
                    this.library_sort = target;
                    this.library_sort_asc = default_asc;
                }
                cx.notify();
            }))
            .child(div().min_w_0().truncate().child(text));
        if right_align {
            h = h.justify_end();
        }
        h
    };

    let mut book_header = sort_col_header(
        "lib-sort-book".into(),
        "BOOK".to_owned(),
        LibrarySort::Title,
        true,
        false,
        cx,
    )
    .pr(th.sz(12.0));
    book_header = if let Some(bw) = explicit_book_base {
        book_header.w(th.sz(bw)).flex_shrink_0()
    } else {
        book_header.flex_1().min_w(th.sz(200.0))
    };

    let mut prev_col: (HistCol, f32, Option<FieldType>) = (HistCol::Title, book_start_base, None);
    let mut header_row = div()
        .flex()
        .px(th.sz(16.0))
        .bg(with_alpha(th.mantle, 0.72))
        .border_b_1()
        .border_color(th.hairline)
        .text_size(gpui::rems(11.0 / 16.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(th.muted)
        .child(div().w(th.sz(28.0)).flex_shrink_0())
        .child(book_header)
        .child(header_cell_with_divider(
            w_len,
            prev_col,
            "lib-div-book".into(),
            sort_col_header(
                "lib-sort-length".into(),
                "LENGTH".to_owned(),
                LibrarySort::Length,
                true,
                true,
                cx,
            )
            .flex_1()
            .min_w_0()
            .into_any_element(),
            cx,
        ));
    prev_col = (HistCol::Chars, w_len, None);
    if show_unique {
        header_row = header_row.child(header_cell_with_divider(
            w_uniq,
            prev_col,
            "lib-div-unique-l".into(),
            sort_col_header(
                "lib-sort-unique".into(),
                "UNIQUE".to_owned(),
                LibrarySort::UniqueWords,
                false,
                true,
                cx,
            )
            .flex_1()
            .min_w_0()
            .into_any_element(),
            cx,
        ));
        prev_col = (HistCol::Unique, w_uniq, None);
    }
    if show_progress {
        header_row = header_row.child(header_cell_with_divider(
            w_prog,
            prev_col,
            "lib-div-prog-l".into(),
            sort_col_header(
                "lib-sort-progress".into(),
                "PROGRESS".to_owned(),
                LibrarySort::Progress,
                false,
                true,
                cx,
            )
            .flex_1()
            .min_w_0()
            .into_any_element(),
            cx,
        ));
        prev_col = (HistCol::Progress, w_prog, None);
    }
    if show_time_read {
        header_row = header_row.child(header_cell_with_divider(
            w_tread,
            prev_col,
            "lib-div-tread-l".into(),
            sort_col_header(
                "lib-sort-read".into(),
                "TIME READ".to_owned(),
                LibrarySort::TimeRead,
                false,
                true,
                cx,
            )
            .flex_1()
            .min_w_0()
            .into_any_element(),
            cx,
        ));
        prev_col = (HistCol::TimeRead, w_tread, None);
    }
    header_row = header_row.child(header_cell_with_divider(
        w_known,
        prev_col,
        "lib-div-known-l".into(),
        sort_col_header(
            "lib-sort-known".into(),
            "KNOWN".to_owned(),
            LibrarySort::Known,
            false,
            false,
            cx,
        )
        .flex_1()
        .min_w_0()
        .pl(th.sz(14.0))
        .into_any_element(),
        cx,
    ));
    prev_col = (HistCol::Known, w_known, None);
    header_row = header_row.child(header_cell_with_divider(
        w_diff,
        prev_col,
        "lib-div-diff-l".into(),
        sort_col_header(
            "lib-sort-diff".into(),
            "DIFFICULTY".to_owned(),
            LibrarySort::Difficulty,
            true,
            false,
            cx,
        )
        .flex_1()
        .min_w_0()
        .pl(th.sz(6.0))
        .into_any_element(),
        cx,
    ));
    prev_col = (HistCol::Difficulty, w_diff, None);
    if style_on {
        header_row = header_row.child(header_cell_with_divider(
            w_style,
            prev_col,
            "lib-div-style-l".into(),
            sort_col_header(
                "lib-sort-style".into(),
                "STYLE".to_owned(),
                LibrarySort::Style,
                true,
                true,
                cx,
            )
            .flex_1()
            .min_w_0()
            .into_any_element(),
            cx,
        ));
        prev_col = (HistCol::Style, w_style, None);
    }
    for (fi, f) in active_fields.iter().enumerate() {
        let default_asc = matches!(f.ty, FieldType::Text | FieldType::Date);
        let cw = custom_ws[fi];
        header_row = header_row.child(header_cell_with_divider(
            cw,
            prev_col,
            ("lib-div-cf-l", fi).into(),
            sort_col_header(
                ("lib-sort-cf", fi).into(),
                f.name.to_uppercase(),
                LibrarySort::Custom(f.id),
                default_asc,
                false,
                cx,
            )
            .flex_1()
            .min_w_0()
            .pl(th.sz(14.0))
            .pr(th.sz(6.0))
            .into_any_element(),
            cx,
        ));
        prev_col = (HistCol::Field(f.id), cw, Some(f.ty));
    }
    header_row = header_row.child(header_cell_with_divider(
        w_est,
        prev_col,
        "lib-div-est-l".into(),
        sort_col_header(
            "lib-sort-est".into(),
            "EST. TIME".to_owned(),
            LibrarySort::EstTime,
            true,
            true,
            cx,
        )
        .flex_1()
        .min_w_0()
        .into_any_element(),
        cx,
    ));
    prev_col = (HistCol::Time, w_est, None);
    header_row = header_row.child(header_cell_with_divider(
        w_read,
        prev_col,
        "lib-div-read-l".into(),
        sort_col_header(
            "lib-sort-marked-read".into(),
            "READ".to_owned(),
            LibrarySort::MarkedRead,
            false,
            false,
            cx,
        )
        .flex_1()
        .min_w_0()
        .pl(th.sz(10.0))
        .justify_center()
        .tooltip(tip("Sort by marked-as-read status", th.dark))
        .into_any_element(),
        cx,
    ));
    prev_col = (HistCol::Read, w_read, None);
    header_row = header_row.child(header_cell_with_divider(
        w_actions,
        prev_col,
        "lib-div-actions-l".into(),
        div()
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            .py(th.sz(10.0))
            .pl(th.sz(8.0))
            .flex()
            .items_center()
            .justify_end()
            .child(div().min_w_0().truncate().child("ACTIONS"))
            .into_any_element(),
        cx,
    ));

    let row_guide = |col: HistCol| -> Option<Div> {
        if active_divider != Some(col) {
            return None;
        }
        let is_dragging = dragging_divider == Some(col);
        let pad_y = (10.0 * scale).round();
        let cover_h = (48.0 * scale).round();
        Some(
            div()
                .relative()
                .w(px(0.0))
                .h(px(cover_h))
                .flex_shrink_0()
                .child(
                    div()
                        .absolute()
                        .top(px(-pad_y))
                        .bottom(px(-(pad_y + 1.0)))
                        .left(px(if is_dragging { -1.0 } else { -0.5 }))
                        .w(px(if is_dragging { 2.0 } else { 1.0 }))
                        .bg(with_alpha(th.mauve, if is_dragging { 0.45 } else { 0.24 })),
                ),
        )
    };

    let mut table = div().min_w_full().flex().flex_col().child(header_row);
    let limit = app.lib_books_limit.max(200);

    for (idx, book) in filtered.iter().take(limit).enumerate() {
        let id_open = book.id.clone();
        let id_read = book.id.clone();
        #[cfg(feature = "lastingtales")]
        let id_lt = book.id.clone();
        let id_mark = book.id.clone();
        let id_sel = book.id.clone();
        let id_del = book.id.clone();
        let id_ctx = book.id.clone();
        let is_selected = app.lib_selected_ids.contains(&book.id);
        let cover_img = app.store.cover_for(&book.id).map(|c| c.image.clone());
        let accent = book_fallback_accent(&book.id, th);
        let hover_bg = with_alpha(th.surface0, if th.dark { 0.48 } else { 0.42 });
        let known_p = effective_known(book);
        let diff = effective_diff(book);
        let style_score = vocab_stats.and_then(|s| s.style_scores.get(&book.id).copied());

        let known_cell = if let Some(k) = known_p {
            div()
                .w(th.sz(w_known))
                .flex_shrink_0()
                .overflow_hidden()
                .pl(th.sz(14.0))
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(
                    div()
                        .text_size(gpui::rems(12.5 / 16.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(th.text)
                        .truncate()
                        .child(format!("{k:.1}%")),
                )
                .child(progress_bar((k / 100.0) as f32, 4.0, th.blue, th.mauve, th))
        } else {
            div()
                .w(th.sz(w_known))
                .flex_shrink_0()
                .overflow_hidden()
                .pl(th.sz(14.0))
                .text_size(gpui::rems(12.5 / 16.0))
                .text_color(th.muted)
                .child("—")
        };

        let mark_hover = if book.marked_read {
            with_alpha(th.green, 0.30)
        } else {
            th.hover_fill
        };
        let read_pill = div()
            .id(("lib-mark-read", idx))
            .w(th.sz(28.0))
            .h(th.sz(28.0))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(7.0))
            .cursor(CursorStyle::PointingHand)
            .bg(if book.marked_read {
                with_alpha(th.green, 0.20)
            } else {
                with_alpha(th.surface0, 0.55)
            })
            .border_1()
            .border_color(if book.marked_read {
                with_alpha(th.green, 0.45)
            } else {
                th.hairline
            })
            .hover(move |s| s.bg(mark_hover))
            .tooltip(tip(
                if book.marked_read {
                    "Marked as read — click to unmark"
                } else {
                    "Mark as read — adds this book's frequent words to known vocabulary"
                },
                th.dark,
            ))
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                if let Some((title, now_read)) = this.toggle_book_read(&id_mark) {
                    this.trigger_library_recompute(cx);
                    this.push_toast(
                        if now_read {
                            format!("Marked “{title}” as read")
                        } else {
                            format!("Unmarked “{title}”")
                        },
                        cx,
                    );
                }
            }))
            .child(icon(
                Icon::Check,
                14.0,
                book.marked_read,
                if book.marked_read {
                    th.green_ink
                } else {
                    th.muted
                },
            ));

        let sel_box = div()
            .id(("lib-sel", idx))
            .w(th.sz(28.0))
            .flex_shrink_0()
            .flex()
            .items_center()
            .cursor(CursorStyle::PointingHand)
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                if !this.lib_selected_ids.remove(&id_sel) {
                    this.lib_selected_ids.insert(id_sel.clone());
                }
                cx.notify();
            }))
            .child(
                div()
                    .w(th.sz(16.0))
                    .h(th.sz(16.0))
                    .rounded(px(4.0))
                    .bg(if is_selected {
                        th.mauve
                    } else {
                        with_alpha(th.surface0, 0.7)
                    })
                    .border_1()
                    .border_color(if is_selected { th.mauve } else { th.hairline })
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(is_selected, |d| {
                        d.child(icon(Icon::Check, 10.0, true, th.on_accent))
                    }),
            );

        let mut meta_parts = Vec::with_capacity(3);
        if !book.format.is_empty() {
            meta_parts.push(book.format.clone());
        }
        if !book.variant.is_empty() {
            meta_parts.push(book.variant.clone());
        }
        if book.words_unique > 0 {
            meta_parts.push(format!("{} unique words", fmt_int(book.words_unique)));
        }
        let meta_line = meta_parts.join(" · ");

        let mut book_cell = div()
            .id(("lib-book-open", idx))
            .overflow_hidden()
            .pr(th.sz(12.0))
            .flex()
            .items_center()
            .gap(th.sz(12.0))
            .cursor(CursorStyle::PointingHand)
            .tooltip(tip(
                "Click to view book details & vocabulary analysis",
                th.dark,
            ))
            .child(book_cover(
                &book.title,
                cover_img,
                accent,
                (34.0 * th.ui_scale).round(),
                (48.0 * th.ui_scale).round(),
                false,
                th,
            ))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .gap(px(3.0))
                    .child(
                        div()
                            .when_some(
                                (!book.korean)
                                    .then(|| app.chinese_ui_font_family())
                                    .flatten(),
                                |d, f| d.font_family(f),
                            )
                            .text_size(gpui::rems(13.5 / 16.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(th.text)
                            .truncate()
                            .child(book.title.clone()),
                    )
                    .child(
                        div()
                            .text_size(gpui::rems(11.5 / 16.0))
                            .text_color(th.muted)
                            .truncate()
                            .child(meta_line),
                    ),
            );
        book_cell = if let Some(bw) = explicit_book_base {
            book_cell.w(th.sz(bw)).flex_shrink_0()
        } else {
            book_cell.flex_1().min_w(th.sz(200.0))
        };

        let mut row = div()
            .id(("lib-book-row", idx))
            .flex()
            .items_center()
            .px(th.sz(16.0))
            .py(th.sz(10.0))
            .border_b_1()
            .border_color(with_alpha(th.hairline, 0.55))
            .cursor(CursorStyle::PointingHand)
            .hover(move |s| s.bg(hover_bg))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    this.home_cover_menu = Some(HomeCoverMenu {
                        book_id: id_ctx.clone(),
                        position: ev.position,
                    });
                    cx.notify();
                }),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.open_book_in_analysis(&id_open, cx);
            }))
            .child(sel_box)
            .child(book_cell)
            .when_some(row_guide(HistCol::Title), |r, g| r.child(g))
            .child(
                div()
                    .w(th.sz(w_len))
                    .flex_shrink_0()
                    .overflow_hidden()
                    .text_right()
                    .text_size(gpui::rems(12.5 / 16.0))
                    .text_color(th.subtext1)
                    .truncate()
                    .child(fmt_int(book.han_total)),
            )
            .when_some(row_guide(HistCol::Chars), |r, g| r.child(g));
        if show_unique {
            row = row
                .child(
                    div()
                        .w(th.sz(w_uniq))
                        .flex_shrink_0()
                        .overflow_hidden()
                        .text_right()
                        .text_size(gpui::rems(12.0 / 16.0))
                        .text_color(th.subtext1)
                        .truncate()
                        .child(fmt_int(book.words_unique)),
                )
                .when_some(row_guide(HistCol::Unique), |r, g| r.child(g));
        }
        if show_progress {
            let completed = book.is_completed();
            row = row
                .child(
                    div()
                        .w(th.sz(w_prog))
                        .flex_shrink_0()
                        .overflow_hidden()
                        .text_right()
                        .text_size(gpui::rems(12.0 / 16.0))
                        .text_color(if completed { th.green_ink } else { th.subtext1 })
                        .truncate()
                        .child(if completed {
                            "100%".to_owned()
                        } else if book.progress > 0.0 && book.progress < 0.01 {
                            "<1%".to_owned()
                        } else if book.progress > 0.0 {
                            format!("{:.0}%", book.progress * 100.0)
                        } else {
                            "—".to_owned()
                        }),
                )
                .when_some(row_guide(HistCol::Progress), |r, g| r.child(g));
        }
        if show_time_read {
            row = row
                .child(
                    div()
                        .w(th.sz(w_tread))
                        .flex_shrink_0()
                        .overflow_hidden()
                        .text_right()
                        .text_size(gpui::rems(12.0 / 16.0))
                        .text_color(th.muted)
                        .truncate()
                        .child(if book.read_secs > 30.0 {
                            fmt_duration(book.read_secs)
                        } else {
                            "—".to_owned()
                        }),
                )
                .when_some(row_guide(HistCol::TimeRead), |r, g| r.child(g));
        }
        row = row
            .child(known_cell)
            .when_some(row_guide(HistCol::Known), |r, g| r.child(g))
            .child(
                div()
                    .w(th.sz(w_diff))
                    .flex_shrink_0()
                    .overflow_hidden()
                    .pl(th.sz(6.0))
                    .flex()
                    .items_center()
                    .when_some(diff, |d, dval| d.child(difficulty_pill(dval, th))),
            )
            .when_some(row_guide(HistCol::Difficulty), |r, g| r.child(g));

        if style_on {
            row = row
                .child(
                    div()
                        .id(("lib-style", idx))
                        .w(th.sz(w_style))
                        .flex_shrink_0()
                        .overflow_hidden()
                        .text_right()
                        .text_size(gpui::rems(12.5 / 16.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(th.subtext1)
                        .truncate()
                        .tooltip(tip(
                            match style_score {
                                Some(s) => format!(
                                    "AI prose style rating: {s:.2} / 9 (1 = plain spoken, 9 = near classical; typical 5.95)"
                                ),
                                None => "Not yet rated — rate unrated books under Settings → Analysis".to_owned(),
                            },
                            th.dark,
                        ))
                        .child(
                            style_score
                                .map(|s| format!("{s:.1}"))
                                .unwrap_or_else(|| "—".to_owned()),
                        ),
                )
                .when_some(row_guide(HistCol::Style), |r, g| r.child(g));
        }

        for (fi, f) in active_fields.iter().enumerate() {
            let fid = f.id;
            let bid = book.id.clone();
            let val = app.store.columns.value(&book.id, fid).cloned();
            let cell_id = idx * 64 + fi;
            let is_editing = app
                .lib_editing_cell
                .as_ref()
                .is_some_and(|(b, id)| b == &book.id && *id == fid);

            let col_w = th.sz(custom_ws[fi]);
            let cell: gpui::AnyElement = match f.ty {
                FieldType::YesNo => {
                    let yes = matches!(val, Some(ColValue::Yes(true)));
                    div()
                        .id(("lib-cf-yn", cell_id))
                        .w(col_w)
                        .flex_shrink_0()
                        .overflow_hidden()
                        .pl(th.sz(14.0))
                        .pr(th.sz(6.0))
                        .cursor(CursorStyle::PointingHand)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            let next = if yes { None } else { Some(ColValue::Yes(true)) };
                            this.store.columns.set_value(&bid, fid, next);
                            let _ = this.store.columns.save();
                            cx.notify();
                        }))
                        .child(if yes {
                            pill_badge("Yes", th.green, th.green_ink, th.dark)
                        } else {
                            div()
                                .text_size(gpui::rems(12.0 / 16.0))
                                .text_color(th.muted)
                                .child("—")
                        })
                        .into_any_element()
                }
                FieldType::Rating => {
                    let stars = match val {
                        Some(ColValue::Stars(s)) => s.min(5),
                        _ => 0,
                    };
                    let txt = if stars == 0 {
                        "☆☆☆☆☆".to_owned()
                    } else {
                        format!(
                            "{}{}",
                            "★".repeat(stars as usize),
                            "☆".repeat((5 - stars) as usize)
                        )
                    };
                    div()
                        .id(("lib-cf-rat", cell_id))
                        .w(col_w)
                        .flex_shrink_0()
                        .overflow_hidden()
                        .pl(th.sz(14.0))
                        .pr(th.sz(6.0))
                        .cursor(CursorStyle::PointingHand)
                        .text_size(gpui::rems(12.0 / 16.0))
                        .text_color(if stars > 0 { th.yellow_ink } else { th.muted })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            let next = if stars >= 5 {
                                None
                            } else {
                                Some(ColValue::Stars(stars + 1))
                            };
                            this.store.columns.set_value(&bid, fid, next);
                            let _ = this.store.columns.save();
                            cx.notify();
                        }))
                        .child(txt)
                        .into_any_element()
                }
                FieldType::Text | FieldType::Number | FieldType::Date => {
                    let display = match &val {
                        Some(ColValue::Text(s)) if !s.is_empty() => s.clone(),
                        Some(ColValue::Number(n)) => format!("{n}"),
                        Some(ColValue::Date(d)) => {
                            let (y, m, day) = rs::civil(i64::from(*d));
                            format!("{y:04}-{m:02}-{day:02}")
                        }
                        _ => "—".to_owned(),
                    };
                    if is_editing {
                        let ft = f.ty;
                        let inp = app.lib_cell_input.update(cx, |i, cx| {
                            i.render_with_theme(th, window, cx).into_any_element()
                        });
                        div()
                            .id(("lib-cf-editing", cell_id))
                            .w(col_w)
                            .flex_shrink_0()
                            .overflow_hidden()
                            .pl(th.sz(12.0))
                            .pr(th.sz(4.0))
                            .flex()
                            .items_center()
                            .gap(px(3.0))
                            .cursor(CursorStyle::Arrow)
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(|_, _, cx| cx.stop_propagation())
                            .child(div().flex_1().min_w_0().child(inp))
                            .child(
                                div()
                                    .id(("lib-cf-save", cell_id))
                                    .px(px(5.0))
                                    .py(px(3.0))
                                    .rounded(px(5.0))
                                    .bg(th.mauve)
                                    .text_size(gpui::rems(10.5 / 16.0))
                                    .text_color(th.on_accent)
                                    .cursor(CursorStyle::PointingHand)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        let raw =
                                            this.lib_cell_input.read(cx).value.trim().to_owned();
                                        let parsed = if raw.is_empty() {
                                            None
                                        } else {
                                            match ft {
                                                FieldType::Text => Some(ColValue::Text(raw)),
                                                FieldType::Number => match raw.parse::<f64>() {
                                                    Ok(v) if v.is_finite() => {
                                                        Some(ColValue::Number(v))
                                                    }
                                                    _ => {
                                                        this.push_toast(
                                                            "Enter a valid number (or clear to empty)",
                                                            cx,
                                                        );
                                                        return;
                                                    }
                                                },
                                                FieldType::Date => match parse_ymd_days(&raw) {
                                                    Some(d) => Some(ColValue::Date(d)),
                                                    None => {
                                                        this.push_toast(
                                                            "Use YYYY-MM-DD date format (or clear to empty)",
                                                            cx,
                                                        );
                                                        return;
                                                    }
                                                },
                                                _ => None,
                                            }
                                        };
                                        this.store.columns.set_value(&bid, fid, parsed);
                                        this.store.columns_rev =
                                            this.store.columns_rev.wrapping_add(1);
                                        let _ = this.store.columns.save();
                                        this.lib_editing_cell = None;
                                        cx.notify();
                                    }))
                                    .child("✓"),
                            )
                            .into_any_element()
                    } else {
                        let initial = if display == "—" {
                            String::new()
                        } else {
                            display.clone()
                        };
                        div()
                            .id(("lib-cf-edit", cell_id))
                            .w(col_w)
                            .flex_shrink_0()
                            .overflow_hidden()
                            .pl(th.sz(14.0))
                            .pr(th.sz(6.0))
                            .py(th.sz(3.0))
                            .rounded(px(5.0))
                            .cursor(CursorStyle::PointingHand)
                            .hover(|s| s.bg(th.hover_fill))
                            .text_size(gpui::rems(12.0 / 16.0))
                            .text_color(if display == "—" {
                                th.muted
                            } else {
                                th.subtext1
                            })
                            .truncate()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.lib_editing_cell = Some((bid.clone(), fid));
                                this.lib_cell_input
                                    .update(cx, |i, _| i.value = initial.clone());
                                cx.notify();
                            }))
                            .child(display)
                            .into_any_element()
                    }
                }
            };
            row = row
                .child(cell)
                .when_some(row_guide(HistCol::Field(fid)), |r, g| r.child(g));
        }

        row = row
            .child(
                div()
                    .w(th.sz(w_est))
                    .flex_shrink_0()
                    .overflow_hidden()
                    .text_right()
                    .text_size(gpui::rems(12.5 / 16.0))
                    .text_color(th.muted)
                    .truncate()
                    .child(fmt_duration(book.est_minutes_left * 60.0)),
            )
            .when_some(row_guide(HistCol::Time), |r, g| r.child(g))
            .child(
                div()
                    .id(("lib-marked-cell", idx))
                    .w(th.sz(w_read))
                    .flex_shrink_0()
                    .overflow_hidden()
                    .pl(th.sz(10.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor(CursorStyle::Arrow)
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .child(read_pill),
            )
            .when_some(row_guide(HistCol::Read), |r, g| r.child(g))
            .child(
                div()
                    .id(("lib-actions", idx))
                    .w(th.sz(w_actions))
                    .flex_shrink_0()
                    .pl(th.sz(8.0))
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(th.sz(6.0))
                    .cursor(CursorStyle::Arrow)
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .child({
                        let read_hover = with_alpha(th.mauve, 0.18);
                        let read_border = with_alpha(th.mauve, 0.40);
                        div()
                            .id(("lib-read-btn", idx))
                            .w(th.sz(28.0))
                            .h(th.sz(28.0))
                            .flex_shrink_0()
                            .rounded(px(7.0))
                            .bg(with_alpha(th.surface0, 0.55))
                            .border_1()
                            .border_color(th.hairline)
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor(CursorStyle::PointingHand)
                            .hover(move |s| s.bg(read_hover).border_color(read_border))
                            .tooltip(tip("Open in Reader", th.dark))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.open_book_in_reader(&id_read, cx);
                            }))
                            .child(icon(Icon::Play, 13.5, false, th.text))
                    })
                    .when(cfg!(feature = "lastingtales"), |d| {
                        #[cfg(feature = "lastingtales")]
                        {
                            let lt_active = app.lt_book_has_active_journey(&id_lt);
                            let lt_summary = app.lt_book_summary(&id_lt);
                            let lt_tip = match lt_summary {
                                Some(s) => format!("LastingTales · {s}"),
                                None => "Link to LastingTales".to_owned(),
                            };
                            let lt_bg = if lt_active {
                                with_alpha(th.mauve, if th.dark { 0.20 } else { 0.14 })
                            } else {
                                with_alpha(th.surface0, 0.55)
                            };
                            let lt_border = if lt_active {
                                with_alpha(th.mauve, 0.45)
                            } else {
                                th.hairline
                            };
                            let lt_fg = if lt_active { th.mauve_ink } else { th.subtext1 };
                            let lt_hover = with_alpha(th.mauve, if th.dark { 0.28 } else { 0.20 });
                            let lt_hover_border = with_alpha(th.mauve, 0.52);
                            d.child(
                                div()
                                    .id(("lib-lt-btn", idx))
                                    .w(th.sz(28.0))
                                    .h(th.sz(28.0))
                                    .flex_shrink_0()
                                    .rounded(px(7.0))
                                    .bg(lt_bg)
                                    .border_1()
                                    .border_color(lt_border)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor(CursorStyle::PointingHand)
                                    .hover(move |s| s.bg(lt_hover).border_color(lt_hover_border))
                                    .tooltip(tip(lt_tip, th.dark))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        if let Some(entry) =
                                            this.store.history.find(&id_lt).cloned()
                                        {
                                            this.lt_open_book(&entry.id, &entry.path, None, cx);
                                        }
                                    }))
                                    .child(crate::lastingtales::lt_icon(14.0, lt_fg)),
                            )
                        }
                        #[cfg(not(feature = "lastingtales"))]
                        {
                            d
                        }
                    })
                    .child({
                        let del_hover = with_alpha(th.red, 0.18);
                        let del_border = with_alpha(th.red, 0.35);
                        div()
                            .id(("lib-del-btn", idx))
                            .w(th.sz(28.0))
                            .h(th.sz(28.0))
                            .flex_shrink_0()
                            .rounded(px(7.0))
                            .bg(with_alpha(th.surface0, 0.55))
                            .border_1()
                            .border_color(th.hairline)
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor(CursorStyle::PointingHand)
                            .hover(move |s| s.bg(del_hover).border_color(del_border))
                            .tooltip(tip("Delete from Library", th.dark))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.request_remove_book_from_library(&id_del, cx);
                            }))
                            .child(icon(Icon::Trash, 13.5, false, th.red_ink))
                    }),
            );

        table = table.child(row);
    }

    if filtered.len() > limit {
        let rem = filtered.len() - limit;
        table = table.child(
            div().p(px(12.0)).flex().justify_center().child(
                button(
                    "lib-load-more",
                    format!("Show more (+200 · {} remaining)", fmt_int(rem as u64)),
                    None,
                    ButtonVariant::Secondary,
                    false,
                    th,
                )
                .h(th.sz(30.0))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.lib_books_limit += 200;
                    cx.notify();
                })),
            ),
        );
    }

    div()
        .w_full()
        .flex()
        .flex_col()
        .child(controls)
        .when_some(columns_drawer, |d, c| d.child(c))
        .when_some(bulk_bar, |d, b| d.child(b))
        .child(
            card(th)
                .id("lib-books-table-scroll")
                .w_full()
                .overflow_x_scroll()
                .child(table),
        )
}

fn render_path_tab(
    app: &YeduApp,
    books: &[BookRow],
    th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> Div {
    let plan = app
        .computed_plan
        .as_ref()
        .filter(|p| p.korean == app.library_korean);
    let learn_mode = matches!(app.plan_settings.mode, PlanMode::Read);
    let left_out_books: Vec<&BookRow> = books
        .iter()
        .filter(|b| app.store.left_out.contains(&b.id))
        .collect();

    let summary_headline = if app.lib_stats_loading {
        "Optimising reading path from saved word profiles…".to_owned()
    } else if let Some(p) = plan {
        format!(
            "{} {} · you know {} of {} distinct words on this path",
            p.steps.len(),
            if p.steps.len() == 1 { "book" } else { "books" },
            fmt_int(p.path_vocab_known as u64),
            fmt_int(p.path_vocab_total as u64),
        )
    } else {
        "No profiled unread books yet".to_owned()
    };

    let mut header = card(th).p(px(20.0)).flex().flex_col().gap(px(14.0)).child(
        div()
            .flex()
            .items_center()
            .justify_between()
            .flex_wrap()
            .gap(px(12.0))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(kicker("READING PATH", th.mauve_ink))
                            .when(app.store.settings.skip_hapax, |d| {
                                d.child(pill_badge(
                                    "1× words excluded",
                                    th.surface2,
                                    th.muted,
                                    th.dark,
                                ))
                            }),
                    )
                    .child(
                        div()
                            .text_size(gpui::rems(1.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(th.text)
                            .child(summary_headline),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(th.sz(10.0))
                    .child(
                        segmented_track(th)
                            .child(
                                segmented_item(
                                    "path-mode-learn",
                                    "Learn while reading",
                                    learn_mode,
                                    th,
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.plan_settings.mode = PlanMode::Read;
                                        let _ = this.plan_settings.save();
                                        this.trigger_library_recompute(cx);
                                    },
                                )),
                            )
                            .child(
                                segmented_item(
                                    "path-mode-study",
                                    "Study before each book",
                                    !learn_mode,
                                    th,
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.plan_settings.mode = PlanMode::Study;
                                        let _ = this.plan_settings.save();
                                        this.trigger_library_recompute(cx);
                                    },
                                )),
                            ),
                    )
                    .child(
                        button(
                            "path-opts-toggle",
                            "Options",
                            Some(Icon::Gear),
                            ButtonVariant::Secondary,
                            false,
                            th,
                        )
                        .h(th.sz(30.0))
                        .px(th.sz(10.0))
                        .text_size(gpui::rems(12.0 / 16.0))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.plan_options_open = !this.plan_options_open;
                            cx.notify();
                        })),
                    ),
            ),
    );

    if let Some(p) = plan
        && !p.steps.is_empty()
    {
        let pill = |label: &'static str, val: String, col: gpui::Hsla| {
            div()
                .px(px(12.0))
                .py(px(8.0))
                .rounded(px(9.0))
                .bg(with_alpha(th.mantle, 0.78))
                .border_1()
                .border_color(th.hairline)
                .flex()
                .items_baseline()
                .gap(px(7.0))
                .child(
                    div()
                        .text_size(gpui::rems(14.0 / 16.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(col)
                        .child(val),
                )
                .child(
                    div()
                        .text_size(gpui::rems(12.0 / 16.0))
                        .text_color(th.muted)
                        .child(label),
                )
        };
        let stats_strip = if learn_mode {
            div()
                .flex()
                .flex_wrap()
                .gap(px(10.0))
                .child(pill(
                    "hardest beginning",
                    format!("{:.1}%", p.lowest_start),
                    th.mauve_ink,
                ))
                .child(pill(
                    "words learned",
                    fmt_int(p.total_learned as u64),
                    th.green_ink,
                ))
                .child(pill(
                    "unknown encounters",
                    fmt_int(p.total_lookups),
                    th.subtext1,
                ))
        } else {
            div()
                .flex()
                .flex_wrap()
                .gap(px(10.0))
                .child(pill(
                    "words to study total",
                    fmt_int(p.total_study as u64),
                    th.mauve_ink,
                ))
                .child(pill(
                    "largest single-book study",
                    fmt_int(p.peak_study as u64),
                    th.peach_ink,
                ))
                .child(pill(
                    "target coverage",
                    format!("{:.0}%", app.plan_settings.target),
                    th.green_ink,
                ))
        };
        header = header.child(stats_strip);
    }

    if app.plan_options_open {
        let targets = [90.0_f64, 92.0, 95.0, 98.0, 99.0];
        let mut target_row = div().flex().items_center().gap(px(6.0));
        for t in targets {
            let active = !app.plan_settings.fixed && (app.plan_settings.target - t).abs() < 0.2;
            target_row = target_row.child(
                button(
                    ("plan-tgt", t as usize),
                    format!("{t:.0}%"),
                    None,
                    if active {
                        ButtonVariant::Primary
                    } else {
                        ButtonVariant::Secondary
                    },
                    false,
                    th,
                )
                .h(th.sz(26.0))
                .px(th.sz(9.0))
                .text_size(gpui::rems(12.0 / 16.0))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.plan_settings.fixed = false;
                    this.plan_settings.target = t;
                    let _ = this.plan_settings.save();
                    this.trigger_library_recompute(cx);
                })),
            );
        }

        let ps = &app.plan_settings;
        let has_manual = ps.manual_order(app.library_korean).is_some();
        header = header.child(
            div()
                .pt(px(10.0))
                .border_t_1()
                .border_color(th.hairline)
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(14.0))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .text_size(gpui::rems(12.0 / 16.0))
                                        .text_color(th.muted)
                                        .child("Optimise for:"),
                                )
                                .child(
                                    segmented_track(th)
                                        .child(
                                            segmented_item(
                                                "po-peak",
                                                "Smallest jump",
                                                ps.objective == PlanObjective::Peak,
                                                th,
                                            )
                                            .on_click(
                                                cx.listener(|this, _, _, cx| {
                                                    this.plan_settings.objective =
                                                        PlanObjective::Peak;
                                                    let _ = this.plan_settings.save();
                                                    this.trigger_library_recompute(cx);
                                                }),
                                            ),
                                        )
                                        .child(
                                            segmented_item(
                                                "po-tot",
                                                "Fewest total",
                                                ps.objective == PlanObjective::Total,
                                                th,
                                            )
                                            .on_click(
                                                cx.listener(|this, _, _, cx| {
                                                    this.plan_settings.objective =
                                                        PlanObjective::Total;
                                                    let _ = this.plan_settings.save();
                                                    this.trigger_library_recompute(cx);
                                                }),
                                            ),
                                        ),
                                ),
                        )
                        .child(
                            button(
                                "po-series",
                                "Keep series together",
                                if ps.keep_series {
                                    Some(Icon::Check)
                                } else {
                                    None
                                },
                                if ps.keep_series {
                                    ButtonVariant::Primary
                                } else {
                                    ButtonVariant::Secondary
                                },
                                false,
                                th,
                            )
                            .h(th.sz(26.0))
                            .px(th.sz(9.0))
                            .text_size(gpui::rems(11.5 / 16.0))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.plan_settings.keep_series = !this.plan_settings.keep_series;
                                let _ = this.plan_settings.save();
                                this.trigger_library_recompute(cx);
                            })),
                        )
                        .when(has_manual, |row| {
                            row.child(
                                button(
                                    "po-reset-order",
                                    "Reset manual order",
                                    Some(Icon::ArrowCounterClockwise),
                                    ButtonVariant::Secondary,
                                    false,
                                    th,
                                )
                                .h(th.sz(26.0))
                                .px(th.sz(9.0))
                                .text_size(gpui::rems(11.5 / 16.0))
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.plan_settings.clear_manual_order(this.library_korean);
                                        let _ = this.plan_settings.save();
                                        this.trigger_library_recompute(cx);
                                    },
                                )),
                            )
                        }),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(12.0))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .text_size(gpui::rems(12.0 / 16.0))
                                        .text_color(th.muted)
                                        .child("Target:"),
                                )
                                .child(target_row),
                        )
                        .child(
                            button(
                                "po-fixed",
                                format!("Fixed {} words", ps.learn),
                                if ps.fixed { Some(Icon::Check) } else { None },
                                if ps.fixed {
                                    ButtonVariant::Primary
                                } else {
                                    ButtonVariant::Secondary
                                },
                                false,
                                th,
                            )
                            .h(th.sz(26.0))
                            .px(th.sz(9.0))
                            .text_size(gpui::rems(11.5 / 16.0))
                            .on_click(cx.listener(|this, _, _, cx| {
                                if !this.plan_settings.fixed {
                                    this.plan_settings.fixed = true;
                                } else {
                                    this.plan_settings.learn = match this.plan_settings.learn {
                                        0..=150 => 250,
                                        151..=350 => 500,
                                        351..=750 => 1000,
                                        _ => 100,
                                    };
                                }
                                let _ = this.plan_settings.save();
                                this.trigger_library_recompute(cx);
                            })),
                        )
                        .child(
                            button(
                                "po-incid",
                                format!("Incidental ≥{}×", ps.incidental),
                                if ps.incidental_on {
                                    Some(Icon::Check)
                                } else {
                                    None
                                },
                                if ps.incidental_on {
                                    ButtonVariant::Primary
                                } else {
                                    ButtonVariant::Secondary
                                },
                                false,
                                th,
                            )
                            .h(th.sz(26.0))
                            .px(th.sz(9.0))
                            .text_size(gpui::rems(11.5 / 16.0))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.plan_settings.incidental_on =
                                    !this.plan_settings.incidental_on;
                                let _ = this.plan_settings.save();
                                this.trigger_library_recompute(cx);
                            })),
                        ),
                ),
        );
    }

    let mut list = div().flex().flex_col().gap(px(10.0));
    if let Some(p) = plan
        && !p.steps.is_empty()
    {
        let total_steps = p.steps.len();
        for (i, step) in p.steps.iter().enumerate() {
            let id_read = step.book_id.clone();
            let id_open = step.book_id.clone();
            let id_out = step.book_id.clone();
            let id_mark = step.book_id.clone();
            let has_study_words = !step.study_words.is_empty();
            let cover_img = app.store.cover_for(&step.book_id).map(|c| c.image.clone());
            let accent = book_fallback_accent(&step.book_id, th);
            let diff = Difficulty::from_percent(step.reading - step.offset);

            let detail = if learn_mode {
                format!(
                    "Start {:.1}% · Whole book {:.1}% · +{} learned · {} lookups",
                    step.start,
                    step.reading,
                    fmt_int(step.learned_count as u64),
                    fmt_int(step.lookups)
                )
            } else {
                format!(
                    "Now {:.1}% → Reached {:.1}% → Reading {:.1}% · Study {} words",
                    step.now,
                    step.reached,
                    step.reading,
                    fmt_int(step.study_count as u64),
                )
            };

            list = list.child(
                card(th)
                    .px(px(14.0))
                    .py(px(11.0))
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(th.sz(12.0))
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                button(("path-up", i), "▲", None, ButtonVariant::Ghost, i == 0, th)
                                    .h(th.sz(18.0))
                                    .px(th.sz(5.0))
                                    .text_size(gpui::rems(9.5 / 16.0))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if i > 0
                                            && let Some(plan) = &this.computed_plan
                                            && i < plan.steps.len()
                                        {
                                            let mut ord: Vec<String> = plan
                                                .steps
                                                .iter()
                                                .map(|s| s.book_id.clone())
                                                .collect();
                                            ord.swap(i, i - 1);
                                            this.plan_settings
                                                .set_manual_order(this.library_korean, ord);
                                            let _ = this.plan_settings.save();
                                            this.trigger_library_recompute(cx);
                                        }
                                    })),
                            )
                            .child(
                                button(
                                    ("path-dn", i),
                                    "▼",
                                    None,
                                    ButtonVariant::Ghost,
                                    i + 1 >= total_steps,
                                    th,
                                )
                                .h(th.sz(18.0))
                                .px(th.sz(5.0))
                                .text_size(gpui::rems(9.5 / 16.0))
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        if let Some(plan) = &this.computed_plan
                                            && i + 1 < plan.steps.len()
                                        {
                                            let mut ord: Vec<String> = plan
                                                .steps
                                                .iter()
                                                .map(|s| s.book_id.clone())
                                                .collect();
                                            ord.swap(i, i + 1);
                                            this.plan_settings
                                                .set_manual_order(this.library_korean, ord);
                                            let _ = this.plan_settings.save();
                                            this.trigger_library_recompute(cx);
                                        }
                                    },
                                )),
                            ),
                    )
                    .child(
                        div()
                            .min_w(th.sz(26.0))
                            .h(th.sz(26.0))
                            .px(th.sz(4.0))
                            .flex_none()
                            .rounded_full()
                            .bg(with_alpha(th.mauve, 0.16))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(gpui::rems(12.0 / 16.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(th.mauve_ink)
                            .child(format!("{}", i + 1)),
                    )
                    .child(
                        div()
                            .id(("path-open", i))
                            .flex_1()
                            .min_w(th.sz(220.0))
                            .flex()
                            .items_center()
                            .gap(th.sz(12.0))
                            .cursor(CursorStyle::PointingHand)
                            .tooltip(tip(
                                "Click to view book details & vocabulary analysis",
                                th.dark,
                            ))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.open_book_in_analysis(&id_open, cx);
                            }))
                            .child(book_cover(
                                &step.title,
                                cover_img,
                                accent,
                                (34.0 * th.ui_scale).round(),
                                (48.0 * th.ui_scale).round(),
                                false,
                                th,
                            ))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(px(3.0))
                                    .child(
                                        div()
                                            .when_some(
                                                (!app.library_korean)
                                                    .then(|| app.chinese_ui_font_family())
                                                    .flatten(),
                                                |d, f| d.font_family(f),
                                            )
                                            .text_size(gpui::rems(14.0 / 16.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(th.text)
                                            .truncate()
                                            .child(step.title.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_size(gpui::rems(12.0 / 16.0))
                                            .text_color(th.subtext1)
                                            .truncate()
                                            .child(detail),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(th.sz(8.0))
                            .when_some(step.from, |row, from_frac| {
                                let pct = (from_frac * 100.0).round().clamp(1.0, 99.0);
                                row.child(
                                    div()
                                        .id(("path-reading-badge", i))
                                        .flex_none()
                                        .tooltip(tip(
                                            if step.learned_so_far > 0 {
                                                format!(
                                                    "Currently reading ({pct:.0}%) — pinned at the top of your reading path (~{} words already met in this book)",
                                                    fmt_int(step.learned_so_far as u64)
                                                )
                                            } else {
                                                format!(
                                                    "Currently reading ({pct:.0}%) — pinned at the top of your reading path from your saved place"
                                                )
                                            },
                                            th.dark,
                                        ))
                                        .child(pill_badge(
                                            format!("Reading · {pct:.0}%"),
                                            th.mauve,
                                            th.mauve_ink,
                                            th.dark,
                                        )),
                                )
                            })
                            .child(difficulty_pill(diff, th))
                            .when(!learn_mode && has_study_words, |row| {
                                row.child(
                                    button(
                                        ("path-save-study", i),
                                        "Study list",
                                        Some(Icon::FloppyDisk),
                                        ButtonVariant::Secondary,
                                        false,
                                        th,
                                    )
                                    .h(th.sz(28.0))
                                    .px(th.sz(9.0))
                                    .text_size(gpui::rems(11.5 / 16.0))
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            if let Some(step) = this
                                                .computed_plan
                                                .as_ref()
                                                .and_then(|p| p.steps.get(i))
                                            {
                                                let title = step.title.clone();
                                                let words = step.study_words.clone();
                                                this.export_study_list_txt(&title, &words, cx);
                                            }
                                        },
                                    )),
                                )
                            })
                            .child(
                                button(
                                    ("path-mark", i),
                                    "Mark read",
                                    Some(Icon::Check),
                                    ButtonVariant::Secondary,
                                    false,
                                    th,
                                )
                                .h(th.sz(28.0))
                                .px(th.sz(9.0))
                                .text_size(gpui::rems(11.5 / 16.0))
                                .tooltip(tip(
                                    "Mark as read — adds this book's frequent words to known vocabulary",
                                    th.dark,
                                ))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if let Some((t, _)) = this.toggle_book_read(&id_mark) {
                                        this.trigger_library_recompute(cx);
                                        this.push_toast(format!("Marked “{t}” read"), cx);
                                    }
                                })),
                            )
                            .child(
                                button(
                                    ("path-read", i),
                                    "Read",
                                    Some(Icon::Play),
                                    ButtonVariant::Primary,
                                    false,
                                    th,
                                )
                                .h(th.sz(28.0))
                                .px(th.sz(11.0))
                                .text_size(gpui::rems(12.0 / 16.0))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.open_book_in_reader(&id_read, cx);
                                })),
                            )
                            .child(
                                button(
                                    ("path-leave-out", i),
                                    "Leave out",
                                    Some(Icon::EyeSlash),
                                    ButtonVariant::Ghost,
                                    false,
                                    th,
                                )
                                .h(th.sz(28.0))
                                .px(th.sz(8.0))
                                .text_size(gpui::rems(11.5 / 16.0))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.store.left_out.insert(id_out.clone());
                                    this.save_left_out();
                                    this.trigger_library_recompute(cx);
                                })),
                            ),
                    ),
            );
        }
    } else if !app.lib_stats_loading {
        list = list.child(
            card(th)
                .p(px(28.0))
                .flex()
                .flex_col()
                .items_center()
                .gap(px(8.0))
                .child(
                    div()
                        .text_size(gpui::rems(15.0 / 16.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(th.text)
                        .child("No unread profiled books on the path"),
                )
                .child(div().text_size(gpui::rems(13.0 / 16.0)).text_color(th.muted).child(
                    "Restore left-out books below, or analyse a book to generate its word profile.",
                )),
        );
    }

    let mut root = div()
        .flex()
        .flex_col()
        .gap(px(18.0))
        .child(header)
        .child(list);

    // Always-visible "Left out" restore bar (fixes ui-ux-improvements-plan §1.1!)
    if !left_out_books.is_empty() {
        let mut chips = div().flex().flex_wrap().gap(px(8.0));
        for (i, b) in left_out_books.iter().enumerate() {
            let restore_id = b.id.clone();
            chips = chips.child(
                button(
                    ("restore-left-out", i),
                    format!("Restore “{}”", b.title),
                    Some(Icon::ArrowUUpLeft),
                    ButtonVariant::Secondary,
                    false,
                    th,
                )
                .h(th.sz(28.0))
                .px(th.sz(10.0))
                .text_size(gpui::rems(12.0 / 16.0))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.store.left_out.remove(&restore_id);
                    this.save_left_out();
                    this.trigger_library_recompute(cx);
                })),
            );
        }
        root = root.child(
            card(th)
                .p(px(16.0))
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(kicker(
                    format!("LEFT OUT ({})", left_out_books.len()),
                    th.muted,
                ))
                .child(chips),
        );
    }

    root
}

fn render_stats_tab(
    app: &YeduApp,
    books: &[BookRow],
    th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> Div {
    let sub_pills = segmented_track(th)
        .child(
            segmented_item(
                "stats-sub-col",
                "Collection",
                app.library_stats_sub == LibraryStatsSub::Collection,
                th,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.library_stats_sub = LibraryStatsSub::Collection;
                cx.notify();
            })),
        )
        .child(
            segmented_item(
                "stats-sub-read",
                "Reading activity",
                app.library_stats_sub == LibraryStatsSub::Reading,
                th,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.library_stats_sub = LibraryStatsSub::Reading;
                cx.notify();
            })),
        )
        .child(
            segmented_item(
                "stats-sub-vocab",
                "Vocabulary",
                app.library_stats_sub == LibraryStatsSub::Vocabulary,
                th,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.library_stats_sub = LibraryStatsSub::Vocabulary;
                cx.notify();
            })),
        );

    let content = match app.library_stats_sub {
        LibraryStatsSub::Collection => render_collection_stats(app, books, th, cx),
        LibraryStatsSub::Reading => render_reading_activity_stats(app, books, th, cx),
        LibraryStatsSub::Vocabulary => render_vocabulary_stats(app, th, cx),
    };

    div()
        .flex()
        .flex_col()
        .gap(px(18.0))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(sub_pills)
                .when(app.lib_stats_loading, |d| {
                    d.child(pill_badge(
                        "Updating vocabulary stats…",
                        th.blue,
                        th.blue_ink,
                        th.dark,
                    ))
                }),
        )
        .child(content)
}

fn kpi_tile(
    label: &'static str,
    value: String,
    sub: String,
    color: gpui::Hsla,
    th: &YeduTheme,
) -> Div {
    card(th)
        .flex_1()
        .min_w(th.sz(165.0))
        .p(px(16.0))
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(kicker(label, th.muted))
        .child(
            div()
                .text_size(gpui::rems(21.0 / 16.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(color)
                .truncate()
                .child(value),
        )
        .child(
            div()
                .text_size(gpui::rems(11.5 / 16.0))
                .text_color(th.muted)
                .truncate()
                .child(sub),
        )
}

fn render_collection_stats(
    app: &YeduApp,
    books: &[BookRow],
    th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> Div {
    let korean = app.library_korean;
    let vocab = app.lib_vocab_stats.as_ref().filter(|s| s.korean == korean);
    let style_on = app.store.settings.writing_style;

    let total_books = books.len();
    let analysed = books.iter().filter(|b| !b.segmenter.is_empty()).count();
    let marked_read = books.iter().filter(|b| b.marked_read).count();
    let total_chars: u64 = books.iter().map(|b| b.han_total).sum();
    let total_words: u64 = books.iter().map(|b| b.words_total).sum();
    let total_mins: f64 = books.iter().map(|b| b.est_minutes_left).sum();
    let days_1h = (total_mins / 60.0).round() as u64;

    // Length-weighted running-words known % across collection
    let mut w_known = 0.0_f64;
    let mut w_den = 0.0_f64;
    for b in books {
        let cov = vocab
            .and_then(|s| s.book_known_now.get(&b.id).copied())
            .or(b.known_pct);
        if let Some(p) = cov
            && b.words_total > 0
        {
            w_known += p * b.words_total as f64;
            w_den += b.words_total as f64;
        }
    }
    let weighted_known = (w_den > 0.0).then(|| w_known / w_den);
    let longest = books.iter().max_by_key(|b| b.han_total);

    // Difficulty stacked bar (style-adjusted when writing style enabled)
    let mut diff_counts = [0u64; 5];
    for b in books {
        let cov = vocab
            .and_then(|s| s.book_known_now.get(&b.id).copied())
            .or(b.known_pct);
        if let Some(p) = cov {
            let offset = if style_on {
                vocab
                    .and_then(|s| s.style_offsets.get(&b.id).copied())
                    .unwrap_or(0.0)
            } else {
                0.0
            };
            let d = Difficulty::from_percent(p - offset);
            diff_counts[d as usize] += 1;
        }
    }
    let diff_segments = vec![
        ("Easy".to_owned(), diff_counts[0], th.green),
        ("Moderate".to_owned(), diff_counts[1], th.teal),
        ("Challenging".to_owned(), diff_counts[2], th.blue),
        ("Hard".to_owned(), diff_counts[3], th.peach),
        ("Very hard".to_owned(), diff_counts[4], th.red),
    ];

    // Book lengths column chart (top 24 longest, coloured by difficulty)
    let mut by_len: Vec<&BookRow> = books.iter().filter(|b| b.han_total > 0).collect();
    by_len.sort_by_key(|b| std::cmp::Reverse(b.han_total));
    let len_bars: Vec<BarItem> = by_len
        .iter()
        .take(20)
        .enumerate()
        .map(|(i, b)| {
            let cov = vocab
                .and_then(|s| s.book_known_now.get(&b.id).copied())
                .or(b.known_pct);
            let (col, diff_txt) = cov
                .map(|p| {
                    let off = if style_on {
                        vocab
                            .and_then(|s| s.style_offsets.get(&b.id).copied())
                            .unwrap_or(0.0)
                    } else {
                        0.0
                    };
                    let adj = (p - off).clamp(0.0, 100.0);
                    let (_, _, c, lbl) = th.difficulty_style(Difficulty::from_percent(adj));
                    (c, format!("{p:.1}% known · {lbl}"))
                })
                .unwrap_or_else(|| (th.blue, "Not yet analysed".to_owned()));
            let unit = if korean { "syllables" } else { "chars" };
            BarItem {
                label: SharedString::from(format!("#{}", i + 1)),
                value: b.han_total as f32,
                color: col,
                tooltip_title: Some(b.title.clone()),
                tooltip_detail: Some(format!("{} {unit} · {diff_txt}", fmt_int(b.han_total))),
                book_id: Some(b.id.clone()),
                drill_day: None,
            }
        })
        .collect();

    // Length vs. Style-adjusted Coverage scatter plot
    let max_len = books.iter().map(|b| b.han_total).max().unwrap_or(1).max(1) as f32;
    let dots: Vec<ScatterDot> = books
        .iter()
        .filter_map(|b| {
            let p = vocab
                .and_then(|s| s.book_known_now.get(&b.id).copied())
                .or(b.known_pct)?;
            let off = if style_on {
                vocab
                    .and_then(|s| s.style_offsets.get(&b.id).copied())
                    .unwrap_or(0.0)
            } else {
                0.0
            };
            let adj = (p - off).clamp(0.0, 100.0);
            let (_, _, c, lbl) = th.difficulty_style(Difficulty::from_percent(adj));
            let unit = if korean { "syllables" } else { "chars" };
            Some(ScatterDot {
                x: (b.han_total as f32 / max_len).sqrt(),
                y_pct: adj as f32,
                color: c,
                label: b.title.clone(),
                detail: format!("{} {unit} · {adj:.1}% · {lbl}", fmt_int(b.han_total)),
                book_id: Some(b.id.clone()),
            })
        })
        .collect();

    // Read vs Remaining progress
    let read_chars: u64 = books
        .iter()
        .filter(|b| b.marked_read)
        .map(|b| b.han_total)
        .sum();
    let read_frac = if total_chars > 0 {
        read_chars as f32 / total_chars as f32
    } else {
        0.0
    };

    div()
        .flex()
        .flex_col()
        .gap(px(18.0))
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap(px(12.0))
                .child(kpi_tile(
                    "BOOKS",
                    fmt_int(total_books as u64),
                    if marked_read > 0 {
                        format!("{marked_read} marked read")
                    } else {
                        "none marked read".to_owned()
                    },
                    th.text,
                    th,
                ))
                .child(kpi_tile(
                    if korean {
                        "HANGUL SYLLABLES"
                    } else {
                        "CHARACTERS"
                    },
                    fmt_int(total_chars),
                    format!(
                        "{} per analysed book",
                        fmt_int(total_chars / analysed.max(1) as u64)
                    ),
                    th.mauve_ink,
                    th,
                ))
                .child(kpi_tile(
                    "WORDS",
                    fmt_int(total_words),
                    "total running words".to_owned(),
                    th.text,
                    th,
                ))
                .child(kpi_tile(
                    "READING TIME",
                    fmt_duration(total_mins * 60.0),
                    format!("{} days at 1 h/day", fmt_int(days_1h)),
                    th.blue_ink,
                    th,
                ))
                .when_some(weighted_known, |row, p| {
                    let d = Difficulty::from_percent(p);
                    let (_, _, col, lbl) = th.difficulty_style(d);
                    row.child(kpi_tile(
                        "KNOWN",
                        format!("{p:.1}%"),
                        lbl.to_owned(),
                        col,
                        th,
                    ))
                })
                .when_some(longest, |row, b| {
                    let unit_l = if korean { "syllables" } else { "chars" };
                    row.child(kpi_tile(
                        "LONGEST BOOK",
                        b.title.clone(),
                        format!("{} {unit_l}", fmt_int(b.han_total)),
                        th.teal_ink,
                        th,
                    ))
                }),
        )
        .child(
            card(th)
                .p(px(20.0))
                .flex()
                .flex_col()
                .gap(px(12.0))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(kicker(
                            if style_on && !korean {
                                "DIFFICULTY NOW (WITH WRITING STYLE)"
                            } else {
                                "DIFFICULTY NOW"
                            },
                            th.subtext1,
                        ))
                        .child(
                            div()
                                .text_size(gpui::rems(12.0 / 16.0))
                                .text_color(th.muted)
                                .child(format!(
                                    "Collection read: {:.1}% ({} of {} {})",
                                    read_frac * 100.0,
                                    fmt_int(read_chars),
                                    fmt_int(total_chars),
                                    if korean { "syllables" } else { "chars" }
                                )),
                        ),
                )
                .child(stacked_bar(&diff_segments, th)),
        )
        .child(
            div()
                .flex()
                .gap(px(18.0))
                .child(
                    card(th)
                        .flex_1()
                        .min_w_0()
                        .p(px(20.0))
                        .flex()
                        .flex_col()
                        .gap(px(10.0))
                        .child(kicker(
                            "BOOK LENGTHS (LONGEST 20, BY DIFFICULTY)",
                            th.subtext1,
                        ))
                        .child(bar_chart_interactive(
                            "col-len",
                            &len_bars,
                            200.0,
                            app.chart_hovered_bar
                                .and_then(|(cid, idx)| (cid == "col-len").then_some(idx)),
                            th,
                            cx,
                        )),
                )
                .child(
                    card(th)
                        .flex_1()
                        .p(px(20.0))
                        .flex()
                        .flex_col()
                        .gap(px(10.0))
                        .child(kicker(
                            if style_on && !korean {
                                "LENGTH VS. ADJUSTED COVERAGE"
                            } else {
                                "LENGTH VS. COVERAGE"
                            },
                            th.subtext1,
                        ))
                        .child(scatter_plot_interactive(
                            &dots,
                            200.0,
                            app.chart_hovered_dot,
                            th,
                            cx,
                        )),
                ),
        )
}

fn month_start_day(y: i64, m: i64) -> i32 {
    let (y, m) = (y + (m - 1).div_euclid(12), (m - 1).rem_euclid(12) + 1);
    rs::days_from_civil(y, m, 1) as i32
}

fn period_bounds(unit: ReadingUnit, anchor: i32) -> Option<(i32, i32, String)> {
    let (y, m, d) = rs::civil(anchor as i64);
    match unit {
        ReadingUnit::All => None,
        ReadingUnit::Year => Some((
            month_start_day(y, 1),
            month_start_day(y + 1, 1),
            format!("{y}"),
        )),
        ReadingUnit::Month => Some((
            month_start_day(y, m as i64),
            month_start_day(y, m as i64 + 1),
            format!("{} {y}", MONTHS_FULL[(m - 1).clamp(0, 11) as usize]),
        )),
        ReadingUnit::Week => {
            let s = anchor - rs::weekday(anchor) as i32;
            let (sy, sm, sd) = rs::civil(s as i64);
            let (_, em, ed) = rs::civil((s + 6) as i64);
            let lbl = if sm == em {
                format!(
                    "{sd}–{ed} {} {sy}",
                    MONTHS_SHORT[(sm - 1).clamp(0, 11) as usize]
                )
            } else {
                format!(
                    "{sd} {} – {ed} {} {sy}",
                    MONTHS_SHORT[(sm - 1).clamp(0, 11) as usize],
                    MONTHS_SHORT[(em - 1).clamp(0, 11) as usize]
                )
            };
            Some((s, s + 7, lbl))
        }
        ReadingUnit::Day => Some((
            anchor,
            anchor + 1,
            format!("{d} {} {y}", MONTHS_FULL[(m - 1).clamp(0, 11) as usize]),
        )),
    }
}

fn render_reading_activity_stats(
    app: &YeduApp,
    books: &[BookRow],
    th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> Div {
    let korean = app.library_korean;
    let now = crate::store::now_unix();
    let rs_rev = rs::revision();
    let minute_bucket = now / 60;
    type ActivityCacheKey = (bool, u64, u64);
    type ActivityCacheVal = std::sync::Arc<(rs::Summary, rs::TrackerSettings)>;
    thread_local! {
        static READING_ACTIVITY_CACHE: std::cell::RefCell<Option<(ActivityCacheKey, ActivityCacheVal)>> =
            const { std::cell::RefCell::new(None) };
    }
    let activity_arc = READING_ACTIVITY_CACHE.with(|c| {
        let key = (korean, rs_rev, minute_bucket);
        if let Some((k, v)) = c.borrow().as_ref()
            && *k == key
        {
            return std::sync::Arc::clone(v);
        }
        let built = std::sync::Arc::new(rs::with(|st| {
            let today = rs::day_of(now, &st.settings);
            (st.summary_for(today, Some(korean)), st.settings.clone())
        }));
        *c.borrow_mut() = Some((key, std::sync::Arc::clone(&built)));
        built
    });
    let (summary, tracker_settings) = (&activity_arc.0, &activity_arc.1);

    let anchor = app.reading_anchor_day.unwrap_or(summary.today);
    let unit = app.reading_unit;
    let measure = app.reading_measure;
    let bounds = period_bounds(unit, anchor);
    let period_label = bounds
        .as_ref()
        .map(|b| b.2.clone())
        .unwrap_or_else(|| "All time".to_owned());

    // Aggregate reading & listening within selected period
    let mut period_day = rs::Day::default();
    let mut active_days = 0usize;
    for (&day_num, d) in &summary.days {
        if let Some((s, e, _)) = &bounds
            && !(day_num >= *s && day_num < *e)
        {
            continue;
        }
        period_day.add(d);
        if tracker_settings.goal_day(d).read_secs >= 1.0 {
            active_days += 1;
        }
    }
    let counted_period = tracker_settings.goal_day(&period_day);

    // Period-aware reading speed (a single day needs 1 min; longer spans need 10 min)
    let period_speed = match unit {
        ReadingUnit::Day => period_day.speed_over(tracker_settings.speed_audio, 60.0),
        _ => period_day.speed_over(tracker_settings.speed_audio, rs::MIN_SPEED_SECS),
    };
    let (speed_str, speed_sub) = match (period_speed, unit) {
        (Some(v), ReadingUnit::All) => (
            format!("{v:.0} / min"),
            match summary.speed {
                Some(m) => format!("all time · last 30d {m:.0}/min"),
                None => "all time".to_owned(),
            },
        ),
        (Some(v), _) => (format!("{v:.0} / min"), period_label.clone()),
        (None, _) => ("—".to_owned(), "not enough reading".to_owned()),
    };
    // Optional reading vs read-aloud speed split when `speed_audio` is enabled
    let speed_split_sub = if tracker_settings.speed_audio {
        let r_spd = period_day.speed_over(false, 60.0);
        let a_day = rs::Day {
            read_secs: period_day.audio_secs,
            read_chars: period_day.audio_chars,
            ..Default::default()
        };
        let a_spd = a_day.speed_over(false, 60.0);
        match (r_spd, a_spd) {
            (Some(r), Some(a)) => Some(format!("read {r:.0}/min · audio {a:.0}/min")),
            _ => None,
        }
    } else {
        None
    };

    // Helper: longest consecutive run of days in `a..b` matching predicate
    let longest_run = |a: i32, b: i32, ok: &dyn Fn(i32) -> bool| -> u32 {
        let (mut best, mut run) = (0u32, 0u32);
        for d in a..b {
            run = if ok(d) { run + 1 } else { 0 };
            best = best.max(run);
        }
        best
    };

    // Goal description helper (e.g. "30 min + 5,000 ch")
    let goal_words = |g: &rs::Goal| -> String {
        let mut parts = Vec::new();
        if g.minutes > 0 {
            parts.push(format!("{} min", g.minutes));
        }
        if g.chars > 0 {
            parts.push(format!(
                "{} {}",
                fmt_int(g.chars),
                if korean { "syl" } else { "ch" }
            ));
        }
        if parts.is_empty() {
            "no goal".to_owned()
        } else {
            format!("goal {}/day", parts.join(" + "))
        }
    };

    // Books finished in the selected period (or all time)
    let books_finished = match &bounds {
        None => summary.books_finished,
        Some((s, e, _)) => summary
            .books
            .iter()
            .filter(|(_, b)| {
                b.finished.is_some_and(|f| {
                    let fd = rs::day_of(f, tracker_settings);
                    fd >= *s && fd < *e
                })
            })
            .count(),
    };

    // Build period bar chart
    let bar_val = |d: &rs::Day| {
        let c = tracker_settings.goal_day(d);
        match measure {
            ReadingMeasure::Time => (c.read_secs / 60.0) as f32,
            ReadingMeasure::Chars => c.read_chars as f32,
        }
    };

    let bars: Vec<BarItem> = match unit {
        ReadingUnit::Year => {
            let (y, _, _) = rs::civil(anchor as i64);
            (1..=12)
                .map(|m| {
                    let s = month_start_day(y, m);
                    let e = month_start_day(y, m + 1);
                    let mut sum = rs::Day::default();
                    for (&dn, d) in summary.days.range(s..e) {
                        let _ = dn;
                        sum.add(d);
                    }
                    let val = bar_val(&sum);
                    let detail = match measure {
                        ReadingMeasure::Time => fmt_duration((val as f64) * 60.0),
                        ReadingMeasure::Chars => format!(
                            "{} {}",
                            fmt_int(val as u64),
                            if korean { "syllables" } else { "chars" }
                        ),
                    };
                    BarItem {
                        label: SharedString::from(MONTHS_SHORT[(m - 1) as usize]),
                        value: val,
                        color: th.mauve,
                        tooltip_title: Some(format!("{} {y}", MONTHS_FULL[(m - 1) as usize])),
                        tooltip_detail: Some(detail),
                        book_id: None,
                        drill_day: Some((ReadingUnit::Month, s)),
                    }
                })
                .collect()
        }
        ReadingUnit::Month => {
            let (s, e, _) = bounds.clone().unwrap();
            (s..e)
                .map(|dn| {
                    let (y, m, day_of_m) = rs::civil(dn as i64);
                    let d = summary.days.get(&dn).copied().unwrap_or_default();
                    let val = bar_val(&d);
                    let detail = match measure {
                        ReadingMeasure::Time => fmt_duration((val as f64) * 60.0),
                        ReadingMeasure::Chars => format!(
                            "{} {}",
                            fmt_int(val as u64),
                            if korean { "syllables" } else { "chars" }
                        ),
                    };
                    BarItem {
                        label: SharedString::from(if day_of_m == 1 || day_of_m % 5 == 0 {
                            day_of_m.to_string()
                        } else {
                            String::new()
                        }),
                        value: val,
                        color: if dn == summary.today {
                            th.mauve
                        } else {
                            th.blue
                        },
                        tooltip_title: Some(format!(
                            "{} {day_of_m}, {y}",
                            MONTHS_SHORT[(m - 1).clamp(0, 11) as usize]
                        )),
                        tooltip_detail: Some(detail),
                        book_id: None,
                        drill_day: Some((ReadingUnit::Day, dn)),
                    }
                })
                .collect()
        }
        ReadingUnit::Week => {
            let (s, e, _) = bounds.clone().unwrap();
            let wd = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
            (s..e)
                .enumerate()
                .map(|(i, dn)| {
                    let (y, m, day_of_m) = rs::civil(dn as i64);
                    let d = summary.days.get(&dn).copied().unwrap_or_default();
                    let val = bar_val(&d);
                    let detail = match measure {
                        ReadingMeasure::Time => fmt_duration((val as f64) * 60.0),
                        ReadingMeasure::Chars => format!(
                            "{} {}",
                            fmt_int(val as u64),
                            if korean { "syllables" } else { "chars" }
                        ),
                    };
                    BarItem {
                        label: SharedString::from(wd[i % 7]),
                        value: val,
                        color: if dn == summary.today {
                            th.mauve
                        } else {
                            th.blue
                        },
                        tooltip_title: Some(format!(
                            "{}, {} {day_of_m}, {y}",
                            wd[i % 7],
                            MONTHS_SHORT[(m - 1).clamp(0, 11) as usize]
                        )),
                        tooltip_detail: Some(detail),
                        book_id: None,
                        drill_day: Some((ReadingUnit::Day, dn)),
                    }
                })
                .collect()
        }
        ReadingUnit::Day => {
            let d = summary.days.get(&anchor).copied().unwrap_or_default();
            let r_val = match measure {
                ReadingMeasure::Time => (d.read_secs / 60.0) as f32,
                ReadingMeasure::Chars => d.read_chars as f32,
            };
            let l_val = match measure {
                ReadingMeasure::Time => (d.listen_secs / 60.0) as f32,
                ReadingMeasure::Chars => d.listen_chars as f32,
            };
            vec![
                BarItem {
                    label: SharedString::from("Reading"),
                    value: r_val,
                    color: th.mauve,
                    tooltip_title: Some("Reading".to_owned()),
                    tooltip_detail: Some(format!(
                        "{} · {} {}",
                        fmt_duration(d.read_secs),
                        fmt_int(d.read_chars),
                        if korean { "syllables" } else { "chars" }
                    )),
                    book_id: None,
                    drill_day: None,
                },
                BarItem {
                    label: SharedString::from("Listening"),
                    value: l_val,
                    color: th.teal,
                    tooltip_title: Some("Listening".to_owned()),
                    tooltip_detail: Some(format!(
                        "{} · {} {}",
                        fmt_duration(d.listen_secs),
                        fmt_int(d.listen_chars),
                        if korean { "syllables" } else { "chars" }
                    )),
                    book_id: None,
                    drill_day: None,
                },
            ]
        }
        ReadingUnit::All => {
            // Last 16 days with activity or recent 16 calendar days
            (0..16)
                .rev()
                .map(|off| {
                    let dn = summary.today - off;
                    let (y, m, day_of_m) = rs::civil(dn as i64);
                    let d = summary.days.get(&dn).copied().unwrap_or_default();
                    let val = bar_val(&d);
                    let detail = match measure {
                        ReadingMeasure::Time => fmt_duration((val as f64) * 60.0),
                        ReadingMeasure::Chars => format!(
                            "{} {}",
                            fmt_int(val as u64),
                            if korean { "syllables" } else { "chars" }
                        ),
                    };
                    BarItem {
                        label: SharedString::from(if off == 0 {
                            "Today".to_owned()
                        } else if off % 3 == 0 {
                            format!("-{off}d")
                        } else {
                            String::new()
                        }),
                        value: val,
                        color: if off == 0 { th.mauve } else { th.blue },
                        tooltip_title: Some(format!(
                            "{} {day_of_m}, {y}",
                            MONTHS_SHORT[(m - 1).clamp(0, 11) as usize]
                        )),
                        tooltip_detail: Some(detail),
                        book_id: None,
                        drill_day: Some((ReadingUnit::Day, dn)),
                    }
                })
                .collect()
        }
    };

    // Full 52-week year calendar heatmap for anchor's year (with per-day book details!)
    let (cal_year, _, _) = rs::civil(anchor as i64);
    let y_start = month_start_day(cal_year, 1);
    let y_end = month_start_day(cal_year + 1, 1);
    let year_cells =
        crate::store::build_heatmap_range(summary, &app.store.day_books, y_start, y_end);

    // Most-read books ranking
    let mut top_books: Vec<&BookRow> = books
        .iter()
        .filter(|b| b.read_secs >= 1.0 || b.read_chars > 0)
        .collect();
    top_books.sort_by(|a, b| b.read_secs.total_cmp(&a.read_secs));

    let period_controls = div()
        .flex()
        .items_center()
        .justify_between()
        .flex_wrap()
        .gap(px(12.0))
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(10.0))
                .child(
                    segmented_track(th)
                        .child(
                            segmented_item("ru-all", "All time", unit == ReadingUnit::All, th)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.reading_unit = ReadingUnit::All;
                                    cx.notify();
                                })),
                        )
                        .child(
                            segmented_item("ru-yr", "Year", unit == ReadingUnit::Year, th)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.reading_unit = ReadingUnit::Year;
                                    cx.notify();
                                })),
                        )
                        .child(
                            segmented_item("ru-mo", "Month", unit == ReadingUnit::Month, th)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.reading_unit = ReadingUnit::Month;
                                    cx.notify();
                                })),
                        )
                        .child(
                            segmented_item("ru-wk", "Week", unit == ReadingUnit::Week, th)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.reading_unit = ReadingUnit::Week;
                                    cx.notify();
                                })),
                        )
                        .child(
                            segmented_item("ru-day", "Day", unit == ReadingUnit::Day, th).on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.reading_unit = ReadingUnit::Day;
                                    cx.notify();
                                }),
                            ),
                        ),
                )
                .when(unit != ReadingUnit::All, |d| {
                    d.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                button(
                                    "rp-prev",
                                    "",
                                    Some(Icon::CaretLeft),
                                    ButtonVariant::Secondary,
                                    false,
                                    th,
                                )
                                .w(th.sz(28.0))
                                .h(th.sz(28.0))
                                .px(px(0.0))
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.step_reading_period(-1, cx);
                                    },
                                )),
                            )
                            .child(
                                div()
                                    .min_w(th.sz(120.0))
                                    .text_center()
                                    .text_size(gpui::rems(13.0 / 16.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(th.text)
                                    .child(period_label.clone()),
                            )
                            .child(
                                button(
                                    "rp-next",
                                    "",
                                    Some(Icon::CaretRight),
                                    ButtonVariant::Secondary,
                                    false,
                                    th,
                                )
                                .w(th.sz(28.0))
                                .h(th.sz(28.0))
                                .px(px(0.0))
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.step_reading_period(1, cx);
                                    },
                                )),
                            )
                            .when(anchor != summary.today, |row| {
                                row.child(
                                    button(
                                        "rp-today",
                                        "Today",
                                        None,
                                        ButtonVariant::Ghost,
                                        false,
                                        th,
                                    )
                                    .h(th.sz(28.0))
                                    .px(th.sz(9.0))
                                    .text_size(gpui::rems(12.0 / 16.0))
                                    .on_click(cx.listener(
                                        |this, _, _, cx| {
                                            this.reading_anchor_day = None;
                                            cx.notify();
                                        },
                                    )),
                                )
                            }),
                    )
                }),
        )
        .child(
            segmented_track(th)
                .child(
                    segmented_item("rm-time", "Time", measure == ReadingMeasure::Time, th)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.reading_measure = ReadingMeasure::Time;
                            cx.notify();
                        })),
                )
                .child(
                    segmented_item(
                        "rm-chars",
                        if korean { "Syllables" } else { "Characters" },
                        measure == ReadingMeasure::Chars,
                        th,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.reading_measure = ReadingMeasure::Chars;
                        cx.notify();
                    })),
                ),
        );

    // Build the full "Characters read over time" graph (combining reader sessions
    // AND books marked read with start/end dates, matching pre-GPUI `library_reading.rs`).
    let running_total: Option<(RunningTotalData, String)> = if unit != ReadingUnit::Day {
        struct RunBookAcc {
            id: String,
            title: String,
            days: std::collections::BTreeMap<i32, (f64, f64)>, // (timed, hand_spread)
            finished: Option<u64>,
            by_hand: Option<(i32, i32)>,
        }

        let listening = tracker_settings.goal_listening;
        let day_start_hour = tracker_settings.day_start_hour;
        let mut all_run_books: Vec<RunBookAcc> = rs::with(|st| {
            st.books
                .iter()
                .filter(|(_, b)| b.korean == korean)
                .map(|(id, b)| RunBookAcc {
                    id: id.clone(),
                    title: b.title.clone(),
                    days: b
                        .days
                        .iter()
                        .filter_map(|(&k, d)| {
                            let gd = rs::goal_day(d, listening);
                            (gd.read_chars > 0).then_some((k, (gd.read_chars as f64, 0.0)))
                        })
                        .collect(),
                    finished: b.finished,
                    by_hand: None,
                })
                .collect()
        });

        // Merge books marked read with start/end dates from `known.json`.
        for m in app
            .store
            .known
            .read
            .iter()
            .filter(|m| m.korean == korean && (m.started.is_some() || m.finished.is_some()))
        {
            let han = if m.han > 0 {
                m.han
            } else if let Some(row) = app.store.books.iter().find(|b| b.id == m.id) {
                row.han_total
            } else {
                continue;
            };
            let Some(a) = m.started.or(m.finished) else {
                continue;
            };
            let marked = rs::local_day(m.read as f64, day_start_hour);
            let b_end = m.finished.unwrap_or(marked).max(a);

            let idx = match all_run_books.iter().position(|x| x.id == m.id) {
                Some(i) => i,
                None => {
                    all_run_books.push(RunBookAcc {
                        id: m.id.clone(),
                        title: m.title.clone(),
                        days: std::collections::BTreeMap::new(),
                        finished: None,
                        by_hand: None,
                    });
                    all_run_books.len() - 1
                }
            };
            let rb = &mut all_run_books[idx];
            let timed: f64 = rb.days.values().map(|d| d.0).sum();
            let left = (han as f64 - timed).max(0.0);
            let n = (b_end - a + 1).max(1);
            for d in a..a + n {
                rb.days.entry(d).or_default().1 += left / n as f64;
            }
            rb.by_hand = Some((a, b_end));
            if rb.title.trim().is_empty() {
                rb.title = m.title.clone();
            }
        }

        let first_read = all_run_books
            .iter()
            .filter_map(|b| b.days.keys().next())
            .min()
            .copied();

        let (rt_first, rt_end) = match &bounds {
            None => (
                first_read.unwrap_or(summary.today).min(summary.today - 6),
                summary.today + 1,
            ),
            Some((s, e, _)) => (*s, (*e).min(summary.today + 1).max(*s + 1)),
        };

        let mut by_day: std::collections::BTreeMap<i32, f64> = std::collections::BTreeMap::new();
        for b in &all_run_books {
            for (&d, &(r, h)) in b.days.range(rt_first..rt_end) {
                *by_day.entry(d).or_default() += r + h;
            }
        }
        let steps: Vec<(i32, f64)> = by_day.into_iter().filter(|s| s.1 > 0.0).collect();
        let total: u64 = steps.iter().map(|s| s.1).sum::<f64>().round() as u64;

        if total > 0 {
            let unit_word = if korean { "syllables" } else { "characters" };
            let subtitle = match &bounds {
                None => match first_read {
                    Some(d) => format!(
                        "{} {unit_word} since {}, added up day by day",
                        fmt_int(total),
                        rs::long_date(d)
                    ),
                    None => String::new(),
                },
                Some(_) => format!(
                    "{} {unit_word} in {period_label}, added up day by day",
                    fmt_int(total)
                ),
            };

            let mut rt_books: Vec<RunningTotalBook> = all_run_books
                .iter()
                .filter_map(|b| {
                    let days: Vec<(i32, f64)> = b
                        .days
                        .range(rt_first..rt_end)
                        .map(|(&k, &(r, h))| (k, r + h))
                        .filter(|d| d.1 > 0.0)
                        .collect();
                    let n: f64 = days.iter().map(|d| d.1).sum();
                    if n < 0.5 {
                        return None;
                    }
                    let mut acc = 0.0;
                    let half = days
                        .iter()
                        .find(|(_, c)| {
                            acc += c;
                            acc * 2.0 >= n
                        })
                        .map_or(days[0].0, |d| d.0);
                    let a = days[0].0;
                    let z = days[days.len() - 1].0;
                    let when = if a == z {
                        format!("on {}", rs::long_date(a))
                    } else {
                        format!("{} – {}", rs::long_date(a), rs::long_date(z))
                    };
                    let mut hover_lines = vec![format!(
                        "{} {unit_word} read {when}",
                        fmt_int(n.round() as u64)
                    )];
                    if let Some((from, to)) = b.by_hand {
                        let timed_note = if b.days.values().any(|d| d.0 > 0.0) {
                            ", less what the reader timed"
                        } else {
                            ""
                        };
                        hover_lines.push(format!(
                            "Read {} – {} (Mark as read dates): spread evenly over those days{timed_note}",
                            rs::date(from),
                            rs::date(to)
                        ));
                    }
                    if let Some(f) = b.finished {
                        hover_lines.push(format!(
                            "Finished in the reader {}",
                            rs::long_date(rs::day_of(f, tracker_settings))
                        ));
                    }

                    let clean_title = b.title.trim();
                    let mut short: String = clean_title.chars().take(16).collect();
                    if clean_title.chars().count() > 16 {
                        short.push('…');
                    }
                    let has_cjk = clean_title
                        .chars()
                        .any(|c| hanstat::chars::is_han(c) || hanstat::korean::is_syllable(c));
                    let label = if has_cjk {
                        format!("《{short}》")
                    } else {
                        short
                    };
                    let clickable = app.store.books.iter().any(|row| row.id == b.id);

                    Some(RunningTotalBook {
                        id: b.id.clone(),
                        title: clean_title.to_owned(),
                        label,
                        half_day: half,
                        start_day: a,
                        end_day: z,
                        chars_in_period: n.round() as u64,
                        hover_lines,
                        clickable,
                    })
                })
                .collect();
            rt_books.sort_by_key(|b| std::cmp::Reverse(b.chars_in_period));

            Some((
                RunningTotalData {
                    first: rt_first,
                    end: rt_end,
                    steps,
                    total,
                    books: rt_books,
                },
                subtitle,
            ))
        } else {
            None
        }
    } else {
        None
    };

    // Build reading speed over time curve (actual ch/min)
    let mut speed_pts: Vec<(f32, f32)> = Vec::new();
    let mut max_speed_cpm = 100.0_f64;
    if !summary.days.is_empty() {
        let mut sorted_days: Vec<(i32, rs::Day)> =
            summary.days.iter().map(|(&k, &v)| (k, v)).collect();
        sorted_days.sort_by_key(|(k, _)| *k);
        let mut raw_speeds: Vec<(usize, f64)> = Vec::new();
        for (idx, (_, d)) in sorted_days.iter().enumerate() {
            if let Some(spd) = d.speed_over(tracker_settings.speed_audio, 120.0) {
                raw_speeds.push((idx, spd));
            }
        }
        if raw_speeds.len() >= 2 {
            max_speed_cpm = raw_speeds.iter().map(|(_, s)| *s).fold(100.0_f64, f64::max);
            let sn = raw_speeds.len().saturating_sub(1).max(1) as f32;
            for (i, (_, spd)) in raw_speeds.iter().enumerate() {
                speed_pts.push((i as f32 / sn, (*spd / max_speed_cpm) as f32));
            }
        }
    }

    let mut kpi_row = div()
        .flex()
        .flex_wrap()
        .gap(px(12.0))
        .child(kpi_tile(
            "TIME READ",
            fmt_duration(counted_period.read_secs),
            match unit {
                ReadingUnit::Day => {
                    if tracker_settings.goal_listening {
                        "including listening".to_owned()
                    } else {
                        "listening left out".to_owned()
                    }
                }
                _ => format!(
                    "on {} {}",
                    fmt_int(active_days as u64),
                    if active_days == 1 { "day" } else { "days" }
                ),
            },
            th.mauve_ink,
            th,
        ))
        .child(kpi_tile(
            if korean {
                "HANGUL SYLLABLES READ"
            } else {
                "CHARACTERS READ"
            },
            fmt_int(counted_period.read_chars),
            if tracker_settings.goal_listening && period_day.listen_chars > 0 {
                "paged past + listened".to_owned()
            } else {
                "text paged past".to_owned()
            },
            th.text,
            th,
        ))
        .child(kpi_tile(
            "READING SPEED",
            speed_str,
            speed_split_sub.unwrap_or(speed_sub),
            th.blue_ink,
            th,
        ));

    // Streak (All time) or Longest streak (Year / Month / Week)
    match &bounds {
        None => {
            kpi_row = kpi_row.child(kpi_tile(
                "STREAK",
                format!(
                    "{} {}",
                    summary.read_streak.0,
                    if summary.read_streak.0 == 1 {
                        "day"
                    } else {
                        "days"
                    }
                ),
                format!("longest {} days", summary.read_streak.1),
                th.peach_ink,
                th,
            ));
        }
        Some((s, e, _)) if unit != ReadingUnit::Day => {
            let read_day = |d: i32| {
                summary
                    .days
                    .get(&d)
                    .is_some_and(|v| tracker_settings.goal_day(v).read_secs >= rs::DAY_READ_SECS)
            };
            let run = longest_run(*s, (*e).min(summary.today + 1), &read_day);
            kpi_row = kpi_row.child(kpi_tile(
                "LONGEST STREAK",
                format!("{} {}", run, if run == 1 { "day" } else { "days" }),
                format!("in a row, {period_label}"),
                th.peach_ink,
                th,
            ));
        }
        _ => {}
    }

    // Goal streak / Goal met / Goal (when a goal exists or was ever met)
    if summary.goal.is_some() || !summary.goal_days.is_empty() {
        let g_words = summary
            .goal
            .as_ref()
            .map_or_else(|| "no goal now".to_owned(), &goal_words);
        let met = |d: i32| summary.goal_days.contains(&d);
        kpi_row = match &bounds {
            None => kpi_row.child(kpi_tile(
                "GOAL STREAK",
                format!(
                    "{} {}",
                    summary.goal_streak.0,
                    if summary.goal_streak.0 == 1 {
                        "day"
                    } else {
                        "days"
                    }
                ),
                format!("{g_words} · longest {}", summary.goal_streak.1),
                th.green_ink,
                th,
            )),
            Some((s, _, _)) if unit == ReadingUnit::Day => match rs::goal_in(&summary.goals, *s) {
                Some(g) => kpi_row.child(kpi_tile(
                    "DAILY GOAL",
                    if met(*s) {
                        "Met ✓".to_owned()
                    } else {
                        "Not met".to_owned()
                    },
                    goal_words(&g),
                    if met(*s) { th.green_ink } else { th.muted },
                    th,
                )),
                None => kpi_row.child(kpi_tile(
                    "DAILY GOAL",
                    "—".to_owned(),
                    "no goal that day".to_owned(),
                    th.muted,
                    th,
                )),
            },
            Some((s, e, _)) => {
                let upto = (*e).min(summary.today + 1);
                let n = (*s..upto)
                    .filter(|d| rs::goal_in(&summary.goals, *d).is_some())
                    .count() as u64;
                let hit = (*s..upto).filter(|d| met(*d)).count() as u64;
                if n == 0 {
                    kpi_row.child(kpi_tile(
                        "GOAL MET",
                        "—".to_owned(),
                        "no goal in this period".to_owned(),
                        th.muted,
                        th,
                    ))
                } else {
                    let best_run = longest_run(*s, upto, &met);
                    kpi_row.child(kpi_tile(
                        "GOAL MET",
                        format!("{hit} of {n} {}", if n == 1 { "day" } else { "days" }),
                        format!("longest run {best_run}"),
                        th.green_ink,
                        th,
                    ))
                }
            }
        };
    }

    // Books finished tile
    kpi_row = kpi_row.child(kpi_tile(
        "BOOKS FINISHED",
        fmt_int(books_finished as u64),
        match unit {
            ReadingUnit::All => format!("of {} read in reader", summary.books.len()),
            _ => period_label.clone(),
        },
        th.teal_ink,
        th,
    ));

    // Listening tile (whenever at least 1 minute of listening occurred in the period)
    if period_day.listen_secs >= 60.0 {
        kpi_row = kpi_row.child(kpi_tile(
            "LISTENING",
            fmt_duration(period_day.listen_secs),
            format!(
                "{} {}",
                fmt_int(period_day.listen_chars),
                if korean { "syllables" } else { "chars" }
            ),
            th.teal_ink,
            th,
        ));
    }

    let mut out = div()
        .flex()
        .flex_col()
        .gap(px(18.0))
        .child(period_controls)
        .child(kpi_row)
        .child(
            card(th)
                .p(px(20.0))
                .flex()
                .flex_col()
                .gap(px(12.0))
                .child(kicker(
                    format!(
                        "{} · {}",
                        period_label.to_uppercase(),
                        match measure {
                            ReadingMeasure::Time => "MINUTES",
                            ReadingMeasure::Chars =>
                                if korean {
                                    "SYLLABLES"
                                } else {
                                    "CHARACTERS"
                                },
                        }
                    ),
                    th.subtext1,
                ))
                .child(bar_chart_interactive(
                    "read-act",
                    &bars,
                    200.0,
                    app.chart_hovered_bar
                        .and_then(|(cid, idx)| (cid == "read-act").then_some(idx)),
                    th,
                    cx,
                )),
        )
        .when_some(running_total, |root, (rt_data, rt_sub)| {
            root.child(
                card(th)
                    .p(px(20.0))
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .child(
                        div()
                            .flex()
                            .items_baseline()
                            .justify_between()
                            .flex_wrap()
                            .gap(px(8.0))
                            .child(kicker(
                                if korean {
                                    "SYLLABLES READ OVER TIME"
                                } else {
                                    "CHARACTERS READ OVER TIME"
                                },
                                th.subtext1,
                            ))
                            .when(!rt_sub.is_empty(), |row| {
                                row.child(
                                    div()
                                        .text_size(gpui::rems(12.0 / 16.0))
                                        .text_color(th.muted)
                                        .child(rt_sub),
                                )
                            }),
                    )
                    .child(running_total_chart(
                        rt_data,
                        app.chart_hovered_running_book,
                        th,
                        cx,
                    )),
            )
        })
        .when(speed_pts.len() >= 2, |root| {
            root.child(
                card(th)
                    .p(px(20.0))
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .child(kicker(
                        if korean {
                            "READING SPEED TREND (SYLLABLES/MIN)"
                        } else {
                            "READING SPEED TREND (CH/MIN)"
                        },
                        th.subtext1,
                    ))
                    .child(speed_trend_chart(
                        speed_pts.clone(),
                        max_speed_cpm,
                        150.0,
                        th.teal,
                        th,
                    )),
            )
        })
        .child(
            card(th)
                .p(px(20.0))
                .flex()
                .flex_col()
                .gap(px(12.0))
                .child(kicker(format!("{cal_year} READING CALENDAR"), th.subtext1))
                .child(
                    div()
                        .id("year-cal-scroll")
                        .w_full()
                        .overflow_x_scroll()
                        .child(activity_heatmap_interactive(
                            "lib-yr-hm",
                            &year_cells,
                            11.0,
                            3.0,
                            th,
                            cx,
                        )),
                ),
        );

    if unit == ReadingUnit::Day {
        let day_list = app
            .store
            .day_books
            .get(&anchor)
            .cloned()
            .unwrap_or_default();
        let mut day_card = card(th)
            .p(px(20.0))
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(kicker(
                format!("BOOKS READ ON {}", rs::long_date(anchor).to_uppercase()),
                th.mauve_ink,
            ));
        if day_list.is_empty() {
            day_card = day_card.child(
                div()
                    .text_size(gpui::rems(12.5 / 16.0))
                    .text_color(th.muted)
                    .child("No reading sessions recorded on this day."),
            );
        } else {
            let max_s = day_list[0].1.max(1.0);
            for (di, (btitle, bsecs, bchars)) in day_list.into_iter().enumerate() {
                let maybe_id = books
                    .iter()
                    .find(|b| b.title == btitle)
                    .map(|b| b.id.clone());
                let mut row = div()
                    .id(("day-book-row", di))
                    .flex()
                    .items_center()
                    .gap(px(12.0))
                    .px(px(10.0))
                    .py(px(7.0))
                    .rounded(px(8.0))
                    .hover(|s| s.bg(th.hover_fill))
                    .child(
                        div()
                            .when_some(
                                (!korean).then(|| app.chinese_ui_font_family()).flatten(),
                                |d, f| d.font_family(f),
                            )
                            .flex_1()
                            .min_w_0()
                            .text_size(gpui::rems(13.0 / 16.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(th.text)
                            .truncate()
                            .child(btitle),
                    )
                    .child(div().w(th.sz(140.0)).flex_shrink_0().child(progress_bar(
                        (bsecs / max_s) as f32,
                        5.0,
                        th.mauve,
                        th.lavender,
                        th,
                    )))
                    .child(
                        div()
                            .w(th.sz(88.0))
                            .flex_shrink_0()
                            .overflow_hidden()
                            .text_right()
                            .text_size(gpui::rems(12.0 / 16.0))
                            .text_color(th.subtext1)
                            .truncate()
                            .child(fmt_duration(bsecs)),
                    )
                    .child(
                        div()
                            .w(th.sz(112.0))
                            .flex_shrink_0()
                            .overflow_hidden()
                            .text_right()
                            .text_size(gpui::rems(12.0 / 16.0))
                            .text_color(th.muted)
                            .truncate()
                            .child(format!(
                                "{} {}",
                                fmt_int(bchars),
                                if korean { "syllables" } else { "chars" }
                            )),
                    );
                if let Some(bid) = maybe_id {
                    row = row
                        .cursor(CursorStyle::PointingHand)
                        .tooltip(tip("Click to open this book in Reader", th.dark))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.open_book_in_reader(&bid, cx);
                        }));
                }
                day_card = day_card.child(row);
            }
        }
        out = out.child(day_card);
    }

    // Books read in the reader (period-filtered, with Time, Chars, Speed, Started, Finished, Read %)
    let book_map: std::collections::HashMap<&str, &BookRow> =
        books.iter().map(|b| (b.id.as_str(), b)).collect();
    let mut reader_rows: Vec<(String, &rs::BookRow, rs::Day, Option<f64>)> = summary
        .books
        .iter()
        .filter_map(|(id, br)| {
            let day_tot = match &bounds {
                None => br.totals,
                Some((s, e, _)) => rs::sum_range(&br.days, *s, *e),
            };
            let counted = tracker_settings.goal_day(&day_tot);
            if counted.read_secs < 1.0 && counted.read_chars == 0 && br.finished.is_none() {
                return None;
            }
            if bounds.is_some() && counted.read_secs < 1.0 && counted.read_chars == 0 {
                return None;
            }
            let spd = day_tot.speed_over(tracker_settings.speed_audio, 60.0);
            Some((id.clone(), br, counted, spd))
        })
        .collect();
    reader_rows.sort_by(|a, b| b.2.read_secs.total_cmp(&a.2.read_secs));

    let _ = &top_books;
    if !reader_rows.is_empty() {
        let fmt_short_ts = |ts: u64| -> String {
            let dn = rs::day_of(ts, tracker_settings);
            let (y, m, d) = rs::civil(dn as i64);
            format!("{y:04}-{m:02}-{d:02}")
        };
        let mut rows = div().min_w_full().flex().flex_col().gap(px(4.0)).child(
            div()
                .flex()
                .items_center()
                .gap(th.sz(10.0))
                .px(th.sz(10.0))
                .py(th.sz(6.0))
                .border_b_1()
                .border_color(th.hairline)
                .text_size(gpui::rems(11.0 / 16.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(th.muted)
                .child(div().flex_1().min_w(th.sz(160.0)).child("BOOK"))
                .child(
                    div()
                        .w(th.sz(82.0))
                        .flex_shrink_0()
                        .text_right()
                        .child("TIME"),
                )
                .child(
                    div()
                        .w(th.sz(96.0))
                        .flex_shrink_0()
                        .text_right()
                        .child(if korean { "SYLLABLES" } else { "CHARS" }),
                )
                .child(
                    div()
                        .w(th.sz(76.0))
                        .flex_shrink_0()
                        .text_right()
                        .child("SPEED"),
                )
                .child(
                    div()
                        .w(th.sz(96.0))
                        .flex_shrink_0()
                        .text_right()
                        .child("STARTED"),
                )
                .child(
                    div()
                        .w(th.sz(96.0))
                        .flex_shrink_0()
                        .text_right()
                        .child("FINISHED"),
                )
                .child(
                    div()
                        .w(th.sz(62.0))
                        .flex_shrink_0()
                        .text_right()
                        .child("READ"),
                ),
        );
        for (i, (id, br, counted, spd)) in reader_rows.iter().take(40).enumerate() {
            let lib_book = book_map.get(id.as_str()).copied();
            let id_open = id.clone();
            let id_ctx = id.clone();
            let in_library = lib_book.is_some();
            let completed = br.finished.is_some() || lib_book.is_some_and(|lb| lb.marked_read);
            let pct_text = if completed {
                "100%".to_owned()
            } else if let Some(lb) = lib_book
                && lb.progress > 0.0
            {
                if lb.progress < 0.01 {
                    "<1%".to_owned()
                } else {
                    format!("{:.0}%", lb.progress * 100.0)
                }
            } else {
                "—".to_owned()
            };
            let title_display = lib_book
                .map(|b| b.title.clone())
                .unwrap_or_else(|| br.title.clone());
            let started_str = br
                .first_read
                .map(&fmt_short_ts)
                .unwrap_or_else(|| "—".to_owned());
            let finished_str = br
                .finished
                .map(&fmt_short_ts)
                .unwrap_or_else(|| "—".to_owned());
            let speed_cell = spd
                .map(|v| format!("{v:.0}/m"))
                .unwrap_or_else(|| "—".to_owned());
            let mut row = div()
                .id(("top-read-book", i))
                .flex()
                .items_center()
                .gap(th.sz(10.0))
                .px(th.sz(10.0))
                .py(th.sz(7.0))
                .rounded(px(8.0))
                .hover(|s| s.bg(th.hover_fill))
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        this.home_cover_menu = None;
                        this.open_menu = None;
                        this.stats_book_menu = Some(StatsBookMenu {
                            book_id: id_ctx.clone(),
                            in_library,
                            position: ev.position,
                        });
                        cx.notify();
                    }),
                )
                .child(
                    div()
                        .when_some(
                            (!korean).then(|| app.chinese_ui_font_family()).flatten(),
                            |d, f| d.font_family(f),
                        )
                        .flex_1()
                        .min_w(th.sz(160.0))
                        .text_size(gpui::rems(13.0 / 16.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(th.text)
                        .truncate()
                        .child(title_display),
                )
                .child(
                    div()
                        .w(th.sz(82.0))
                        .flex_shrink_0()
                        .overflow_hidden()
                        .text_right()
                        .text_size(gpui::rems(12.0 / 16.0))
                        .text_color(th.subtext1)
                        .truncate()
                        .child(if counted.read_secs >= 1.0 {
                            fmt_duration(counted.read_secs)
                        } else {
                            "—".to_owned()
                        }),
                )
                .child(
                    div()
                        .w(th.sz(96.0))
                        .flex_shrink_0()
                        .overflow_hidden()
                        .text_right()
                        .text_size(gpui::rems(12.0 / 16.0))
                        .text_color(th.subtext1)
                        .truncate()
                        .child(if counted.read_chars > 0 {
                            fmt_int(counted.read_chars)
                        } else {
                            "—".to_owned()
                        }),
                )
                .child(
                    div()
                        .w(th.sz(76.0))
                        .flex_shrink_0()
                        .overflow_hidden()
                        .text_right()
                        .text_size(gpui::rems(12.0 / 16.0))
                        .text_color(th.blue_ink)
                        .truncate()
                        .child(speed_cell),
                )
                .child(
                    div()
                        .w(th.sz(96.0))
                        .flex_shrink_0()
                        .overflow_hidden()
                        .text_right()
                        .text_size(gpui::rems(11.5 / 16.0))
                        .text_color(th.muted)
                        .truncate()
                        .child(started_str),
                )
                .child(
                    div()
                        .w(th.sz(96.0))
                        .flex_shrink_0()
                        .overflow_hidden()
                        .text_right()
                        .text_size(gpui::rems(11.5 / 16.0))
                        .text_color(if br.finished.is_some() {
                            th.green_ink
                        } else {
                            th.muted
                        })
                        .truncate()
                        .child(finished_str),
                )
                .child(
                    div()
                        .w(th.sz(62.0))
                        .flex_shrink_0()
                        .overflow_hidden()
                        .text_right()
                        .text_size(gpui::rems(12.0 / 16.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(if completed { th.green_ink } else { th.subtext1 })
                        .truncate()
                        .child(pct_text),
                );
            if in_library {
                row = row
                    .cursor(CursorStyle::PointingHand)
                    .tooltip(tip(
                        "Click to resume in Reader · Right-click for options",
                        th.dark,
                    ))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.open_book_in_reader(&id_open, cx);
                    }));
            } else {
                row = row.tooltip(tip("Right-click to delete reading stats", th.dark));
            }
            rows = rows.child(row);
        }
        out = out.child(
            card(th)
                .p(px(20.0))
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(kicker(
                    format!("BOOKS READ IN THE READER · {}", period_label.to_uppercase()),
                    th.subtext1,
                ))
                .child(
                    div()
                        .id("stats-reader-books-scroll")
                        .overflow_x_scroll()
                        .child(rows),
                ),
        );
    }

    out
}

fn render_vocabulary_stats(app: &YeduApp, th: &YeduTheme, cx: &mut Context<YeduApp>) -> Div {
    let korean = app.library_korean;
    let Some(stats) = app.lib_vocab_stats.as_ref().filter(|s| s.korean == korean) else {
        return card(th)
            .p(px(28.0))
            .text_size(gpui::rems(13.5 / 16.0))
            .text_color(th.subtext1)
            .child(if app.lib_stats_loading {
                "Counting vocabulary across your Library's word profiles…"
            } else {
                "Vocabulary statistics need saved word profiles. Analyse books to populate this view."
            });
    };

    let uniq_known_pct = if stats.unique_words > 0 {
        (stats.known_unique_words as f64 / stats.unique_words as f64) * 100.0
    } else {
        0.0
    };
    let char_known_pct = if stats.unique_chars > 0 {
        (stats.known_chars as f64 / stats.unique_chars as f64) * 100.0
    } else {
        0.0
    };
    let ks = &stats.knowledge_summary;
    let run_diff = Difficulty::from_percent(stats.known_running_pct);
    let (_, _, run_col, run_lbl) = th.difficulty_style(run_diff);

    let spread_bars: Vec<BarItem> = stats
        .spread_bars
        .iter()
        .map(|(lbl, count)| BarItem {
            label: SharedString::from(lbl.clone()),
            value: *count as f32,
            color: th.blue,
            tooltip_title: Some(format!("Appears in {lbl} book(s)")),
            tooltip_detail: Some(format!("{} unique words", fmt_int(*count))),
            book_id: None,
            drill_day: None,
        })
        .collect();

    let mut out = div()
        .flex()
        .flex_col()
        .gap(px(18.0))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .flex_wrap()
                .gap(px(8.0))
                .child(
                    div()
                        .text_size(gpui::rems(12.5 / 16.0))
                        .text_color(th.subtext1)
                        .child(format!(
                            "Measured across {} of {} books · Sources: {}",
                            stats.profiled_books, stats.total_books, ks.anki_source
                        )),
                )
                .when(stats.skip_hapax, |d| {
                    d.child(pill_badge(
                        "Single-occurrence words excluded",
                        th.surface2,
                        th.muted,
                        th.dark,
                    ))
                }),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap(px(12.0))
                .child(kpi_tile(
                    "UNIQUE WORDS",
                    fmt_int(stats.unique_words as u64),
                    format!(
                        "{} in 1 book · {} in all",
                        fmt_int(stats.only_one_book as u64),
                        fmt_int(stats.in_every_book as u64)
                    ),
                    th.text,
                    th,
                ))
                .child(kpi_tile(
                    if korean {
                        "UNIQUE SYLLABLES"
                    } else {
                        "UNIQUE CHARACTERS"
                    },
                    fmt_int(stats.unique_chars as u64),
                    format!("{} occurrences in all", fmt_int(stats.total_chars)),
                    th.text,
                    th,
                ))
                .child(kpi_tile(
                    "WORDS FOR 98%",
                    fmt_int(stats.cover_at[3] as u64),
                    format!(
                        "{} for 95% · {} for 90%",
                        fmt_int(stats.cover_at[2] as u64),
                        fmt_int(stats.cover_at[1] as u64)
                    ),
                    th.blue_ink,
                    th,
                ))
                .child(kpi_tile(
                    "WORDS KNOWN (RUNNING)",
                    format!("{:.1}%", stats.known_running_pct),
                    run_lbl.to_owned(),
                    run_col,
                    th,
                ))
                .child(kpi_tile(
                    "UNIQUE WORDS KNOWN",
                    format!("{uniq_known_pct:.1}%"),
                    format!(
                        "{} of {}",
                        fmt_int(stats.known_unique_words as u64),
                        fmt_int(stats.unique_words as u64)
                    ),
                    th.mauve_ink,
                    th,
                ))
                .child(kpi_tile(
                    if korean {
                        "SYLLABLES KNOWN"
                    } else {
                        "CHARACTERS KNOWN"
                    },
                    format!("{char_known_pct:.1}%"),
                    format!(
                        "{} of {}",
                        fmt_int(stats.known_chars as u64),
                        fmt_int(stats.unique_chars as u64)
                    ),
                    th.green_ink,
                    th,
                )),
        )
        .child(
            div()
                .flex()
                .gap(px(18.0))
                .child(
                    card(th)
                        .flex_1()
                        .min_w_0()
                        .p(px(20.0))
                        .flex()
                        .flex_col()
                        .gap(px(10.0))
                        .child(kicker("LIBRARY COVERAGE CURVE", th.subtext1))
                        .child(coverage_curve(
                            CoverageCurveProps {
                                chart_id: "lib-cov",
                                points: stats.coverage_curve.clone(),
                                total_unique_words: stats.unique_words as u64,
                                words_for_95: Some(stats.cover_at[2] as u64).filter(|&w| w > 0),
                                words_for_98: Some(stats.cover_at[3] as u64).filter(|&w| w > 0),
                                scope_label: "your library",
                                height_px: 210.0,
                                line_color: th.mauve,
                            },
                            app.chart_hovered_cov
                                .and_then(|(cid, idx)| (cid == "lib-cov").then_some(idx)),
                            th,
                            cx,
                        )),
                )
                .child(
                    card(th)
                        .flex_1()
                        .min_w_0()
                        .p(px(20.0))
                        .flex()
                        .flex_col()
                        .gap(px(10.0))
                        .child(kicker("WORD SPREAD ACROSS BOOKS", th.subtext1))
                        .child(bar_chart_interactive(
                            "vocab-spread",
                            &spread_bars,
                            210.0,
                            app.chart_hovered_bar
                                .and_then(|(cid, idx)| (cid == "vocab-spread").then_some(idx)),
                            th,
                            cx,
                        )),
                ),
        );

    // Top 100 widespread unknown words across the library with 1-click "+ Mark known"!
    if !stats.widespread_unknown.is_empty() {
        let shown = stats.widespread_unknown.len().min(100);
        let rows_arc = std::sync::Arc::new(stats.widespread_unknown[..shown].to_vec());
        let row_h = (38.0 * th.ui_scale).round();
        let list_h = ((shown as f32) * row_h).min(520.0 * th.ui_scale);
        let th_c = *th;
        let ent = cx.entity().clone();
        let list_el = bind_nested_uniform_list_scroll(
            gpui::uniform_list("widespread-unknown-list", shown, move |range, _win, _cx| {
                let mut out = Vec::with_capacity(range.len());
                for i in range {
                    let Some((word, bcount, occ)) = rows_arc.get(i) else {
                        continue;
                    };
                    let word_mark = word.clone();
                    let ent_c = ent.clone();
                    out.push(
                        div()
                            .w_full()
                            .h(px(row_h))
                            .flex()
                            .items_center()
                            .px(th_c.sz(16.0))
                            .border_b_1()
                            .border_color(with_alpha(th_c.hairline, 0.45))
                            .child(
                                div()
                                    .w(th_c.sz(40.0))
                                    .flex_shrink_0()
                                    .text_size(gpui::rems(12.0 / 16.0))
                                    .text_color(th_c.muted)
                                    .child(format!("{}", i + 1)),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(gpui::rems(15.0 / 16.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(th_c.text)
                                    .truncate()
                                    .child(word.clone()),
                            )
                            .child(
                                div()
                                    .w(th_c.sz(110.0))
                                    .flex_shrink_0()
                                    .overflow_hidden()
                                    .text_right()
                                    .text_size(gpui::rems(12.5 / 16.0))
                                    .text_color(th_c.subtext1)
                                    .truncate()
                                    .child(format!("{bcount} books")),
                            )
                            .child(
                                div()
                                    .w(th_c.sz(110.0))
                                    .flex_shrink_0()
                                    .overflow_hidden()
                                    .text_right()
                                    .text_size(gpui::rems(12.5 / 16.0))
                                    .text_color(th_c.muted)
                                    .truncate()
                                    .child(format!("{}×", fmt_int(*occ))),
                            )
                            .child(
                                div()
                                    .w(th_c.sz(96.0))
                                    .flex_shrink_0()
                                    .flex()
                                    .justify_end()
                                    .child(
                                        button(
                                            ("widespread-mark", i),
                                            "+ Known",
                                            None,
                                            ButtonVariant::Secondary,
                                            false,
                                            &th_c,
                                        )
                                        .h(th_c.sz(26.0))
                                        .px(th_c.sz(9.0))
                                        .text_size(gpui::rems(11.5 / 16.0))
                                        .on_click(
                                            move |_, _, cx| {
                                                ent_c.update(cx, |this, cx| {
                                                    let is_ko = this.library_korean;
                                                    this.mark_word_known_for(&word_mark, is_ko, cx);
                                                });
                                            },
                                        ),
                                    ),
                            )
                            .into_any_element(),
                    );
                }
                out
            })
            .w_full()
            .h(px(list_h)),
            app.nested_list_scroll("widespread-unknown-list"),
        );

        let tbl = card(th)
            .flex()
            .flex_col()
            .child(
                div()
                    .px(px(16.0))
                    .py(px(12.0))
                    .border_b_1()
                    .border_color(th.hairline)
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(kicker(
                        format!("MOST WIDESPREAD UNKNOWN WORDS (TOP {shown})"),
                        th.subtext1,
                    ))
                    .child(
                        div()
                            .text_size(gpui::rems(12.0 / 16.0))
                            .text_color(th.muted)
                            .child("Click + to mark known immediately"),
                    ),
            )
            .child(list_el);
        out = out.child(tbl);
    }

    out
}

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
mod tests {
    use super::cmp_marked_read;
    use crate::store::BookRow;
    use std::path::PathBuf;

    fn sample_book(title: &str, marked_read: bool, marked_read_at: Option<u64>) -> BookRow {
        BookRow {
            id: title.to_owned(),
            title: title.to_owned(),
            path: PathBuf::new(),
            korean: false,
            variant: String::new(),
            format: "EPUB".to_owned(),
            segmenter: String::new(),
            han_total: 1000,
            han_unique: 100,
            words_total: 500,
            words_unique: 100,
            words_for_98: 90,
            known_pct: None,
            unique_known_pct: None,
            unknown_words: None,
            difficulty: None,
            analysed: 0,
            last_read: None,
            read_secs: 0.0,
            read_chars: 0,
            finished: false,
            marked_read,
            marked_read_at,
            progress: 0.0,
            est_minutes_left: 0.0,
        }
    }

    #[test]
    fn marked_read_sort_groups_read_status_and_orders_timestamps() {
        let mut books = [
            sample_book("Unread B", false, None),
            sample_book("Read Older", true, Some(100)),
            sample_book("Unread A", false, None),
            sample_book("Read Newer", true, Some(200)),
        ];

        // Descending (default first click): marked-read books first, newest marked first,
        // then unread books A–Z.
        books.sort_by(|a, b| cmp_marked_read(a, b, false));
        let desc_titles: Vec<&str> = books.iter().map(|b| b.title.as_str()).collect();
        assert_eq!(
            desc_titles,
            vec!["Read Newer", "Read Older", "Unread A", "Unread B"]
        );

        // Ascending (second click): unread books first A–Z, then marked-read oldest to newest.
        books.sort_by(|a, b| cmp_marked_read(a, b, true));
        let asc_titles: Vec<&str> = books.iter().map(|b| b.title.as_str()).collect();
        assert_eq!(
            asc_titles,
            vec!["Unread A", "Unread B", "Read Older", "Read Newer"]
        );
    }
}

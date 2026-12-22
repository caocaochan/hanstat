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
    kicker, pill_badge, placeholder_message, progress_bar, segmented_item, segmented_track,
    sub_tab, tip,
};
use crate::icons::{Icon, icon};
use crate::store::{BookRow, book_fallback_accent, fmt_duration, fmt_int};
use crate::theme::{YeduTheme, with_alpha};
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
                        d.child(
                            button(
                                "lib-reanalyse-btn",
                                "Reanalyse all",
                                Some(Icon::ArrowClockwise),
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
    use HistCol::*;
    match col {
        Title => (200.0, 160.0, 1600.0),
        Chars => (94.0, 64.0, 260.0),
        Unique | Words | Sessions => (84.0, 60.0, 260.0),
        Progress => (84.0, 64.0, 260.0),
        TimeRead | Time | TimeLeft | Listened => (92.0, 68.0, 260.0),
        Known => (136.0, 90.0, 360.0),
        Difficulty => (116.0, 80.0, 280.0),
        Style => (72.0, 54.0, 220.0),
        Language => (104.0, 70.0, 220.0),
        Format => (80.0, 56.0, 180.0),
        Segmenter => (110.0, 70.0, 260.0),
        Sections => (90.0, 64.0, 200.0),
        Analysed | FirstRead | Finished => (104.0, 70.0, 260.0),
        LastRead | DateRead => (106.0, 80.0, 260.0),
        Speed => (92.0, 64.0, 220.0),
        UniqueChars | Words98 | ReadChars | DaysRead | Unknown => (100.0, 64.0, 260.0),
        KnownUnique | KnownChars | UnknownDensity => (110.0, 70.0, 260.0),
        Series => (180.0, 90.0, 600.0),
        Field(_) => match custom_ty {
            Some(FieldType::Text) => (156.0, 80.0, 600.0),
            _ => (124.0, 76.0, 360.0),
        },
        Read => (68.0, 48.0, 180.0),
    }
}

/// Whether a column sorts ascending on its first click.
fn sort_first_asc(col: HistCol, ty: Option<FieldType>) -> bool {
    use HistCol::*;
    match col {
        // Shortest, easiest, quickest and plainest first.
        Title | Chars | Difficulty | Style | Time | TimeLeft => true,
        Language | Segmenter | Format | Series => true,
        Field(_) => matches!(ty, Some(FieldType::Text | FieldType::Date)),
        _ => false,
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
        .filter(|s| s.lang == app.library_lang);
    let style_on = app.store.settings.writing_style;
    let columns = &app.store.columns;
    let sort_col = match app.library_sort {
        LibrarySort::Col(c) => Some(c),
        LibrarySort::Recent => None,
    };

    // Series come from the titles, worked out while the column, search, or filters are in use.
    let need_series = columns.is_shown(HistCol::Series)
        || sort_col == Some(HistCol::Series)
        || !query.is_empty()
        || !columns.filters.is_empty();
    type SeriesCacheKey = (u64, Lang, bool, usize);
    thread_local! {
        static SERIES_CACHE: std::cell::RefCell<Option<(SeriesCacheKey, Rc<SeriesMap>)>> =
            const { std::cell::RefCell::new(None) };
    }
    let series = if need_series {
        let key: SeriesCacheKey = (
            app.store.books_rev,
            app.library_lang,
            app.library_all_langs,
            books.len(),
        );
        SERIES_CACHE.with(|c| {
            if let Some((k, m)) = c.borrow().as_ref()
                && *k == key
            {
                return m.clone();
            }
            let m = Rc::new(book_columns::series_of_with_overrides(
                books,
                &app.store.settings.book_series,
            ));
            *c.borrow_mut() = Some((key, m.clone()));
            m
        })
    } else {
        Rc::new(SeriesMap::new())
    };
    let ctx = ColCtx {
        columns,
        vocab: vocab_stats,
        style_on,
        series,
        now: hanstat::history::now(),
        today: rs::with(|s| rs::local_day(rs::now(), s.settings.day_start_hour)),
    };

    type LibFilterCacheKey = (
        u64,
        (Lang, bool),
        String,
        (Option<Difficulty>, ReadFilter),
        (LibrarySort, bool),
        usize,
        (bool, i32),
        (usize, usize),
        u64,
        u64,
    );
    thread_local! {
        static LIB_FILTER_CACHE: std::cell::RefCell<Option<(LibFilterCacheKey, Vec<usize>)>> =
            const { std::cell::RefCell::new(None) };
    }
    let filter_cache_key: LibFilterCacheKey = (
        app.store.books_rev,
        (app.library_lang, app.library_all_langs),
        query.clone(),
        (app.library_diff_filter, app.library_read),
        (app.library_sort, app.library_sort_asc),
        vocab_stats.map(|s| s as *const _ as usize).unwrap_or(0),
        (
            app.store.settings.writing_style,
            (app.store.settings.style_weight * 100.0).round() as i32,
        ),
        (columns.fields.len(), columns.filters.len()),
        app.store.columns_rev,
        rs::revision(),
    );
    let filtered_indices: Vec<usize> = LIB_FILTER_CACHE.with(|c| {
        if let Some((k, v)) = c.borrow().as_ref()
            && *k == filter_cache_key
        {
            return v.clone();
        }
        let parsed_q = SearchQuery::new(&query);
        let day_of_fn = |t: f64| rs::local_day(t, 0);
        let mut idxs: Vec<usize> = books
            .iter()
            .enumerate()
            .filter_map(|(i, b)| {
                if !query.is_empty() {
                    let series_name = ctx.series.get(&b.id).map(|(n, _)| n.as_str());
                    let hay = std::iter::once(b.title.as_str())
                        .chain(series_name)
                        .chain(columns.texts(&b.id));
                    if !parsed_q.matches(hay) {
                        return None;
                    }
                }
                if !app
                    .library_read
                    .passes_with_progress(b.marked_read, b.progress)
                {
                    return None;
                }
                if let Some(d) = app.library_diff_filter
                    && ctx.difficulty(b) != Some(d)
                {
                    return None;
                }
                for (col, fl) in &columns.filters {
                    let v = ctx.val(*col, b);
                    if !fl.passes(&v, ctx.today, &day_of_fn) {
                        return None;
                    }
                }
                Some(i)
            })
            .collect();

        let asc = app.library_sort_asc;
        let apply_dir = |ord: std::cmp::Ordering| if asc { ord } else { ord.reverse() };
        match app.library_sort {
            LibrarySort::Recent => {
                idxs.sort_by(|&ai, &bi| apply_dir(books[ai].analysed.cmp(&books[bi].analysed)));
            }
            LibrarySort::Col(HistCol::Title) => {
                idxs.sort_by_cached_key(|&i| books[i].title.to_lowercase());
                if !asc {
                    idxs.reverse();
                }
            }
            LibrarySort::Col(HistCol::Read) => {
                idxs.sort_by(|&ai, &bi| cmp_marked_read(&books[ai], &books[bi], asc));
            }
            LibrarySort::Col(col) => {
                let mut keyed: Vec<(Key, usize)> =
                    idxs.iter().map(|&i| (ctx.key(col, &books[i]), i)).collect();
                keyed.sort_by(|a, b| apply_dir(a.0.cmp(&b.0)));
                idxs = keyed.into_iter().map(|(_, i)| i).collect();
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

    let diff_label = match app.library_diff_filter {
        None => "Difficulty: Any",
        Some(Difficulty::Easy) => "Difficulty: Easy",
        Some(Difficulty::Moderate) => "Difficulty: Moderate",
        Some(Difficulty::Challenging) => "Difficulty: Challenging",
        Some(Difficulty::Hard) => "Difficulty: Hard",
        Some(Difficulty::VeryHard) => "Difficulty: Very hard",
    };

    let diff_picker_row = app.lib_diff_menu_open.then(|| {
        let opts: [(&'static str, &'static str, Option<Difficulty>, &'static str); 6] = [
            ("flt-all", "Any", None, "Show books of all difficulty bands"),
            (
                "flt-easy",
                "Easy",
                Some(Difficulty::Easy),
                "Easy (98%+ known) — smooth extensive reading",
            ),
            (
                "flt-mod",
                "Moderate",
                Some(Difficulty::Moderate),
                "Moderate (95–98% known) — ideal comfort zone",
            ),
            (
                "flt-chal",
                "Challenging",
                Some(Difficulty::Challenging),
                "Challenging (90–95% known) — frequent lookups",
            ),
            (
                "flt-hard",
                "Hard",
                Some(Difficulty::Hard),
                "Hard (80–90% known) — intensive reading / pre-study",
            ),
            (
                "flt-vhard",
                "Very hard",
                Some(Difficulty::VeryHard),
                "Very hard (<80% known) — heavy unknown vocabulary",
            ),
        ];
        card(th)
            .mb(px(12.0))
            .px(px(12.0))
            .py(px(9.0))
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(6.0))
            .child(kicker("DIFFICULTY", th.muted))
            .children(opts.into_iter().map(|(id, label, target, desc)| {
                let active = app.library_diff_filter == target;
                button(
                    id,
                    label,
                    if active { Some(Icon::Check) } else { None },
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
                .text_size(gpui::rems(11.5 / 16.0))
                .tooltip(tip(desc, th.dark))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.library_diff_filter = target;
                    this.lib_diff_menu_open = false;
                    cx.notify();
                }))
            }))
    });

    let mut read_track = segmented_track(th);
    for (id, label, f, desc) in [
        (
            "flt-read-all",
            "All",
            ReadFilter::All,
            "Show read and unread books",
        ),
        (
            "flt-read-no",
            "Unread",
            ReadFilter::Unread,
            "Hide books marked as read (started books stay)",
        ),
        (
            "flt-read-prog",
            "In progress",
            ReadFilter::InProgress,
            "Books started (>0%) and not yet marked read",
        ),
        (
            "flt-read-yes",
            "Read",
            ReadFilter::Read,
            "Only books marked as read",
        ),
    ] {
        read_track = read_track.child(
            segmented_item(id, label, app.library_read == f, th)
                .h(th.sz(22.0))
                .px(th.sz(10.0))
                .text_size(gpui::rems(12.0 / 16.0))
                .tooltip(tip(desc, th.dark))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.set_library_read(f);
                    cx.notify();
                })),
        );
    }

    let controls = div()
        .flex()
        .items_center()
        .justify_between()
        .flex_wrap()
        .gap(px(12.0))
        .pb(px(14.0))
        .child(
            div()
                .flex()
                .items_center()
                .flex_wrap()
                .gap(px(8.0))
                .child(div().w(th.sz(240.0)).child(search_bar))
                .child(read_track)
                .child(
                    button(
                        "lib-diff-dd-btn",
                        diff_label,
                        Some(if app.lib_diff_menu_open {
                            Icon::CaretUp
                        } else {
                            Icon::CaretDown
                        }),
                        if app.lib_diff_menu_open || app.library_diff_filter.is_some() {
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
                        this.lib_diff_menu_open = !this.lib_diff_menu_open;
                        cx.notify();
                    })),
                )
                .child(
                    button(
                        "lib-col-filters-btn",
                        if columns.filters.is_empty() {
                            "Column filters".to_owned()
                        } else {
                            format!("Column filters ({})", columns.filters.len())
                        },
                        Some(Icon::Gear),
                        if app.lib_filter_menu_open || !columns.filters.is_empty() {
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
                        this.lib_filter_menu_open = !this.lib_filter_menu_open;
                        if this.lib_filter_menu_open && this.lib_filter_col.is_none() {
                            this.lib_filter_col = this
                                .store
                                .columns
                                .fields
                                .first()
                                .map(|f| HistCol::Field(f.id))
                                .or(Some(HistCol::Series));
                        }
                        cx.notify();
                    })),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(
                    button(
                        "lib-auto-series-btn",
                        "Auto-detect series",
                        Some(Icon::Books),
                        ButtonVariant::Secondary,
                        books.is_empty(),
                        th,
                    )
                    .h(th.sz(28.0))
                    .px(th.sz(10.0))
                    .text_size(gpui::rems(12.0 / 16.0))
                    .tooltip(tip(
                        "Detect series names and volume numbers from book titles without overwriting manual series",
                        th.dark,
                    ))
                    .on_click(cx.listener(|this, _, _, cx| {
                        let matched = this.auto_detect_library_series(None, cx);
                        if matched > 0 {
                            this.push_toast(
                                format!("Detected series & volumes for {matched} book(s)"),
                                cx,
                            );
                        } else {
                            this.push_toast("No new series detected from titles", cx);
                        }
                    })),
                )
                .child(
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

    let custom_filters_drawer =
        (app.lib_filter_menu_open || !columns.filters.is_empty()).then(|| {
            let filter_input = app.lib_filter_input.update(cx, |input, cx| {
                input.render_with_theme(th, window, cx).into_any_element()
            });
            let mut col_choices: Vec<HistCol> = columns
                .fields
                .iter()
                .map(|f| HistCol::Field(f.id))
                .collect();
            for c in [
                HistCol::Series,
                HistCol::Chars,
                HistCol::Known,
                HistCol::TimeRead,
            ] {
                if !col_choices.contains(&c) {
                    col_choices.push(c);
                }
            }
            let active_col = app
                .lib_filter_col
                .filter(|c| col_choices.contains(c))
                .unwrap_or_else(|| col_choices[0]);
            let active_kind = active_col.filter_kind(&columns.fields);
            let mut active_chips = div().flex().flex_wrap().items_center().gap(px(6.0));
            for (fi, (col, fl)) in columns.filters.iter().enumerate() {
                let c_val = *col;
                let desc = if !fl.text.trim().is_empty() {
                    format!("“{}”", fl.text.trim())
                } else if !fl.picked.is_empty() {
                    fl.picked.iter().cloned().collect::<Vec<_>>().join(", ")
                } else if fl.min.is_some() || fl.max.is_some() {
                    format!(
                        "{}..{}",
                        fl.min.map(|v| format!("{v}")).unwrap_or_default(),
                        fl.max.map(|v| format!("{v}")).unwrap_or_default()
                    )
                } else if let Some(w) = fl.within {
                    format!("≤ {w}d ago")
                } else {
                    "filtered".to_owned()
                };
                active_chips = active_chips.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(5.0))
                        .px(px(8.0))
                        .py(px(3.0))
                        .rounded(px(7.0))
                        .bg(with_alpha(th.mauve, if th.dark { 0.22 } else { 0.14 }))
                        .border_1()
                        .border_color(with_alpha(th.mauve, 0.5))
                        .text_size(gpui::rems(11.5 / 16.0))
                        .text_color(th.mauve_ink)
                        .child(format!("{}: {desc}", columns.name(c_val)))
                        .child(
                            div()
                                .id(("rm-col-flt", fi))
                                .cursor(CursorStyle::PointingHand)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.store.columns.set_filter(
                                        c_val,
                                        hanstat::library_columns::Filter::default(),
                                    );
                                    this.store.columns_rev = this.store.columns_rev.wrapping_add(1);
                                    let _ = this.store.columns.save();
                                    cx.notify();
                                }))
                                .child("×"),
                        ),
                );
            }
            let mut box_el = card(th)
                .mb(px(12.0))
                .px(px(12.0))
                .py(px(9.0))
                .flex()
                .flex_col()
                .gap(px(8.0));
            if !columns.filters.is_empty() {
                box_el = box_el.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(active_chips)
                        .child(
                            button(
                                "clear-all-col-flts",
                                "Clear all",
                                None,
                                ButtonVariant::Ghost,
                                false,
                                th,
                            )
                            .h(th.sz(24.0))
                            .px(px(8.0))
                            .text_size(gpui::rems(11.0 / 16.0))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.store.columns.filters.clear();
                                this.store.columns_rev = this.store.columns_rev.wrapping_add(1);
                                let _ = this.store.columns.save();
                                cx.notify();
                            })),
                        ),
                );
            }
            if app.lib_filter_menu_open {
                let mut pick_row = div().flex().flex_wrap().items_center().gap(px(5.0));
                for (ci, c) in col_choices.iter().copied().enumerate() {
                    pick_row = pick_row.child(
                        button(
                            ("flt-col-pick", ci),
                            columns.name(c),
                            None,
                            if active_col == c {
                                ButtonVariant::Primary
                            } else {
                                ButtonVariant::Secondary
                            },
                            false,
                            th,
                        )
                        .h(th.sz(24.0))
                        .px(px(8.0))
                        .text_size(gpui::rems(11.0 / 16.0))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.lib_filter_col = Some(c);
                            cx.notify();
                        })),
                    );
                }
                let value_controls = if active_kind == hanstat::library_columns::FilterKind::Choice
                {
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .children(["Yes", "No"].into_iter().enumerate().map(|(yi, lbl)| {
                            button(
                                ("flt-yn", yi),
                                lbl,
                                None,
                                ButtonVariant::Secondary,
                                false,
                                th,
                            )
                            .h(th.sz(26.0))
                            .px(px(10.0))
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    let mut fl = hanstat::library_columns::Filter::default();
                                    fl.picked.insert(lbl.to_owned());
                                    fl.settle(false);
                                    this.store.columns.set_filter(active_col, fl);
                                    this.store.columns_rev = this.store.columns_rev.wrapping_add(1);
                                    let _ = this.store.columns.save();
                                    cx.notify();
                                },
                            ))
                        }))
                        .into_any_element()
                } else {
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(div().w(th.sz(220.0)).child(filter_input))
                        .child(
                            button(
                                "flt-col-apply",
                                "Apply filter",
                                None,
                                ButtonVariant::Primary,
                                false,
                                th,
                            )
                            .h(th.sz(26.0))
                            .px(px(10.0))
                            .text_size(gpui::rems(11.5 / 16.0))
                            .on_click(cx.listener(
                                move |this, _, win, cx| {
                                    let raw =
                                        this.lib_filter_input.read(cx).value.trim().to_owned();
                                    let mut fl = hanstat::library_columns::Filter::default();
                                    if !raw.is_empty() {
                                        match active_kind {
                                            hanstat::library_columns::FilterKind::Text => {
                                                fl.text = raw;
                                            }
                                            hanstat::library_columns::FilterKind::Range => {
                                                if let Some((a, b)) = raw.split_once("..") {
                                                    fl.min = a.trim().parse::<f64>().ok();
                                                    fl.max = b.trim().parse::<f64>().ok();
                                                } else if let Ok(v) = raw.parse::<f64>() {
                                                    fl.min = Some(v);
                                                }
                                            }
                                            hanstat::library_columns::FilterKind::Age => {
                                                if let Ok(days) = raw.parse::<u32>() {
                                                    fl.within = Some(days);
                                                }
                                            }
                                            hanstat::library_columns::FilterKind::Choice => {
                                                fl.picked.insert(raw);
                                            }
                                        }
                                        fl.settle(false);
                                    }
                                    this.store.columns.set_filter(active_col, fl);
                                    this.store.columns_rev = this.store.columns_rev.wrapping_add(1);
                                    let _ = this.store.columns.save();
                                    this.lib_filter_input.update(cx, |i, cx| i.clear(win, cx));
                                    cx.notify();
                                },
                            )),
                        )
                        .into_any_element()
                };
                box_el = box_el
                    .child(kicker("FILTER BY COLUMN", th.muted))
                    .child(pick_row)
                    .child(value_controls);
            }
            box_el
        });

    let columns_drawer = if app.lib_columns_open {
        let new_col_input = app.lib_new_col_input.update(cx, |input, cx| {
            input.render_with_theme(th, window, cx).into_any_element()
        });
        let chip_text = gpui::rems(11.5 / 16.0);
        let on_bg = with_alpha(th.mauve, if th.dark { 0.22 } else { 0.14 });
        let on_border = with_alpha(th.mauve, 0.55);
        let arrow_on = th.subtext1;
        let arrow_off = with_alpha(th.muted, 0.35);
        let hover_fill = th.hover_fill;

        // Shown columns, in the table's order: click to hide, arrows to move.
        let shown_list: Vec<HistCol> = columns.shown().collect();
        let last_si = shown_list.len().saturating_sub(1);
        let mut shown_chips = div().flex().items_center().flex_wrap().gap(px(6.0));
        for (si, &col) in shown_list.iter().enumerate() {
            let inactive = col == HistCol::Style && !style_on;
            let tip_text = if inactive {
                "Writing style rating is off, so this column is left out of the table. Turn it on in Settings → Analysis.".to_owned()
            } else {
                book_columns::header_tip(col, columns)
            };
            let can_left = si > 0;
            let can_right = si < last_si;
            let mut left = div()
                .id(("col-left", si))
                .pl(px(5.0))
                .pr(px(2.0))
                .py(px(5.0))
                .flex()
                .items_center()
                .rounded_l(px(7.0))
                .child(icon(
                    Icon::CaretLeft,
                    11.0,
                    false,
                    if can_left { arrow_on } else { arrow_off },
                ));
            if can_left {
                left = left
                    .cursor(CursorStyle::PointingHand)
                    .hover(move |s| s.bg(hover_fill))
                    .tooltip(tip("Move left", th.dark))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if this.store.columns.move_shown(col, true) {
                            let _ = this.store.columns.save();
                            cx.notify();
                        }
                    }));
            }
            let mut right = div()
                .id(("col-right", si))
                .pl(px(2.0))
                .pr(px(5.0))
                .py(px(5.0))
                .flex()
                .items_center()
                .rounded_r(px(7.0))
                .child(icon(
                    Icon::CaretRight,
                    11.0,
                    false,
                    if can_right { arrow_on } else { arrow_off },
                ));
            if can_right {
                right = right
                    .cursor(CursorStyle::PointingHand)
                    .hover(move |s| s.bg(hover_fill))
                    .tooltip(tip("Move right", th.dark))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if this.store.columns.move_shown(col, false) {
                            let _ = this.store.columns.save();
                            cx.notify();
                        }
                    }));
            }
            let label = div()
                .id(("col-hide", si))
                .px(px(4.0))
                .py(px(4.0))
                .flex()
                .items_center()
                .gap(px(5.0))
                .cursor(CursorStyle::PointingHand)
                .hover(move |s| s.bg(hover_fill))
                .text_size(chip_text)
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(if inactive { th.muted } else { th.mauve_ink })
                .tooltip(tip(tip_text, th.dark))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.store.columns.set_shown(col, false);
                    if this.library_sort == LibrarySort::Col(col) {
                        this.set_library_sort(LibrarySort::Recent, false);
                    }
                    let _ = this.store.columns.save();
                    cx.notify();
                }))
                .child(icon(
                    Icon::Check,
                    11.0,
                    true,
                    if inactive { th.muted } else { th.mauve_ink },
                ))
                .child(columns.name(col));
            shown_chips = shown_chips.child(
                div()
                    .flex()
                    .items_center()
                    .rounded(px(7.0))
                    .bg(if inactive { th.mantle } else { on_bg })
                    .border_1()
                    .border_color(if inactive { th.hairline } else { on_border })
                    .child(left)
                    .child(label)
                    .child(right),
            );
        }
        if shown_list.is_empty() {
            shown_chips = shown_chips.child(
                div()
                    .text_size(chip_text)
                    .text_color(th.muted)
                    .child("Only Book and Read are shown. Pick columns below."),
            );
        }

        // Every column not shown, grouped cleanly into categories so users scan instead of reading a flat pile.
        let mut hidden_core: Vec<HistCol> = Vec::new();
        let mut hidden_vocab: Vec<HistCol> = Vec::new();
        let mut hidden_progress: Vec<HistCol> = Vec::new();
        let mut hidden_custom: Vec<HistCol> = Vec::new();
        for &c in DEFAULTS.iter().chain(STATS.iter()) {
            if columns.is_shown(c) {
                continue;
            }
            match c {
                HistCol::Language
                | HistCol::Chars
                | HistCol::Words
                | HistCol::Unique
                | HistCol::UniqueChars
                | HistCol::Time
                | HistCol::Series
                | HistCol::Format
                | HistCol::Sections
                | HistCol::Segmenter
                | HistCol::Analysed => hidden_core.push(c),
                HistCol::Known
                | HistCol::Difficulty
                | HistCol::Style
                | HistCol::Words98
                | HistCol::KnownUnique
                | HistCol::Unknown
                | HistCol::UnknownDensity
                | HistCol::KnownChars => hidden_vocab.push(c),
                _ => hidden_progress.push(c),
            }
        }
        for f in &columns.fields {
            let c = HistCol::Field(f.id);
            if !columns.is_shown(c) {
                hidden_custom.push(c);
            }
        }
        let any_hidden = !hidden_core.is_empty()
            || !hidden_vocab.is_empty()
            || !hidden_progress.is_empty()
            || !hidden_custom.is_empty();
        let mut hidden_groups = div().flex().flex_col().gap(px(8.0));
        let mut hi_seq = 0usize;
        for (grp_label, items) in [
            ("Core", hidden_core),
            ("Vocabulary & Coverage", hidden_vocab),
            ("Reading Progress", hidden_progress),
            ("Custom Fields", hidden_custom),
        ] {
            if items.is_empty() {
                continue;
            }
            let mut row = div().flex().items_center().flex_wrap().gap(px(6.0));
            for col in items {
                let hi = hi_seq;
                hi_seq += 1;
                row = row.child(
                    div()
                        .id(("col-show", hi))
                        .px(px(8.0))
                        .py(px(4.0))
                        .rounded(px(7.0))
                        .bg(th.mantle)
                        .border_1()
                        .border_color(th.hairline)
                        .cursor(CursorStyle::PointingHand)
                        .hover(move |s| s.bg(hover_fill))
                        .flex()
                        .items_center()
                        .gap(px(5.0))
                        .text_size(chip_text)
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(th.subtext1)
                        .tooltip(tip(book_columns::header_tip(col, columns), th.dark))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.store.columns.set_shown(col, true);
                            let _ = this.store.columns.save();
                            cx.notify();
                        }))
                        .child(div().text_color(th.muted).child("+"))
                        .child(columns.name(col)),
                );
            }
            hidden_groups = hidden_groups.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        div()
                            .text_size(gpui::rems(10.5 / 16.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(th.muted)
                            .child(grp_label),
                    )
                    .child(row),
            );
        }

        let mut custom_chips = div().flex().items_center().flex_wrap().gap(px(6.0));
        let custom_len = columns.fields.len();
        for (fi, f) in columns.fields.iter().enumerate() {
            let fid = f.id;
            let fname = f.name.clone();
            let renaming_this = app.lib_renaming_col == Some(fid);
            custom_chips = custom_chips.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(2.0))
                    .rounded(px(7.0))
                    .bg(if renaming_this { on_bg } else { th.mantle })
                    .border_1()
                    .border_color(if renaming_this {
                        on_border
                    } else {
                        th.hairline
                    })
                    .when(fi > 0, |d| {
                        d.child(
                            div()
                                .id(("col-cust-left", fi))
                                .pl(px(5.0))
                                .pr(px(2.0))
                                .py(px(4.0))
                                .cursor(CursorStyle::PointingHand)
                                .text_size(gpui::rems(10.5 / 16.0))
                                .text_color(th.muted)
                                .tooltip(tip("Move earlier", th.dark))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if fi > 0 && fi < this.store.columns.fields.len() {
                                        this.store.columns.fields.swap(fi - 1, fi);
                                        this.store.columns_rev =
                                            this.store.columns_rev.wrapping_add(1);
                                        let _ = this.store.columns.save();
                                        cx.notify();
                                    }
                                }))
                                .child("‹"),
                        )
                    })
                    .child(
                        div()
                            .pl(px(6.0))
                            .pr(px(2.0))
                            .py(px(4.0))
                            .text_size(chip_text)
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(if renaming_this {
                                th.mauve_ink
                            } else {
                                th.subtext1
                            })
                            .child(format!("{} ({})", f.name, f.ty.label())),
                    )
                    .when(fi + 1 < custom_len, |d| {
                        d.child(
                            div()
                                .id(("col-cust-right", fi))
                                .px(px(2.0))
                                .py(px(4.0))
                                .cursor(CursorStyle::PointingHand)
                                .text_size(gpui::rems(10.5 / 16.0))
                                .text_color(th.muted)
                                .tooltip(tip("Move later", th.dark))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if fi + 1 < this.store.columns.fields.len() {
                                        this.store.columns.fields.swap(fi, fi + 1);
                                        this.store.columns_rev =
                                            this.store.columns_rev.wrapping_add(1);
                                        let _ = this.store.columns.save();
                                        cx.notify();
                                    }
                                }))
                                .child("›"),
                        )
                    })
                    .child(
                        div()
                            .id(("col-cust-ren", fi))
                            .px(px(4.0))
                            .py(px(4.0))
                            .cursor(CursorStyle::PointingHand)
                            .text_size(gpui::rems(10.5 / 16.0))
                            .text_color(th.muted)
                            .hover(|s| s.text_color(th.text))
                            .tooltip(tip("Rename this column", th.dark))
                            .on_click(cx.listener(move |this, _, win, cx| {
                                this.lib_renaming_col = Some(fid);
                                let nm = fname.clone();
                                this.lib_new_col_input.update(cx, |i, _cx| {
                                    i.set_value(nm);
                                    i.focus(win);
                                });
                                cx.notify();
                            }))
                            .child("✎"),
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
                            .tooltip(tip("Delete this column and its values", th.dark))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(del) = this.store.columns.delete_field(fid) {
                                    this.lib_last_deleted_col = Some(del);
                                    this.store.columns_rev = this.store.columns_rev.wrapping_add(1);
                                    let _ = this.store.columns.save();
                                }
                                if this.lib_renaming_col == Some(fid) {
                                    this.lib_renaming_col = None;
                                }
                                if this
                                    .lib_editing_cell
                                    .as_ref()
                                    .is_some_and(|(_, f)| *f == fid)
                                {
                                    this.lib_editing_cell = None;
                                }
                                if this.library_sort == LibrarySort::Col(HistCol::Field(fid)) {
                                    this.set_library_sort(LibrarySort::Recent, false);
                                }
                                this.push_toast(
                                    "Deleted custom column (Undo available in Columns)",
                                    cx,
                                );
                            }))
                            .child("×"),
                    ),
            );
        }
        if let Some(ref deleted) = app.lib_last_deleted_col {
            custom_chips = custom_chips.child(
                button(
                    "col-cust-undo",
                    format!("Undo delete “{}”", deleted.field.name),
                    Some(Icon::ArrowCounterClockwise),
                    ButtonVariant::Secondary,
                    false,
                    th,
                )
                .h(th.sz(26.0))
                .px(px(9.0))
                .text_size(gpui::rems(11.0 / 16.0))
                .on_click(cx.listener(|this, _, _, cx| {
                    if let Some(d) = this.lib_last_deleted_col.take() {
                        let name = d.field.name.clone();
                        this.store.columns.restore(d);
                        this.store.columns_rev = this.store.columns_rev.wrapping_add(1);
                        let _ = this.store.columns.save();
                        this.push_toast(format!("Restored column “{name}”"), cx);
                        cx.notify();
                    }
                })),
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

        let section = |label: &'static str, hint: &'static str| {
            div()
                .flex()
                .items_baseline()
                .gap(px(8.0))
                .child(kicker(label, th.muted))
                .child(
                    div()
                        .text_size(gpui::rems(11.0 / 16.0))
                        .text_color(with_alpha(th.muted, 0.8))
                        .child(hint),
                )
        };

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
                        .justify_between()
                        .flex_wrap()
                        .gap(px(8.0))
                        .child(section(
                            "SHOWN COLUMNS",
                            "Click to hide · arrows move · Book and Read always show",
                        ))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .when(!columns.widths.is_empty(), |d| {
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
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.store.columns.widths.clear();
                                            let _ = this.store.columns.save();
                                            this.push_toast("Reset column widths to default", cx);
                                        })),
                                    )
                                })
                                .child(
                                    button(
                                        "col-reset-all",
                                        "Reset columns",
                                        Some(Icon::ArrowCounterClockwise),
                                        ButtonVariant::Ghost,
                                        false,
                                        th,
                                    )
                                    .h(th.sz(26.0))
                                    .px(th.sz(9.0))
                                    .text_size(gpui::rems(11.5 / 16.0))
                                    .tooltip(tip(
                                        "Show the default columns in their default order and widths. Your own columns keep their values.",
                                        th.dark,
                                    ))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.store.columns.reset();
                                        if let LibrarySort::Col(c) = this.library_sort
                                            && !this.store.columns.is_shown(c)
                                        {
                                            this.set_library_sort(LibrarySort::Recent, false);
                                        }
                                        let _ = this.store.columns.save();
                                        this.push_toast("Reset columns to default", cx);
                                    })),
                                ),
                        ),
                )
                .child(shown_chips)
                .when(any_hidden, |d| {
                    d.child(section("MORE COLUMNS", "Click to add to the end of the table"))
                        .child(hidden_groups)
                })
                .child(
                    div()
                        .pt(px(8.0))
                        .border_t_1()
                        .border_color(with_alpha(th.hairline, 0.5))
                        .flex()
                        .flex_col()
                        .gap(px(8.0))
                        .child(section("YOUR COLUMNS", "Custom fields you fill in yourself"))
                        .when(!columns.fields.is_empty() || app.lib_last_deleted_col.is_some(), |d| d.child(custom_chips))
                        .child(
                            div()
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
                                .when(app.lib_renaming_col.is_none(), |d| d.child(type_seg))
                                .child(
                                    button(
                                        "col-add-custom",
                                        if app.lib_renaming_col.is_some() {
                                            "Save rename"
                                        } else {
                                            "+ Add column"
                                        },
                                        None,
                                        ButtonVariant::Primary,
                                        false,
                                        th,
                                    )
                                    .h(th.sz(28.0))
                                    .px(th.sz(10.0))
                                    .text_size(gpui::rems(11.5 / 16.0))
                                    .on_click(cx.listener(|this, _, win, cx| {
                                        let name =
                                            this.lib_new_col_input.read(cx).value.trim().to_owned();
                                        if name.is_empty() {
                                            this.push_toast("Enter a column name first", cx);
                                            return;
                                        }
                                        if let Some(ren_id) = this.lib_renaming_col {
                                            if !this.store.columns.rename_field(ren_id, &name) {
                                                this.push_toast(
                                                    "Could not rename (name already in use or unchanged)",
                                                    cx,
                                                );
                                                return;
                                            }
                                            this.lib_renaming_col = None;
                                            this.store.columns_rev = this.store.columns_rev.wrapping_add(1);
                                            let _ = this.store.columns.save();
                                            this.lib_new_col_input.update(cx, |i, cx| i.clear(win, cx));
                                            this.push_toast(format!("Renamed column to “{name}”"), cx);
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
                                        this.store.columns_rev = this.store.columns_rev.wrapping_add(1);
                                        let _ = this.store.columns.save();
                                        this.lib_new_col_input.update(cx, |i, cx| i.clear(win, cx));
                                        this.push_toast(format!("Added custom column “{name}”"), cx);
                                    })),
                                )
                                .when(app.lib_renaming_col.is_some(), |d| {
                                    d.child(
                                        button("col-ren-cancel", "Cancel", None, ButtonVariant::Ghost, false, th)
                                            .h(th.sz(28.0))
                                            .px(px(8.0))
                                            .on_click(cx.listener(|this, _, win, cx| {
                                                this.lib_renaming_col = None;
                                                this.lib_new_col_input.update(cx, |i, cx| i.clear(win, cx));
                                                cx.notify();
                                            })),
                                    )
                                }),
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
                                let ids = this
                                    .store
                                    .books
                                    .iter()
                                    .filter(|b| {
                                        !b.marked_read && this.lib_selected_ids.contains(&b.id)
                                    })
                                    .map(|b| b.id.clone())
                                    .collect();
                                this.open_reading_dates(ids, true, false, cx);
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
                                let ids: Vec<_> = this
                                    .store
                                    .books
                                    .iter()
                                    .filter(|b| {
                                        b.marked_read && this.lib_selected_ids.contains(&b.id)
                                    })
                                    .map(|b| b.id.clone())
                                    .collect();
                                let n = ids.len();
                                if let Err(e) = this.store.save_read_marks(
                                    &ids,
                                    None,
                                    this.plan_settings.read_percent,
                                    this.plan_settings.read_min_count,
                                    this.fold_trad_simp,
                                ) {
                                    this.push_toast(e, cx);
                                    return;
                                }
                                this.lib_selected_ids.clear();
                                this.trigger_library_recompute(cx);
                                this.push_toast(format!("Unmarked {n} book(s)"), cx);
                            })),
                        )
                        .child(
                            button(
                                "bulk-prepare",
                                if sel_n == 1 {
                                    "Prepare to read"
                                } else {
                                    "Compare coverage"
                                },
                                Some(Icon::Books),
                                ButtonVariant::Secondary,
                                false,
                                th,
                            )
                            .h(th.sz(26.0))
                            .px(th.sz(10.0))
                            .text_size(gpui::rems(11.5 / 16.0))
                            .on_click(cx.listener(|this, _, _, cx| {
                                crate::views::progress::vocabulary::selection(this, cx);
                            })),
                        )
                        .child(
                            button(
                                "bulk-reanalyse",
                                format!("Reanalyse ({sel_n})"),
                                Some(Icon::ArrowClockwise),
                                ButtonVariant::Secondary,
                                app.batch_cancel.is_some(),
                                th,
                            )
                            .h(th.sz(26.0))
                            .px(th.sz(10.0))
                            .text_size(gpui::rems(11.5 / 16.0))
                            .on_click(cx.listener(|this, _, _, cx| {
                                let ids = Some(this.lib_selected_ids.clone());
                                this.start_reanalyse_books(ids, cx);
                            })),
                        )
                        .child(
                            button(
                                "bulk-reset-stats",
                                "Reset stats",
                                Some(Icon::ArrowCounterClockwise),
                                ButtonVariant::Secondary,
                                false,
                                th,
                            )
                            .h(th.sz(26.0))
                            .px(th.sz(10.0))
                            .text_size(gpui::rems(11.5 / 16.0))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.bulk_reset_selected_books(cx);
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
        let has_filters = !query.is_empty()
            || app.library_diff_filter.is_some()
            || app.library_read != ReadFilter::All
            || !columns.filters.is_empty();
        let empty_action = if has_filters {
            button(
                "lib-clear-filters",
                "Clear filters",
                Some(Icon::ArrowCounterClockwise),
                ButtonVariant::Primary,
                false,
                th,
            )
            .on_click(cx.listener(|this, _, win, cx| {
                this.library_diff_filter = None;
                this.set_library_read(ReadFilter::All);
                this.store.columns.filters.clear();
                this.store.columns_rev = this.store.columns_rev.wrapping_add(1);
                let _ = this.store.columns.save();
                this.lib_search.update(cx, |i, cx| i.clear(win, cx));
                cx.notify();
            }))
            .into_any_element()
        } else {
            button(
                "lib-empty-add",
                "Add books…",
                Some(Icon::FolderOpen),
                ButtonVariant::Primary,
                false,
                th,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.pick_and_open_book(cx);
            }))
            .into_any_element()
        };
        return div()
            .w_full()
            .flex()
            .flex_col()
            .child(controls)
            .when_some(diff_picker_row, |d, dr| d.child(dr))
            .when_some(custom_filters_drawer, |d, dr| d.child(dr))
            .when_some(columns_drawer, |d, dr| d.child(dr))
            .when_some(bulk_bar, |d, bar| d.child(bar))
            .child(placeholder_message(
                Icon::Books,
                if has_filters {
                    "No books match this filter"
                } else {
                    "No books in this language yet"
                },
                if has_filters {
                    "Try clearing your search, difficulty, or read status filters."
                } else {
                    "Add EPUB or TXT books to analyse vocabulary coverage and build your reading path."
                },
                Some(empty_action),
                th,
            ));
    }

    let col_w = |col: HistCol, custom_ty: Option<FieldType>| -> f32 {
        let (def, min_w, max_w) = lib_col_width_bounds(col, custom_ty);
        columns
            .widths
            .get(&col)
            .copied()
            .map(|w| w.clamp(min_w, max_w))
            .unwrap_or(def)
    };
    // The movable columns shown, in order: (column, width, user column type).
    let specs: Vec<(HistCol, f32, Option<FieldType>)> = columns
        .shown()
        .filter(|c| *c != HistCol::Style || style_on)
        .filter_map(|c| {
            let ty = match c {
                HistCol::Field(id) => Some(columns.field(id)?.ty),
                _ => None,
            };
            Some((c, col_w(c, ty), ty))
        })
        .collect();
    let w_read = col_w(HistCol::Read, None);
    let w_actions = if cfg!(feature = "lastingtales") {
        108.0_f32
    } else {
        74.0_f32
    };

    let other_cols_base = 28.0 + specs.iter().map(|s| s.1).sum::<f32>() + w_read + w_actions;

    let scale = th.ui_scale.max(0.5);
    let viewport_w = f32::from(window.viewport_size().width);
    let inner_row_base = ((viewport_w - 56.0 - 2.0 - 32.0 * scale).max(0.0)) / scale;
    let auto_book_base = (inner_row_base - other_cols_base).max(200.0);
    let explicit_book_base: Option<f32> = columns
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
    let title_has_explicit_w = columns.widths.contains_key(&HistCol::Title);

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
                           tip_text: Option<String>,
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
                let asc = if this.library_sort == target {
                    !this.library_sort_asc
                } else {
                    default_asc
                };
                this.set_library_sort(target, asc);
                cx.notify();
            }))
            .child(div().min_w_0().truncate().child(text));
        if let Some(t) = tip_text.filter(|t| !t.is_empty()) {
            h = h.tooltip(tip(t, th.dark));
        }
        if right_align {
            h = h.justify_end();
        }
        h
    };

    let mut book_header = sort_col_header(
        "lib-sort-book".into(),
        "BOOK".to_owned(),
        LibrarySort::Col(HistCol::Title),
        true,
        false,
        None,
        cx,
    )
    .pr(th.sz(12.0));
    book_header = if let Some(bw) = explicit_book_base {
        book_header.w(th.sz(bw)).flex_shrink_0()
    } else {
        book_header.flex_1().min_w(th.sz(200.0))
    };

    let all_filtered_ids: Vec<String> = filtered.iter().map(|b| b.id.clone()).collect();
    let all_selected = !all_filtered_ids.is_empty()
        && all_filtered_ids
            .iter()
            .all(|id| app.lib_selected_ids.contains(id));
    let select_all_box = div()
        .id("lib-sel-all")
        .w(th.sz(28.0))
        .flex_shrink_0()
        .flex()
        .items_center()
        .cursor(CursorStyle::PointingHand)
        .tooltip(tip(
            if all_selected {
                "Deselect all shown books"
            } else {
                "Select all shown books"
            },
            th.dark,
        ))
        .on_click(cx.listener(move |this, _, _, cx| {
            if all_selected {
                for id in &all_filtered_ids {
                    this.lib_selected_ids.remove(id);
                }
            } else {
                for id in &all_filtered_ids {
                    this.lib_selected_ids.insert(id.clone());
                }
            }
            cx.notify();
        }))
        .child(
            div()
                .w(th.sz(16.0))
                .h(th.sz(16.0))
                .rounded(px(4.0))
                .bg(if all_selected {
                    th.mauve
                } else {
                    with_alpha(th.surface0, 0.7)
                })
                .border_1()
                .border_color(if all_selected { th.mauve } else { th.hairline })
                .flex()
                .items_center()
                .justify_center()
                .when(all_selected, |d| {
                    d.child(icon(Icon::Check, 10.0, true, th.on_accent))
                }),
        );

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
        .child(select_all_box)
        .child(book_header);
    for (ci, &(col, w, ty)) in specs.iter().enumerate() {
        let right = book_columns::right_aligned(col);
        let inner = sort_col_header(
            ("lib-sort-col", ci).into(),
            book_columns::header(col, columns),
            LibrarySort::Col(col),
            sort_first_asc(col, ty),
            right,
            Some(book_columns::header_tip(col, columns)),
            cx,
        )
        .flex_1()
        .min_w_0();
        let inner = if right {
            inner.pl(th.sz(8.0))
        } else {
            inner.pl(th.sz(14.0)).pr(th.sz(6.0))
        };
        header_row = header_row.child(header_cell_with_divider(
            w,
            prev_col,
            ("lib-div-col", ci).into(),
            inner.into_any_element(),
            cx,
        ));
        prev_col = (col, w, ty);
    }
    header_row = header_row.child(header_cell_with_divider(
        w_read,
        prev_col,
        "lib-div-read-l".into(),
        sort_col_header(
            "lib-sort-marked-read".into(),
            "READ".to_owned(),
            LibrarySort::Col(HistCol::Read),
            false,
            false,
            Some("Sort by marked-as-read status".to_owned()),
            cx,
        )
        .flex_1()
        .min_w_0()
        .pl(th.sz(10.0))
        .justify_center()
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
                    "Edit reading dates or unmark as read"
                } else {
                    "Mark as read — adds this book's frequent words to known vocabulary"
                },
                th.dark,
            ))
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.edit_reading_dates(&id_mark, cx);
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
        if book.words_unique > 0 && !columns.is_shown(HistCol::Unique) {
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
                                (book.lang.is_zh())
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
            .when_some(row_guide(HistCol::Title), |r, g| r.child(g));
        let cell_fg = |tone: Tone| match tone {
            Tone::Normal => th.subtext1,
            Tone::Muted => th.muted,
            Tone::Good => th.green_ink,
        };
        for (ci, &(col, w, ty)) in specs.iter().enumerate() {
            let cell_id = idx * 256 + ci;
            let right = book_columns::right_aligned(col);
            let cell: gpui::AnyElement = match col {
                HistCol::Known => match ctx.known(book) {
                    Some(k) => div()
                        .w(th.sz(w))
                        .flex_shrink_0()
                        .overflow_hidden()
                        .pl(th.sz(14.0))
                        .pr(th.sz(6.0))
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
                        .into_any_element(),
                    None => div()
                        .w(th.sz(w))
                        .flex_shrink_0()
                        .overflow_hidden()
                        .pl(th.sz(14.0))
                        .text_size(gpui::rems(12.5 / 16.0))
                        .text_color(th.muted)
                        .child("—")
                        .into_any_element(),
                },
                HistCol::Difficulty => {
                    let diff = ctx.difficulty(book);
                    div()
                        .id(("lib-diff", cell_id))
                        .w(th.sz(w))
                        .flex_shrink_0()
                        .overflow_hidden()
                        .pl(th.sz(14.0))
                        .flex()
                        .items_center()
                        .when_some(diff, |d, dval| {
                            d.tooltip(tip(
                                format!("{} — {}", dval.label(), dval.description()),
                                th.dark,
                            ))
                            .child(difficulty_pill(dval, th))
                        })
                        .when(diff.is_none(), |d| {
                            d.text_size(gpui::rems(12.5 / 16.0))
                                .text_color(th.muted)
                                .child("—")
                        })
                        .into_any_element()
                }
                HistCol::Style => {
                    let style_score = ctx.style(book);
                    div()
                        .id(("lib-style", cell_id))
                        .w(th.sz(w))
                        .flex_shrink_0()
                        .overflow_hidden()
                        .pl(th.sz(8.0))
                        .text_right()
                        .text_size(gpui::rems(12.5 / 16.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(if style_score.is_some() {
                            th.subtext1
                        } else {
                            th.muted
                        })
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
                        )
                        .into_any_element()
                }
                HistCol::Progress => {
                    let completed = book.is_completed();
                    div()
                        .w(th.sz(w))
                        .flex_shrink_0()
                        .overflow_hidden()
                        .pl(th.sz(8.0))
                        .text_right()
                        .text_size(gpui::rems(12.0 / 16.0))
                        .text_color(if completed {
                            th.green_ink
                        } else if book.progress > 0.0 {
                            th.subtext1
                        } else {
                            th.muted
                        })
                        .truncate()
                        .child(if completed {
                            "100%".to_owned()
                        } else if book.progress > 0.0 && book.progress < 0.01 {
                            "<1%".to_owned()
                        } else if book.progress > 0.0 {
                            format!("{:.0}%", book.progress * 100.0)
                        } else {
                            "—".to_owned()
                        })
                        .into_any_element()
                }
                HistCol::Field(fid) => {
                    let fty = ty.unwrap_or(FieldType::Text);
                    let bid = book.id.clone();
                    let val = columns.value(&book.id, fid).cloned();
                    let is_editing = app
                        .lib_editing_cell
                        .as_ref()
                        .is_some_and(|(b, id)| b == &book.id && *id == fid);
                    let col_w = th.sz(w);
                    match fty {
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
                                    this.store.columns_rev = this.store.columns_rev.wrapping_add(1);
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
                                    this.store.columns_rev = this.store.columns_rev.wrapping_add(1);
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
                                let ft = fty;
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
                            .child(
                                div()
                                    .id(("lib-cf-cancel", cell_id))
                                    .px(px(5.0))
                                    .py(px(3.0))
                                    .rounded(px(5.0))
                                    .bg(th.surface0)
                                    .text_size(gpui::rems(10.5 / 16.0))
                                    .text_color(th.muted)
                                    .cursor(CursorStyle::PointingHand)
                                    .hover(|s| s.bg(th.hover_fill).text_color(th.text))
                                    .tooltip(tip("Cancel edit", th.dark))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.lib_editing_cell = None;
                                        cx.notify();
                                    }))
                                    .child("×"),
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
                    }
                }
                _ => {
                    let c = ctx.cell(col, book);
                    let mut d = div()
                        .id(("lib-cell", cell_id))
                        .w(th.sz(w))
                        .flex_shrink_0()
                        .overflow_hidden()
                        .text_size(gpui::rems(12.5 / 16.0))
                        .text_color(cell_fg(c.tone))
                        .truncate();
                    d = if right {
                        d.pl(th.sz(8.0)).text_right()
                    } else {
                        d.pl(th.sz(14.0)).pr(th.sz(6.0))
                    };
                    if let Some(t) = c.tip {
                        d = d.tooltip(tip(t, th.dark));
                    }
                    d.child(c.text).into_any_element()
                }
            };
            row = row.child(cell).when_some(row_guide(col), |r, g| r.child(g));
        }

        row = row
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
                        let id_more = id_del.clone();
                        let more_hover = th.hover_fill;
                        div()
                            .id(("lib-more-btn", idx))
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
                            .hover(move |s| s.bg(more_hover))
                            .tooltip(tip("More options (Overview, Mark read, Delete…)", th.dark))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(cx.listener(move |this, ev: &gpui::ClickEvent, _, cx| {
                                cx.stop_propagation();
                                this.home_cover_menu = Some(HomeCoverMenu {
                                    book_id: id_more.clone(),
                                    position: ev.position(),
                                });
                                cx.notify();
                            }))
                            .child(icon(Icon::DotsThree, 14.5, false, th.subtext1))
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
        .when_some(diff_picker_row, |d, dr| d.child(dr))
        .when_some(custom_filters_drawer, |d, dr| d.child(dr))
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
        .filter(|p| p.lang == app.library_lang);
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
        "No unread analysed books yet".to_owned()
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
                            if app.plan_options_open {
                                ButtonVariant::Primary
                            } else {
                                ButtonVariant::Secondary
                            },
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
        let has_manual = ps.manual_order(app.library_lang).is_some();
        let reinforced = ps.reinforced(app.library_lang).map(|m| m.days);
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
                        .child(
                            button(
                                "po-reinforce",
                                match reinforced {
                                    Some(d) => format!("Repeats words from the last {d} days"),
                                    None => "Repeat recently learned words…".to_owned(),
                                },
                                reinforced.map(|_| Icon::Check),
                                if reinforced.is_some() {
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
                                let lang = this.library_lang;
                                crate::views::progress::vocabulary::show(
                                    this,
                                    lang,
                                    serde_json::json!({"tab":"Reinforce"}),
                                    cx,
                                )
                            })),
                        )
                        .when(has_manual, |row| {
                            row.child(
                                button(
                                    "po-reset-order",
                                    if reinforced.is_some() {
                                        "Automatic order"
                                    } else {
                                        "Reset manual order"
                                    },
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
                                        this.plan_settings.clear_manual_order(this.library_lang);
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
                        .when(!learn_mode, |row| {
                            let tgt_val = ps.target;
                            let fixed_val = ps.learn;
                            row.child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .text_size(gpui::rems(12.0 / 16.0))
                                            .text_color(th.muted)
                                            .child("Target:"),
                                    )
                                    .child(
                                        button(
                                            "plan-tgt-dec",
                                            "−",
                                            None,
                                            ButtonVariant::Secondary,
                                            tgt_val <= 80.0,
                                            th,
                                        )
                                        .h(th.sz(26.0))
                                        .px(px(6.0))
                                        .on_click(
                                            cx.listener(move |this, _, _, cx| {
                                                this.plan_settings.fixed = false;
                                                this.plan_settings.target =
                                                    (tgt_val - 1.0).clamp(80.0, 99.0);
                                                let _ = this.plan_settings.save();
                                                this.trigger_library_recompute(cx);
                                            }),
                                        ),
                                    )
                                    .child(
                                        div()
                                            .text_size(th.sz(12.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(th.text)
                                            .child(format!("{tgt_val:.0}%")),
                                    )
                                    .child(
                                        button(
                                            "plan-tgt-inc",
                                            "+",
                                            None,
                                            ButtonVariant::Secondary,
                                            tgt_val >= 99.0,
                                            th,
                                        )
                                        .h(th.sz(26.0))
                                        .px(px(6.0))
                                        .on_click(
                                            cx.listener(move |this, _, _, cx| {
                                                this.plan_settings.fixed = false;
                                                this.plan_settings.target =
                                                    (tgt_val + 1.0).clamp(80.0, 99.0);
                                                let _ = this.plan_settings.save();
                                                this.trigger_library_recompute(cx);
                                            }),
                                        ),
                                    )
                                    .child(target_row),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(4.0))
                                    .child(
                                        button(
                                            "po-fixed",
                                            format!("Fixed {fixed_val} words"),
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
                                        .on_click(
                                            cx.listener(|this, _, _, cx| {
                                                this.plan_settings.fixed =
                                                    !this.plan_settings.fixed;
                                                let _ = this.plan_settings.save();
                                                this.trigger_library_recompute(cx);
                                            }),
                                        ),
                                    )
                                    .when(ps.fixed, |r| {
                                        r.child(
                                            button(
                                                "po-fix-dec",
                                                "−50",
                                                None,
                                                ButtonVariant::Secondary,
                                                fixed_val <= 50,
                                                th,
                                            )
                                            .h(th.sz(26.0))
                                            .px(px(6.0))
                                            .on_click(
                                                cx.listener(move |this, _, _, cx| {
                                                    this.plan_settings.learn =
                                                        fixed_val.saturating_sub(50).max(25);
                                                    let _ = this.plan_settings.save();
                                                    this.trigger_library_recompute(cx);
                                                }),
                                            ),
                                        )
                                        .child(
                                            button(
                                                "po-fix-inc",
                                                "+50",
                                                None,
                                                ButtonVariant::Secondary,
                                                fixed_val >= 5000,
                                                th,
                                            )
                                            .h(th.sz(26.0))
                                            .px(px(6.0))
                                            .on_click(
                                                cx.listener(move |this, _, _, cx| {
                                                    this.plan_settings.learn =
                                                        (fixed_val + 50).min(5000);
                                                    let _ = this.plan_settings.save();
                                                    this.trigger_library_recompute(cx);
                                                }),
                                            ),
                                        )
                                    }),
                            )
                        })
                        .child({
                            let inc_v = ps.incidental;
                            div()
                                .flex()
                                .items_center()
                                .gap(px(4.0))
                                .child(
                                    button(
                                        "po-incid",
                                        format!("Incidental ≥{inc_v}×"),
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
                                    .on_click(cx.listener(
                                        |this, _, _, cx| {
                                            this.plan_settings.incidental_on =
                                                !this.plan_settings.incidental_on;
                                            let _ = this.plan_settings.save();
                                            this.trigger_library_recompute(cx);
                                        },
                                    )),
                                )
                                .when(ps.incidental_on, |r| {
                                    r.child(
                                        button(
                                            "po-inc-dec",
                                            "−",
                                            None,
                                            ButtonVariant::Secondary,
                                            inc_v <= 2,
                                            th,
                                        )
                                        .h(th.sz(26.0))
                                        .px(px(6.0))
                                        .on_click(
                                            cx.listener(move |this, _, _, cx| {
                                                this.plan_settings.incidental =
                                                    inc_v.saturating_sub(1).max(2);
                                                let _ = this.plan_settings.save();
                                                this.trigger_library_recompute(cx);
                                            }),
                                        ),
                                    )
                                    .child(
                                        button(
                                            "po-inc-inc",
                                            "+",
                                            None,
                                            ButtonVariant::Secondary,
                                            inc_v >= 30,
                                            th,
                                        )
                                        .h(th.sz(26.0))
                                        .px(px(6.0))
                                        .on_click(
                                            cx.listener(move |this, _, _, cx| {
                                                this.plan_settings.incidental = (inc_v + 1).min(30);
                                                let _ = this.plan_settings.save();
                                                this.trigger_library_recompute(cx);
                                            }),
                                        ),
                                    )
                                })
                        })
                        .child({
                            let la = ps.lookahead;
                            div()
                                .flex()
                                .items_center()
                                .gap(px(4.0))
                                .child(
                                    button(
                                        "po-la-dec",
                                        "−",
                                        None,
                                        ButtonVariant::Secondary,
                                        la <= 0.0,
                                        th,
                                    )
                                    .h(th.sz(26.0))
                                    .px(px(6.0))
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            this.plan_settings.lookahead =
                                                (la - 0.5).clamp(0.0, 5.0);
                                            let _ = this.plan_settings.save();
                                            this.trigger_library_recompute(cx);
                                        },
                                    )),
                                )
                                .child(
                                    div()
                                        .px(px(4.0))
                                        .text_size(th.sz(11.5))
                                        .text_color(th.text)
                                        .child(format!("Lookahead {la:.1}×")),
                                )
                                .child(
                                    button(
                                        "po-la-inc",
                                        "+",
                                        None,
                                        ButtonVariant::Secondary,
                                        la >= 5.0,
                                        th,
                                    )
                                    .h(th.sz(26.0))
                                    .px(px(6.0))
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            this.plan_settings.lookahead =
                                                (la + 0.5).clamp(0.0, 5.0);
                                            let _ = this.plan_settings.save();
                                            this.trigger_library_recompute(cx);
                                        },
                                    )),
                                )
                        }),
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
                    .flex_shrink_0()
                    .px(px(14.0))
                    .py(px(11.0))
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(th.sz(8.0))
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
                                                .set_manual_order(this.library_lang, ord);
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
                                                .set_manual_order(this.library_lang, ord);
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
                                                (app.library_lang.is_zh())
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
                                    )
                                    .when(!learn_mode && has_study_words, |col| {
                                        let lang = app.library_lang;
                                        col.child(
                                            div()
                                                .pt(px(4.0))
                                                .flex()
                                                .flex_wrap()
                                                .items_center()
                                                .gap(px(4.0))
                                                .children(step.study_words.iter().take(15).enumerate().map(|(wi, (w, _))| {
                                                    let wm = w.clone();
                                                    div()
                                                        .id(("path-sw", i * 100 + wi))
                                                        .px(px(7.0))
                                                        .py(px(2.0))
                                                        .rounded(px(6.0))
                                                        .bg(th.mantle)
                                                        .border_1()
                                                        .border_color(th.hairline)
                                                        .cursor(CursorStyle::PointingHand)
                                                        .text_size(th.sz(11.0))
                                                        .text_color(th.subtext1)
                                                        .tooltip(tip("Click to mark known", th.dark))
                                                        .on_click(cx.listener(move |this, _, _, cx| {
                                                            this.mark_word_known_for(&wm, lang, cx);
                                                        }))
                                                        .child(format!("+ {w}"))
                                                })),
                                        )
                                    }),
                            ),
                    )
                    // Wrap only at the card level. Fractional scale rounding can
                    // otherwise push the last action below the measured row height.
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
                                "TXT",
                                Some(Icon::FloppyDisk),
                                ButtonVariant::Secondary,
                                false,
                                th,
                            )
                            .h(th.sz(28.0))
                            .px(th.sz(8.0))
                            .text_size(gpui::rems(11.5 / 16.0))
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    if let Some(step) = this
                                        .computed_plan
                                        .as_ref()
                                        .and_then(|p| p.steps.get(i))
                                    {
                                        let title = step.title.clone();
                                        let words: Vec<String> = step
                                            .study_words
                                            .iter()
                                            .map(|(w, _)| w.clone())
                                            .collect();
                                        this.export_study_list_txt(&title, &words, cx);
                                    }
                                },
                            )),
                        )
                        .child(
                            button(
                                ("path-save-tsv", i),
                                "TSV",
                                Some(Icon::Export),
                                ButtonVariant::Secondary,
                                false,
                                th,
                            )
                            .h(th.sz(28.0))
                            .px(th.sz(8.0))
                            .text_size(gpui::rems(11.5 / 16.0))
                            .tooltip(tip("Export study words as TSV for Anki: counts, level, frequency ranks and first paragraph", th.dark))
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    let step = this
                                        .computed_plan
                                        .as_ref()
                                        .and_then(|p| p.steps.get(i))
                                        .cloned();
                                    if let Some(step) = step {
                                        this.export_path_study_list_tsv(step, cx);
                                    }
                                },
                            )),
                        )
                    })
                    .child({
                        let id = id_mark.clone();
                        button(
                            ("path-prepare", i),
                            "Prepare",
                            Some(Icon::Books),
                            ButtonVariant::Ghost,
                            false,
                            th,
                        )
                        .h(th.sz(28.0))
                        .px(th.sz(9.0))
                        .text_size(gpui::rems(11.5 / 16.0))
                        .tooltip(tip("Plan the words this book needs", th.dark))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let lang = this.library_lang;
                            crate::views::progress::vocabulary::book(this, lang, "Prepare", &id, cx);
                        }))
                    })
                    .child(
                        button(
                            ("path-mark", i),
                            "Mark read",
                            Some(Icon::Check),
                            ButtonVariant::Ghost,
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
                            this.edit_reading_dates(&id_mark, cx);
                        })),
                    )
                    .child(
                        button(
                            ("path-read", i),
                            "Read",
                            Some(Icon::Play),
                            if i == 0 {
                                ButtonVariant::Primary
                            } else {
                                ButtonVariant::Secondary
                            },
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
            );
        }
    } else if !app.lib_stats_loading {
        list = list.child(placeholder_message(
            Icon::BookOpen,
            "No unread analysed books on the path",
            "Restore left-out books below, or add and analyse books to build your reading order.",
            None,
            th,
        ));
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
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .when(app.lib_stats_loading, |d| {
                            d.child(pill_badge(
                                "Updating vocabulary stats…",
                                th.blue,
                                th.blue_ink,
                                th.dark,
                            ))
                        })
                        .when(
                            app.library_stats_sub == LibraryStatsSub::Collection
                                && !books.is_empty(),
                            |d| {
                                d.child(
                                    button(
                                        "stats-export-col-png",
                                        "Export PNG…",
                                        Some(Icon::Export),
                                        ButtonVariant::Secondary,
                                        false,
                                        th,
                                    )
                                    .on_click(cx.listener(
                                        |this, _, _, cx| {
                                            this.export_collection_png(cx);
                                        },
                                    )),
                                )
                            },
                        ),
                ),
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
    let korean = app.library_lang.is_ko();
    let vocab = app
        .lib_vocab_stats
        .as_ref()
        .filter(|s| s.lang == app.library_lang);
    let style_on = app.store.settings.writing_style;

    let total_books = books.len();
    if total_books == 0 {
        let add_btn = button(
            "stats-col-add",
            "Add books…",
            Some(Icon::FolderOpen),
            ButtonVariant::Primary,
            false,
            th,
        )
        .on_click(cx.listener(|this, _, _, cx| {
            this.pick_and_open_book(cx);
        }))
        .into_any_element();
        return placeholder_message(
            Icon::Books,
            "No books in this language yet",
            "Add EPUB or TXT books to see collection length, difficulty bands, and reading estimates.",
            Some(add_btn),
            th,
        );
    }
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
                            if style_on && app.library_lang.is_zh() {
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
                .flex_wrap()
                .gap(px(18.0))
                .child(
                    card(th)
                        .flex_1()
                        .min_w(th.sz(360.0))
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
                        .min_w(th.sz(360.0))
                        .p(px(20.0))
                        .flex()
                        .flex_col()
                        .gap(px(10.0))
                        .child(kicker(
                            if style_on && app.library_lang.is_zh() {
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
        .child({
            let mut in_prog: Vec<&BookRow> = books
                .iter()
                .filter(|b| !b.marked_read && b.progress > 0.0 && b.progress < 0.999)
                .collect();
            in_prog.sort_by_key(|a| std::cmp::Reverse(a.last_read));
            let mut read_list: Vec<&BookRow> = books.iter().filter(|b| b.marked_read).collect();
            read_list.sort_by_key(|a| std::cmp::Reverse(a.marked_read_at));
            div()
                .flex()
                .flex_wrap()
                .gap(px(18.0))
                .when(!in_prog.is_empty(), |row| {
                    let mut c = card(th)
                        .flex_1()
                        .min_w(th.sz(340.0))
                        .p(px(18.0))
                        .flex()
                        .flex_col()
                        .gap(px(8.0))
                        .child(kicker(
                            format!("IN PROGRESS ({})", in_prog.len()),
                            th.subtext1,
                        ));
                    for (idx, b) in in_prog.iter().take(6).enumerate() {
                        let bid = b.id.clone();
                        let pct = (b.progress * 100.0).round() as u32;
                        c = c.child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(8.0))
                                .py(px(4.0))
                                .border_b_1()
                                .border_color(with_alpha(th.hairline, 0.45))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .gap(px(2.0))
                                        .child(
                                            div()
                                                .truncate()
                                                .text_size(th.sz(13.0))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(th.text)
                                                .child(b.title.clone()),
                                        )
                                        .child(progress_bar(
                                            b.progress, 4.0, th.mauve, th.blue, th,
                                        )),
                                )
                                .child(
                                    div()
                                        .text_size(th.sz(11.5))
                                        .text_color(th.muted)
                                        .child(format!("{pct}%")),
                                )
                                .child(
                                    button(
                                        ("col-ip-rd", idx),
                                        "Read",
                                        Some(Icon::Play),
                                        ButtonVariant::Secondary,
                                        false,
                                        th,
                                    )
                                    .h(th.sz(24.0))
                                    .px(px(8.0))
                                    .text_size(th.sz(11.0))
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            this.open_book_in_reader(&bid, cx);
                                        },
                                    )),
                                ),
                        );
                    }
                    row.child(c)
                })
                .when(!read_list.is_empty(), |row| {
                    let mut c = card(th)
                        .flex_1()
                        .min_w(th.sz(340.0))
                        .p(px(18.0))
                        .flex()
                        .flex_col()
                        .gap(px(8.0))
                        .child(kicker(
                            format!("BOOKS READ ({})", read_list.len()),
                            th.subtext1,
                        ));
                    for (idx, b) in read_list.iter().take(8).enumerate() {
                        let bid = b.id.clone();
                        c = c.child(
                            div()
                                .id(("col-rd-row", idx))
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(8.0))
                                .py(px(4.0))
                                .cursor(CursorStyle::PointingHand)
                                .border_b_1()
                                .border_color(with_alpha(th.hairline, 0.45))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.open_book_in_analysis(&bid, cx);
                                }))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(th.sz(13.0))
                                        .text_color(th.text)
                                        .child(format!("✓ {}", b.title)),
                                )
                                .child(
                                    div()
                                        .text_size(th.sz(11.5))
                                        .text_color(th.muted)
                                        .child(fmt_int(b.han_total)),
                                ),
                        );
                    }
                    row.child(c)
                })
        })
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

mod activity;
use activity::Activity;

pub(super) fn reading_activity(app: &YeduApp) -> std::sync::Arc<Activity> {
    let lang = app.library_lang;
    let now = crate::store::now_unix();
    let rs_rev = rs::revision();
    let minute_bucket = now / 60;
    type ActivityCacheKey = (Lang, u64, u64, u64);
    type ActivityCacheVal = std::sync::Arc<Activity>;
    thread_local! {
        static READING_ACTIVITY_CACHE: std::cell::RefCell<Option<(ActivityCacheKey, ActivityCacheVal)>> =
            const { std::cell::RefCell::new(None) };
    }
    READING_ACTIVITY_CACHE.with(|c| {
        let key = (lang, rs_rev, minute_bucket, app.store.books_rev);
        if let Some((k, v)) = c.borrow().as_ref()
            && *k == key
        {
            return std::sync::Arc::clone(v);
        }
        let built = std::sync::Arc::new(rs::with(|st| {
            let today = rs::day_of(now, &st.settings);
            Activity::new(
                st.summary_for(today, Some(lang)),
                st.settings.clone(),
                app.store.known.read.iter().filter(|m| m.lang() == lang),
                &app.store.books,
            )
        }));
        *c.borrow_mut() = Some((key, std::sync::Arc::clone(&built)));
        built
    })
}

fn render_reading_activity_stats(
    app: &YeduApp,
    books: &[BookRow],
    th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> Div {
    let korean = app.library_lang.is_ko();
    let activity = reading_activity(app);
    let summary = &activity.summary;
    let tracker_settings = &activity.settings;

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
    let manual_chars = activity.manual_in(None, &bounds);
    let measured = rs::Day {
        read_chars: period_day.read_chars.saturating_sub(manual_chars),
        ..period_day
    };

    // Period-aware reading speed (a single day needs 1 min; longer spans need 10 min)
    let period_speed = match unit {
        ReadingUnit::Day => measured.speed_over(tracker_settings.speed_audio, 60.0),
        _ => measured.speed_over(tracker_settings.speed_audio, rs::MIN_SPEED_SECS),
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
        let r_spd = measured.speed_over(false, 60.0);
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
    let books_finished = summary
        .books
        .iter()
        .filter(|(id, b)| {
            activity.finish_day(id, b).is_some_and(|d| {
                bounds
                    .as_ref()
                    .is_none_or(|(s, e, _)| (*s..*e).contains(&d))
            })
        })
        .count();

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
        crate::store::build_heatmap_range(summary, &activity.day_books, y_start, y_end);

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
        let all_run_books = &summary.books;
        let first_read = all_run_books
            .iter()
            .filter_map(|(_, b)| {
                b.days
                    .iter()
                    .find(|(_, d)| summary.goal_day(d).read_chars > 0)
                    .map(|(k, _)| k)
            })
            .min()
            .copied();

        let (rt_first, rt_end) = match &bounds {
            None => (
                first_read.unwrap_or(summary.today).min(summary.today - 6),
                summary.today + 1,
            ),
            Some((s, e, _)) => (*s, (*e).min(summary.today + 1).max(*s + 1)),
        };

        let steps: Vec<(i32, f64)> = summary
            .days
            .range(rt_first..rt_end)
            .map(|(&day, d)| (day, summary.goal_day(d).read_chars as f64))
            .filter(|s| s.1 > 0.0)
            .collect();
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
                .filter_map(|(id, b)| {
                    let days: Vec<(i32, f64)> = b
                        .days
                        .range(rt_first..rt_end)
                        .map(|(&k, d)| (k, summary.goal_day(d).read_chars as f64))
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
                    if let Some(mark) = activity.marks.get(id) {
                        let (from, to) = (mark.start, mark.end);
                        let timed_note = if summary.goal_day(&b.totals).read_chars > mark.extra {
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
                    let clickable = app.store.books.iter().any(|row| row.id == *id);

                    Some(RunningTotalBook {
                        id: id.clone(),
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
    let speeds: Vec<_> = activity
        .timed_days
        .iter()
        .filter(|(day, _)| {
            bounds
                .as_ref()
                .is_none_or(|(s, e, _)| (*s..*e).contains(day))
        })
        .filter_map(|(&day, d)| {
            d.speed_over(tracker_settings.speed_audio, 60.0)
                .map(|v| (day, v))
        })
        .collect();
    if speeds.len() >= 2 {
        max_speed_cpm = speeds.iter().map(|(_, v)| *v).fold(100.0_f64, f64::max);
        let first = speeds[0].0;
        let span = (speeds.last().unwrap().0 - first) as f32;
        for (day, v) in speeds {
            speed_pts.push(((day - first) as f32 / span, (v / max_speed_cpm) as f32));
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
            if manual_chars > 0 {
                format!("{} from marked books", fmt_int(manual_chars))
            } else if tracker_settings.goal_listening && period_day.listen_chars > 0 {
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
            ReadingUnit::All => format!("of {} books", summary.books.len()),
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
                        if unit == ReadingUnit::All {
                            "LAST 16 DAYS".to_owned()
                        } else {
                            period_label.to_uppercase()
                        },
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
        .when(
            period_day.audio_secs > 0.0 || period_day.listen_secs > 0.0,
            |root| {
                let read_only_secs = (period_day.read_secs - period_day.audio_secs).max(0.0);
                let segs: Vec<(String, u64, gpui::Hsla)> = [
                    ("Reading only", read_only_secs.round() as u64, th.mauve),
                    (
                        "Read + Audio",
                        period_day.audio_secs.round() as u64,
                        th.teal,
                    ),
                    (
                        "Listening only",
                        period_day.listen_secs.round() as u64,
                        th.blue,
                    ),
                ]
                .into_iter()
                .filter(|(_, s, _)| *s > 0)
                .map(|(l, s, c)| (format!("{l} ({})", fmt_duration(s as f64)), s, c))
                .collect();
                root.when(!segs.is_empty(), |r| {
                    r.child(
                        card(th)
                            .p(px(18.0))
                            .flex()
                            .flex_col()
                            .gap(px(10.0))
                            .child(kicker("READING VS LISTENING", th.subtext1))
                            .child(stacked_bar(&segs, th)),
                    )
                })
            },
        )
        .when(speed_pts.len() >= 2, |root| {
            let avg_cpm = speed_pts.iter().map(|(_, v)| *v).sum::<f32>() / speed_pts.len() as f32;
            let peak_cpm = speed_pts.iter().map(|(_, v)| *v).fold(0.0f32, f32::max);
            let unit_lbl = if korean { "syl/min" } else { "ch/min" };
            root.child(
                card(th)
                    .p(px(20.0))
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_baseline()
                            .justify_between()
                            .gap(px(8.0))
                            .child(kicker(
                                if korean {
                                    "READING SPEED TREND (SYLLABLES/MIN)"
                                } else {
                                    "READING SPEED TREND (CH/MIN)"
                                },
                                th.subtext1,
                            ))
                            .child(
                                div()
                                    .text_size(gpui::rems(12.0 / 16.0))
                                    .text_color(th.muted)
                                    .child(format!(
                                        "Avg {:.0} {unit_lbl} · Peak {:.0} {unit_lbl}",
                                        avg_cpm, peak_cpm
                                    )),
                            ),
                    )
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
        let mut day_list: Vec<_> = summary
            .books
            .iter()
            .filter_map(|(id, b)| {
                let d = summary.goal_day(b.days.get(&anchor)?);
                (d.read_secs >= 1.0 || d.read_chars > 0).then_some((
                    id,
                    b.title.clone(),
                    d.read_secs,
                    d.read_chars,
                ))
            })
            .collect();
        day_list.sort_by(|a, b| b.2.total_cmp(&a.2).then_with(|| b.3.cmp(&a.3)));
        let mut day_card = card(th).p(px(20.0)).flex().flex_col().gap(px(10.0)).child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(kicker(
                    format!("BOOKS READ ON {}", rs::long_date(anchor).to_uppercase()),
                    th.mauve_ink,
                ))
                .child(
                    crate::components::compact_button(
                        "day-whole",
                        "Whole day",
                        None,
                        None,
                        false,
                        false,
                        th,
                    )
                    .on_click(cx.listener(move |app, _, _, cx| {
                        let lang = app.library_lang;
                        crate::views::progress::vocabulary::day(app, lang, anchor, cx)
                    })),
                ),
        );
        if day_list.is_empty() {
            day_card = day_card.child(
                div()
                    .text_size(gpui::rems(12.5 / 16.0))
                    .text_color(th.muted)
                    .child("No reading sessions recorded on this day."),
            );
        } else {
            let max_s = day_list[0].2.max(1.0);
            let max_chars = day_list.iter().map(|b| b.3).max().unwrap_or(1).max(1);
            for (di, (id, btitle, bsecs, bchars)) in day_list.into_iter().enumerate() {
                let maybe_id = books.iter().any(|b| b.id == *id).then(|| id.clone());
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
                                app.library_lang
                                    .is_zh()
                                    .then(|| app.chinese_ui_font_family())
                                    .flatten(),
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
                        if measure == ReadingMeasure::Chars {
                            bchars as f32 / max_chars as f32
                        } else {
                            (bsecs / max_s) as f32
                        },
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
            if counted.read_secs < 1.0
                && counted.read_chars == 0
                && !activity.finish_day(id, br).is_some_and(|d| {
                    bounds
                        .as_ref()
                        .is_none_or(|(s, e, _)| (*s..*e).contains(&d))
                })
            {
                return None;
            }
            let measured = rs::Day {
                read_chars: day_tot
                    .read_chars
                    .saturating_sub(activity.manual_in(Some(id), &bounds)),
                ..day_tot
            };
            let spd = measured.speed_over(tracker_settings.speed_audio, 60.0);
            Some((id.clone(), br, counted, spd))
        })
        .collect();
    reader_rows.sort_by(|a, b| b.2.read_secs.total_cmp(&a.2.read_secs));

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
        for (i, (id, br, counted, spd)) in reader_rows.iter().enumerate() {
            let lib_book = book_map.get(id.as_str()).copied();
            let id_open = id.clone();
            let id_ctx = id.clone();
            let in_library = lib_book.is_some();
            let completed = activity.finish_day(id, br).is_some();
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
            let started_str = activity
                .marks
                .get(id)
                .map(|m| rs::date(m.start))
                .or_else(|| br.first_read.map(&fmt_short_ts))
                .unwrap_or_else(|| "—".to_owned());
            let finished_str = activity
                .finish_day(id, br)
                .map(rs::date)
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
                            app.library_lang
                                .is_zh()
                                .then(|| app.chinese_ui_font_family())
                                .flatten(),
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
                        .text_color(if completed { th.green_ink } else { th.muted })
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
                row = row.tooltip(tip("Right-click for options", th.dark));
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
                    format!("BOOKS READ · {}", period_label.to_uppercase()),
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
    let korean = app.library_lang.is_ko();
    let Some(stats) = app
        .lib_vocab_stats
        .as_ref()
        .filter(|s| s.lang == app.library_lang)
    else {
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
            tooltip_title: Some(format!("Appears in {lbl}")),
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
                    format!(
                        "{} for 98% · {} occurrences in all",
                        fmt_int(stats.chars_cover_at[3] as u64),
                        fmt_int(stats.total_chars)
                    ),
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
                .flex_wrap()
                .gap(px(18.0))
                .child(
                    card(th)
                        .flex_1()
                        .min_w(th.sz(360.0))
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
                        .min_w(th.sz(360.0))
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
                    let Some((word, bcount, occ, levels)) = rows_arc.get(i) else {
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
                                    .w(th_c.sz(150.0))
                                    .flex_shrink_0()
                                    .overflow_hidden()
                                    .text_size(gpui::rems(12.0 / 16.0))
                                    .text_color(th_c.muted)
                                    .truncate()
                                    .child(
                                        levels
                                            .iter()
                                            .take(2)
                                            .cloned()
                                            .collect::<Vec<_>>()
                                            .join(" · "),
                                    ),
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
                                                    let lang = this.library_lang;
                                                    this.mark_word_known_for(&word_mark, lang, cx);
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
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .px(th.sz(16.0))
                    .py(th.sz(7.0))
                    .bg(with_alpha(th.mantle, 0.72))
                    .border_b_1()
                    .border_color(th.hairline)
                    .text_size(gpui::rems(11.0 / 16.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(th.muted)
                    .child(div().w(th.sz(40.0)).flex_shrink_0().child("#"))
                    .child(div().flex_1().min_w_0().child("WORD"))
                    .child(div().w(th.sz(150.0)).flex_shrink_0().child("LEVEL"))
                    .child(
                        div()
                            .w(th.sz(110.0))
                            .flex_shrink_0()
                            .text_right()
                            .child("BOOKS"),
                    )
                    .child(
                        div()
                            .w(th.sz(110.0))
                            .flex_shrink_0()
                            .text_right()
                            .child("COUNT"),
                    )
                    .child(div().w(th.sz(96.0)).flex_shrink_0()),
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
            lang: hanstat_reading_core::lang::Lang::Zh,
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
            extra: Default::default(),
        }
    }

    #[test]
    fn legacy_mark_uses_library_length_and_keeps_real_finish_separate() {
        use hanstat::{known::ReadBook, reading_stats as rs};
        let book = sample_book("Read", true, Some(1));
        let m = ReadBook {
            id: book.id.clone(),
            started: Some(2),
            finished: Some(3),
            ..Default::default()
        };
        let mut summary = rs::Summary {
            today: 10,
            ..Default::default()
        };
        let d = rs::Day {
            read_chars: 200,
            listen_chars: 100,
            ..Default::default()
        };
        summary.books.push((
            book.id.clone(),
            rs::BookRow {
                totals: d,
                finished: Some(1),
                ..Default::default()
            },
        ));
        let settings = rs::TrackerSettings {
            goal_listening: true,
            ..Default::default()
        };
        let activity = super::Activity::new(summary, settings, std::iter::once(&m), &[book]);
        assert_eq!(activity.summary.books_finished, 1);
        assert_eq!(activity.manual_in(None, &None), 700);
        assert_eq!(
            activity.finish_day("Read", &activity.summary.books[0].1),
            Some(3)
        );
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

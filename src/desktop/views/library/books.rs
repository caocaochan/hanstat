//! The Books tab.

use super::*;

/// Default, minimum, and maximum unscaled widths (in base pixels) for resizable
/// Library Books table columns.
pub(super) fn lib_col_width_bounds(col: HistCol, custom_ty: Option<FieldType>) -> (f32, f32, f32) {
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
        Author => (130.0, 70.0, 400.0),
        Field(_) => match custom_ty {
            Some(FieldType::Text) => (156.0, 80.0, 600.0),
            _ => (124.0, 76.0, 360.0),
        },
        Read => (68.0, 48.0, 180.0),
    }
}

/// Whether a column sorts ascending on its first click.
pub(super) fn sort_first_asc(col: HistCol, ty: Option<FieldType>) -> bool {
    use HistCol::*;
    match col {
        // Shortest, easiest, quickest and plainest first.
        Title | Chars | Difficulty | Style | Time | TimeLeft => true,
        Language | Segmenter | Format | Author | Series => true,
        Field(_) => matches!(ty, Some(FieldType::Text | FieldType::Date)),
        _ => false,
    }
}

pub(super) fn render_books_tab(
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
                    let hay = [b.title.as_str(), b.author.as_str()]
                        .into_iter()
                        .chain(series_name)
                        .chain(columns.texts(&b.id));
                    if !parsed_q.matches(hay) {
                        return None;
                    }
                }
                if !app.library_read.passes(b.is_completed(), b.progress) {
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
                    if active { Some(Icon::Confirm) } else { None },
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
            "Books you have not started",
        ),
        (
            "flt-read-prog",
            "In progress",
            ReadFilter::InProgress,
            "Books you have started and not finished",
        ),
        (
            "flt-read-yes",
            "Read",
            ReadFilter::Read,
            "Books read to the end or marked as read",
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
                            Icon::Collapse
                        } else {
                            Icon::Expand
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
                        Some(Icon::Filter),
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
                        Some(Icon::Library),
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
                HistCol::Author,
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
                                .child(icon(Icon::Close, 12., false, th.mauve_ink)),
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
                    Icon::Previous,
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
                    Icon::Next,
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
                    Icon::Confirm,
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
                | HistCol::Author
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
                        .child(icon(Icon::Add, 11.0, false, th.muted))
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
                                .child(icon(Icon::Previous, 11., false, th.muted)),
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
                                .child(icon(Icon::Next, 11., false, th.muted)),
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
                            .child(icon(Icon::Edit, 12., false, th.muted)),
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
                            .child(icon(Icon::Delete, 12., false, th.muted)),
                    ),
            );
        }
        if let Some(ref deleted) = app.lib_last_deleted_col {
            custom_chips = custom_chips.child(
                button(
                    "col-cust-undo",
                    format!("Undo delete “{}”", deleted.field.name),
                    Some(Icon::Undo),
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
                FieldType::Rating => "Rating",
                FieldType::Date => "Date",
            };
            let selected = app.lib_new_col_type == ft;
            type_seg = type_seg.child(
                segmented_item(("col-ft", ti), lbl, selected, th)
                    .when(ft == FieldType::Rating, |d| {
                        d.gap(px(4.0)).child(icon(
                            Icon::Rating,
                            11.5,
                            true,
                            if selected { th.text } else { th.muted },
                        ))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.lib_new_col_type = ft;
                        cx.notify();
                    })),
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
                                            Some(Icon::Undo),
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
                                        Some(Icon::Undo),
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
                                            "Add column"
                                        },
                                        Some(if app.lib_renaming_col.is_some() {
                                            Icon::Confirm
                                        } else {
                                            Icon::Add
                                        }),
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
                                Some(Icon::Confirm),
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
                                Some(Icon::Undo),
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
                                Some(Icon::Library),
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
                                Some(Icon::Refresh),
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
                                Some(Icon::Undo),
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
                                Some(Icon::Delete),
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
                            button(
                                "bulk-clear",
                                "Clear",
                                Some(Icon::Close),
                                ButtonVariant::Ghost,
                                false,
                                th,
                            )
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
                Some(Icon::Undo),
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
                Some(Icon::AddBooks),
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
                Icon::Library,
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
        let fg = if active { th.mauve_ink } else { th.muted };
        let hover_fg = th.text;
        let mut h = div()
            .id(id)
            .flex()
            .items_center()
            .gap(px(3.0))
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
            .child(div().min_w_0().truncate().child(label))
            .when(active, |d| {
                d.child(icon(
                    if app.library_sort_asc {
                        Icon::ArrowUp
                    } else {
                        Icon::ArrowDown
                    },
                    12.0,
                    false,
                    fg,
                ))
            });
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
                    d.child(icon(Icon::Confirm, 10.0, true, th.on_accent))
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
            if col == HistCol::Chars && (app.library_all_langs || app.library_lang.is_latin()) {
                // Counted in words there.
                "LENGTH".to_owned()
            } else {
                book_columns::header(col, columns)
            },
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
                    "Mark as read — adds this book's frequent words to known vocabulary. Or only set when you started it"
                },
                th.dark,
            ))
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.edit_reading_dates(&id_mark, cx);
            }))
            .child(icon(
                Icon::Confirm,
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
                        d.child(icon(Icon::Confirm, 10.0, true, th.on_accent))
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

        let row_group = SharedString::from(format!("lib-row-{idx}"));
        let mut book_cell = div()
            .id(("lib-book-open", idx))
            .relative()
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
            )
            .child(drop_label(row_group.clone(), "Set as cover", th));
        book_cell = if let Some(bw) = explicit_book_base {
            book_cell.w(th.sz(bw)).flex_shrink_0()
        } else {
            book_cell.flex_1().min_w(th.sz(200.0))
        };

        let whose = Whose::Book(book.id.clone());
        let mut row = takes_cover(div().id(("lib-book-row", idx)), whose, th, cx)
            .group(row_group)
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
                            let mut row = div()
                                .id(("lib-cf-rat", cell_id))
                                .w(col_w)
                                .flex_shrink_0()
                                .overflow_hidden()
                                .pl(th.sz(14.0))
                                .pr(th.sz(6.0))
                                .flex()
                                .items_center()
                                .gap(px(2.0))
                                .cursor(CursorStyle::PointingHand)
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
                                }));
                            for st in 1..=5u8 {
                                row = row.child(icon(
                                    Icon::Rating,
                                    12.0,
                                    st <= stars,
                                    if st <= stars { th.yellow_ink } else { th.muted },
                                ));
                            }
                            row.into_any_element()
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
                                    .child(icon(Icon::Confirm, 12., false, th.on_accent)),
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
                                    .child(icon(Icon::Close, 12., false, th.muted)),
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
                            .child(icon(Icon::Reader, 13.5, false, th.text))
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
                            .child(icon(Icon::More, 14.5, false, th.subtext1))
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

//! The Stats tab: the collection and its vocabulary.

use super::*;
use hanstat_reading_core::lang::CountUnit;

pub(super) fn render_stats_tab(
    app: &YeduApp,
    books: &[BookRow],
    th: &YeduTheme,
    window: &mut Window,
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
        LibraryStatsSub::Reading => render_reading_activity_stats(app, books, th, window, cx),
        LibraryStatsSub::Vocabulary => render_vocabulary_stats(app, th, cx),
    };

    div()
        .flex()
        .flex_col()
        .gap(px(18.0))
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(10.0))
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

pub(super) fn kpi_tile(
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

pub(super) fn render_collection_stats(
    app: &YeduApp,
    books: &[BookRow],
    th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> Div {
    let counted_in = app.library_lang.spec().count_unit;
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
            Some(Icon::AddBooks),
            ButtonVariant::Primary,
            false,
            th,
        )
        .on_click(cx.listener(|this, _, _, cx| {
            this.pick_and_open_book(cx);
        }))
        .into_any_element();
        return placeholder_message(
            Icon::Library,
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
    let weighted_known = (w_den > 0.0).then_some(w_known / w_den);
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
            let unit = counted_in.plural_short();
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
            let unit = counted_in.plural_short();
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
                    match counted_in {
                        CountUnit::Syllables => "HANGUL SYLLABLES",
                        CountUnit::Words => "WORDS WITH NAMES",
                        _ => "CHARACTERS",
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
                    let unit_l = counted_in.plural_short();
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
                                    counted_in.plural_short()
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
                            BarChartScale::CompactCount,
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
                        .child({
                            let fmt_len = |n: f32| -> String {
                                let v = n.round().max(0.0) as u64;
                                if v == 0 {
                                    "0".to_owned()
                                } else if v >= 1_000_000 {
                                    format!("{:.1}M", v as f64 / 1_000_000.0)
                                } else if v >= 1_000 {
                                    format!("{}k", (v + 500) / 1_000)
                                } else {
                                    v.to_string()
                                }
                            };
                            let x_ticks: Vec<(f32, String)> = [0.0_f32, 0.25, 0.5, 0.75, 1.0]
                                .into_iter()
                                .map(|t| (t, fmt_len(t * t * max_len)))
                                .collect();
                            let cap = format!("Book length ({})", counted_in.plural());
                            scatter_plot_interactive(
                                &dots,
                                &x_ticks,
                                Some(&cap),
                                200.0,
                                app.chart_hovered_dot,
                                th,
                                cx,
                            )
                        }),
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
                                        Some(Icon::Reader),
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
                                        .flex()
                                        .items_center()
                                        .gap(px(6.0))
                                        .child(icon(Icon::Confirm, 12.5, false, th.green_ink))
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .truncate()
                                                .text_size(th.sz(13.0))
                                                .text_color(th.text)
                                                .child(b.title.clone()),
                                        ),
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

pub(super) fn render_vocabulary_stats(
    app: &YeduApp,
    th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> Div {
    let counted_in = app.library_lang.spec().count_unit;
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
                .when(counted_in != CountUnit::Words, |row| {
                    row.child(kpi_tile(
                        if counted_in == CountUnit::Syllables {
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
                })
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
                .when(counted_in != CountUnit::Words, |row| {
                    row.child(kpi_tile(
                        if counted_in == CountUnit::Syllables {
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
                    ))
                }),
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
                            BarChartScale::CompactCount,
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
                                            "Known",
                                            Some(Icon::KnownWord),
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
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .text_size(gpui::rems(12.0 / 16.0))
                                    .text_color(th.muted)
                                    .child("Click + to mark known immediately"),
                            )
                            .child(
                                button(
                                    "widespread-export-csv",
                                    "Export .csv",
                                    Some(Icon::Export),
                                    ButtonVariant::Secondary,
                                    false,
                                    th,
                                )
                                .h(th.sz(26.0))
                                .px(th.sz(9.0))
                                .text_size(gpui::rems(11.5 / 16.0))
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.export_widespread_unknown_dialog(true, cx);
                                    },
                                )),
                            )
                            .child(
                                button(
                                    "widespread-export-txt",
                                    "Export .txt",
                                    Some(Icon::Export),
                                    ButtonVariant::Secondary,
                                    false,
                                    th,
                                )
                                .h(th.sz(26.0))
                                .px(th.sz(9.0))
                                .text_size(gpui::rems(11.5 / 16.0))
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.export_widespread_unknown_dialog(false, cx);
                                    },
                                )),
                            ),
                    ),
            )
            .child(
                div()
                    .id("widespread-unknown-xscroll")
                    .w_full()
                    .overflow_x_scroll()
                    .child(
                        div()
                            .min_w(th.sz(620.0))
                            .w_full()
                            .flex()
                            .flex_col()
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
                            .child(list_el),
                    ),
            );
        out = out.child(tbl);
    }

    out
}

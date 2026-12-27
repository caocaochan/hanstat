//! Reading dates, series and resetting a book.

use super::*;

fn parse_date(s: &str, today: i32) -> Result<i32, String> {
    let d = s
        .trim()
        .parse::<jiff::civil::Date>()
        .map_err(|_| "Enter a valid date in YYYY-MM-DD format.")?;
    let day = rs::days_from_civil(d.year() as i64, d.month() as i64, d.day() as i64) as i32;
    if d.year() < 1900 || day > today || rs::date(day) != s.trim() {
        return Err("Use YYYY-MM-DD between 1900-01-01 and the current reading day.".into());
    }
    Ok(day)
}

/// The start date, or none for a blank field.
pub(crate) fn parse_start_date(s: &str, today: i32) -> Result<Option<i32>, String> {
    (!s.trim().is_empty())
        .then(|| parse_date(s, today))
        .transpose()
}

pub(crate) fn parse_reading_dates(
    start: &str,
    end: &str,
    today: i32,
) -> Result<(Option<i32>, i32), String> {
    let end = parse_date(end, today)?;
    let start = parse_start_date(start, today)?;
    if start.is_some_and(|d| d > end) {
        return Err("The start date must be on or before the finish date.".into());
    }
    Ok((start, end))
}

pub(super) fn render_reading_dates(
    app: &YeduApp,
    th: &YeduTheme,
    window: &Window,
    cx: &mut Context<YeduApp>,
) -> Div {
    let Some(form) = &app.reading_dates else {
        return div();
    };
    // A read mark keeps its start date itself.
    let start_only = !form.editing && !form.finishing;
    let heading = if form.editing {
        "Edit reading dates"
    } else {
        "Mark as read"
    };
    let body = div()
        .p(px(20.0))
        .flex()
        .flex_col()
        .gap(px(14.0))
        .text_color(th.text)
        .child(div().font_weight(FontWeight::MEDIUM).truncate().child(form.title.clone()))
        .child(
            div()
                .flex()
                .gap(px(12.0))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(div().text_size(th.sz(12.0)).text_color(th.subtext1).child("Started (optional)"))
                        .child(text_input(&form.start, th, window, cx)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(div().text_size(th.sz(12.0)).text_color(th.subtext1).child("Finished"))
                        .child(text_input(&form.end, th, window, cx)),
                ),
        )
        .child(
            div()
                .text_size(th.sz(12.0))
                .line_height(th.sz(18.0))
                .text_color(th.muted)
                .child("Use YYYY-MM-DD. Untracked characters are spread across these dates. Leave Started blank to count them on the finish date."),
        )
        .when(start_only, |d| {
            d.child(
                div()
                    .text_size(th.sz(12.0))
                    .line_height(th.sz(18.0))
                    .text_color(th.muted)
                    .child("Not finished, or dropped? “Save start date” keeps only that date and leaves the book unread."),
            )
        })
        .when_some(form.error.clone(), |d, e| {
            d.child(div().text_size(th.sz(12.0)).text_color(th.red_ink).child(e))
        });

    let footer = div()
        .flex()
        .flex_wrap()
        .gap(px(8.0))
        .justify_end()
        .when(form.editing, |d| {
            d.child(
                button(
                    "dates-unmark",
                    "Unmark read",
                    Some(Icon::Undo),
                    ButtonVariant::Danger,
                    false,
                    th,
                )
                .on_click(cx.listener(|this, _, _, cx| this.save_reading_dates(true, cx))),
            )
        })
        .child(
            button(
                "dates-cancel",
                "Cancel",
                None,
                ButtonVariant::Secondary,
                false,
                th,
            )
            .on_click(cx.listener(|this, _, window, cx| {
                this.close_active_modal(Some(window), cx);
            })),
        )
        .when(start_only, |d| {
            d.child(
                button(
                    "dates-start-only",
                    "Save start date",
                    Some(Icon::Calendar),
                    ButtonVariant::Secondary,
                    false,
                    th,
                )
                .on_click(cx.listener(|this, _, _, cx| this.save_start_date(cx))),
            )
        })
        .child(
            button(
                "dates-save",
                if form.editing { "Save" } else { "Mark read" },
                Some(Icon::Confirm),
                ButtonVariant::Primary,
                false,
                th,
            )
            .on_click(cx.listener(|this, _, _, cx| this.save_reading_dates(false, cx))),
        );

    let close_btn = icon_button("dates-close-x", Icon::Close, false, None, th)
        .on_click(cx.listener(|this, _, window, cx| {
            this.close_active_modal(Some(window), cx);
        }))
        .into_any_element();

    modal_frame(
        460.0,
        None,
        heading,
        None,
        close_btn,
        body.into_any_element(),
        Some(footer.into_any_element()),
        th,
    )
}

pub(super) fn render_edit_series(
    app: &YeduApp,
    th: &YeduTheme,
    window: &Window,
    cx: &mut Context<YeduApp>,
) -> Div {
    let Some(form) = &app.book_series_edit else {
        return div();
    };
    let body = div()
        .p(px(20.0))
        .flex()
        .flex_col()
        .gap(px(14.0))
        .text_color(th.text)
        .child(div().font_weight(FontWeight::MEDIUM).truncate().child(form.title.clone()))
        .child(
            div()
                .flex()
                .gap(px(12.0))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(div().text_size(th.sz(12.0)).text_color(th.subtext1).child("Series name"))
                        .child(text_input(&form.series, th, window, cx)),
                )
                .child(
                    div()
                        .w(px(110.0))
                        .flex_none()
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(div().text_size(th.sz(12.0)).text_color(th.subtext1).child("Volume #"))
                        .child(text_input(&form.volume, th, window, cx)),
                ),
        )
        .child(
            div()
                .text_size(th.sz(12.0))
                .line_height(th.sz(18.0))
                .text_color(th.muted)
                .child("Manual series overrides sync across Desktop and Android and are honored by the Series column and Reading Path."),
        )
        .when_some(form.error.clone(), |d, e| {
            d.child(div().text_size(th.sz(12.0)).text_color(th.red_ink).child(e))
        });

    let footer = div()
        .flex()
        .flex_wrap()
        .gap(px(8.0))
        .justify_end()
        .when(form.has_existing, |d| {
            d.child(
                button(
                    "series-clear",
                    "Clear series",
                    Some(Icon::Delete),
                    ButtonVariant::Danger,
                    false,
                    th,
                )
                .on_click(cx.listener(|this, _, _, cx| this.save_book_series(true, cx))),
            )
        })
        .child(
            button(
                "series-cancel",
                "Cancel",
                None,
                ButtonVariant::Secondary,
                false,
                th,
            )
            .on_click(cx.listener(|this, _, window, cx| {
                this.close_active_modal(Some(window), cx);
            })),
        )
        .child(
            button(
                "series-save",
                "Save",
                Some(Icon::Confirm),
                ButtonVariant::Primary,
                false,
                th,
            )
            .on_click(cx.listener(|this, _, _, cx| this.save_book_series(false, cx))),
        );

    let close_btn = icon_button("series-close-x", Icon::Close, false, None, th)
        .on_click(cx.listener(|this, _, window, cx| {
            this.close_active_modal(Some(window), cx);
        }))
        .into_any_element();

    modal_frame(
        460.0,
        None,
        "Edit book series",
        None,
        close_btn,
        body.into_any_element(),
        Some(footer.into_any_element()),
        th,
    )
}

#[test]
pub(super) fn validate_reading_dates() {
    let today = rs::days_from_civil(2024, 3, 1) as i32;
    assert_eq!(
        parse_reading_dates("2024-02-29", "2024-03-01", today),
        Ok((Some(today - 1), today))
    );
    assert_eq!(
        parse_reading_dates("", "2024-03-01", today),
        Ok((None, today))
    );
    assert!(parse_reading_dates("2023-02-29", "2024-03-01", today).is_err());
    assert!(parse_reading_dates("2024-03-01", "2024-02-29", today).is_err());
    assert!(parse_reading_dates("", "2024-03-02", today).is_err());
    assert_eq!(parse_start_date(" ", today), Ok(None));
    assert_eq!(parse_start_date("2024-02-29", today), Ok(Some(today - 1)));
    assert!(parse_start_date("2024-03-02", today).is_err());
}

pub(super) fn render_reset_book_confirm_modal(
    app: &YeduApp,
    th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> Div {
    let Some(info) = app.reset_book_confirm.clone() else {
        return div();
    };
    let has_stats =
        info.read_secs >= 1.0 || info.read_chars > 0 || info.listen_secs >= 1.0 || info.finished;
    let heading = if info.from_stats_delete {
        "Delete reading stats?"
    } else {
        "Reset reading data"
    };
    let confirm_label = if info.from_stats_delete {
        "Delete"
    } else {
        "Reset"
    };
    let body = if has_stats {
        let mut bits = Vec::new();
        if info.read_secs >= 1.0 {
            bits.push(crate::store::fmt_duration(info.read_secs));
        }
        if info.read_chars > 0 {
            bits.push(format!("{} chars", fmt_int(info.read_chars)));
        }
        if info.listen_secs >= 1.0 {
            bits.push(format!(
                "{} listening",
                crate::store::fmt_duration(info.listen_secs)
            ));
        }
        let stats_note = if bits.is_empty() {
            "all recorded reading stats".to_owned()
        } else {
            bits.join(" · ")
        };
        if info.in_library {
            if info.from_stats_delete {
                format!(
                    "Delete all reading stats for “{}”? This removes {stats_note} and resets your saved page to the start. This can’t be undone.",
                    info.title
                )
            } else {
                format!(
                    "Reset all reading data for “{}”? This removes {stats_note} and resets your saved page to the start. This can’t be undone.",
                    info.title
                )
            }
        } else {
            format!(
                "Delete all reading stats for “{}”? This removes {stats_note} from your reading history. This can’t be undone.",
                info.title
            )
        }
    } else if info.in_library {
        format!(
            "Reset reading progress for “{}”? Your saved page will be reset to the start and it will be taken off Recently read.",
            info.title
        )
    } else {
        format!(
            "Delete reading history for “{}”? This can’t be undone.",
            info.title
        )
    };
    let body = if app.store.known.read_book(&info.id).is_some() {
        format!(
            "{body} The read mark stays. Unmark the book separately to remove its backfilled characters."
        )
    } else {
        body
    };
    let sync_note = match (info.in_library, app.is_sync_active()) {
        (true, true) => {
            if info.from_stats_delete {
                "The book stays in your Library. This will also remove its reading stats on synced devices."
            } else {
                "The book stays in your Library. This will also reset it on synced devices."
            }
        }
        (true, false) => "The book stays in your Library.",
        (false, true) => "This will also remove its reading stats on synced devices.",
        (false, false) => "This permanently removes the reader sessions.",
    };

    let content = div()
        .p(px(20.0))
        .flex()
        .flex_col()
        .gap(px(12.0))
        .child(
            div()
                .text_size(th.sz(13.0))
                .line_height(th.sz(20.0))
                .text_color(th.subtext1)
                .child(body),
        )
        .child(
            div()
                .text_size(th.sz(12.0))
                .text_color(th.muted)
                .child(sync_note),
        );

    let footer = div()
        .flex()
        .justify_end()
        .gap(px(8.0))
        .child(
            button(
                "reset-bk-cancel",
                "Cancel",
                None,
                ButtonVariant::Secondary,
                false,
                th,
            )
            .on_click(cx.listener(|this, _, window, cx| {
                this.close_active_modal(Some(window), cx);
            })),
        )
        .child(
            button(
                "reset-bk-confirm",
                confirm_label,
                Some(if info.from_stats_delete {
                    Icon::Delete
                } else {
                    Icon::Undo
                }),
                ButtonVariant::Danger,
                false,
                th,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.confirm_reset_book(cx);
            })),
        );

    let close_btn = icon_button("reset-bk-x", Icon::Close, false, None, th)
        .on_click(cx.listener(|this, _, window, cx| {
            this.close_active_modal(Some(window), cx);
        }))
        .into_any_element();

    modal_frame(
        440.0,
        None,
        heading,
        None,
        close_btn,
        content.into_any_element(),
        Some(footer.into_any_element()),
        th,
    )
}

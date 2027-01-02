//! Beautiful Reading Session Summary modal & Book Overview reading sessions card.

use crate::app::YeduApp;
use crate::charts::progress_ring;
use crate::components::{
    ButtonVariant, book_cover, button, card, icon_button, kicker, modal_frame, pill_badge,
    progress_bar,
};
use crate::icons::{Icon, icon};
use crate::store::{fmt_duration, fmt_int};
use crate::theme::{YeduTheme, with_alpha};
use gpui::{
    Context, CursorStyle, Div, FontWeight, SharedString, div, linear_color_stop, linear_gradient,
    prelude::*, px,
};
use hanstat::reading_stats as rs;
use hanstat_reading_core::lang::{CountUnit, Lang};
use hanstat_stats::stats::{
    MergedBookSession, session_effective_chars, session_effective_secs, session_speed_cpm,
};

fn unit_labels(lang: Lang) -> (&'static str, &'static str) {
    match lang.spec().count_unit {
        CountUnit::Syllables => ("Syllables read", "spm"),
        CountUnit::Words => ("Words read", "wpm"),
        _ => ("Characters read", "cpm"),
    }
}

fn unit_short(lang: Lang) -> &'static str {
    match lang.spec().count_unit {
        CountUnit::Syllables => "syl",
        CountUnit::Words => "words",
        _ => "ch",
    }
}

fn month_short(m: u32) -> &'static str {
    match m {
        1 => "Jan",
        2 => "Feb",
        3 => "Mar",
        4 => "Apr",
        5 => "May",
        6 => "Jun",
        7 => "Jul",
        8 => "Aug",
        9 => "Sep",
        10 => "Oct",
        11 => "Nov",
        12 => "Dec",
        _ => "",
    }
}

pub(crate) fn format_session_date_label(start_unix: u64, end_unix: u64) -> String {
    let ts = if start_unix > 0 { start_unix } else { end_unix };
    if ts == 0 {
        return "Recorded session".to_owned();
    }
    let now_u = crate::store::now_unix();
    let today_cal = rs::local_calendar_day(now_u);
    let sess_cal = rs::local_calendar_day(ts);
    let (now_y, _, _) = rs::civil(i64::from(today_cal));
    let (y, m, d) = rs::civil(i64::from(sess_cal));
    let day_str = if sess_cal == today_cal {
        "Today".to_owned()
    } else if sess_cal == today_cal - 1 {
        "Yesterday".to_owned()
    } else if y == now_y {
        format!("{} {d}", month_short(m))
    } else {
        format!("{} {d}, {y}", month_short(m))
    };

    let (sh, sm) = rs::local_hm(ts);
    let end_ts = end_unix.max(ts);
    let (eh, em) = rs::local_hm(end_ts);
    if end_ts.saturating_sub(ts) < 60 && sh == eh && sm == em {
        format!("{day_str} · {sh:02}:{sm:02}")
    } else {
        format!("{day_str} · {sh:02}:{sm:02} – {eh:02}:{em:02}")
    }
}

pub(crate) fn format_session_date_for_confirm(
    start_unix: u64,
    end_unix: u64,
    fallback_day: Option<i32>,
) -> String {
    if start_unix > 0 || end_unix > 0 {
        return format_session_date_label(start_unix, end_unix);
    }
    if let Some(day) = fallback_day {
        let today_cal = rs::local_calendar_day(crate::store::now_unix());
        let (now_y, _, _) = rs::civil(i64::from(today_cal));
        let (y, m, d) = rs::civil(i64::from(day));
        return if day == today_cal {
            "Today".to_owned()
        } else if day == today_cal - 1 {
            "Yesterday".to_owned()
        } else if y == now_y {
            format!("{} {d}", month_short(m))
        } else {
            format!("{} {d}, {y}", month_short(m))
        };
    }
    "Recorded session".to_owned()
}

fn format_short_day_name(unix_secs: u64) -> String {
    if unix_secs == 0 {
        return "Earlier".to_owned();
    }
    let now_u = crate::store::now_unix();
    let today_cal = rs::local_calendar_day(now_u);
    let sess_cal = rs::local_calendar_day(unix_secs);
    let (now_y, _, _) = rs::civil(i64::from(today_cal));
    let (y, m, d) = rs::civil(i64::from(sess_cal));
    if sess_cal == today_cal {
        "Today".to_owned()
    } else if sess_cal == today_cal - 1 {
        "Yesterday".to_owned()
    } else if y == now_y {
        format!("{} {d}", month_short(m))
    } else {
        format!("{} {d}, {y}", month_short(m))
    }
}

/// Editorial Reading Session Summary modal (shown when stopping tracking or leaving
/// the reader after > 5 min, or when clicking any past session in Book Overview).
pub fn render_session_summary_modal(
    app: &YeduApp,
    th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> Div {
    let Some(data) = app.session_summary_dialog.as_ref() else {
        return div();
    };
    let eff_secs = session_effective_secs(&data.totals, data.goal_listening);
    let eff_chars = session_effective_chars(&data.totals, data.goal_listening);
    let speed = session_speed_cpm(&data.totals, data.speed_audio);
    let (unit_lbl, pace_unit) = unit_labels(data.lang);
    let date_line = format_session_date_label(data.start_unix, data.end_unix);
    let cover_asset = app.store.covers.get(&data.book_id);
    let cover_img = cover_asset.map(|c| c.image.clone());
    let cover_accent = cover_asset.map(|c| c.aura).unwrap_or(th.mauve);

    let duration_sub = if data.totals.listen_secs >= 60.0 && data.totals.read_secs >= 60.0 {
        format!(
            "{} read · {} listen",
            fmt_duration(data.totals.read_secs),
            fmt_duration(data.totals.listen_secs)
        )
    } else if data.totals.listen_secs >= 60.0 && data.totals.read_secs < 60.0 {
        "Read aloud listening".to_owned()
    } else {
        "Active reading".to_owned()
    };

    // Reading pace delta vs 30-day measured average
    let pace_sub = match (speed, data.avg_speed_cpm) {
        (Some(cur), Some(avg)) if avg >= 10.0 => {
            let diff = (cur - avg).round() as i64;
            if diff >= 3 {
                Some((format!("+{diff} vs 30d avg"), th.green_ink, th.green))
            } else if diff <= -3 {
                Some((format!("{diff} vs 30d avg"), th.muted, th.overlay0))
            } else {
                Some(("Right on 30d avg".to_owned(), th.teal_ink, th.teal))
            }
        }
        (Some(_), None) => Some(("Session pace".to_owned(), th.muted, th.overlay0)),
        _ => None,
    };

    // Book progress gain: prefer recorded start->end progress delta, fall back to chars/book_total
    let gained_pct: Option<f32> = match data.book_progress_start {
        Some(sp) if data.book_progress_end > sp + 0.0005 => {
            Some((data.book_progress_end - sp) * 100.0)
        }
        _ if data.book_total_chars > 0 && eff_chars > 0 => {
            Some(((eff_chars as f64 / data.book_total_chars as f64) * 100.0).min(100.0) as f32)
        }
        _ => None,
    };
    let end_pct = (data.book_progress_end * 100.0).clamp(0.0, 100.0);
    let progress_headline = match data.book_progress_start {
        Some(sp) if data.book_progress_end > sp + 0.004 => {
            format!("{:.0}% → {:.0}%", (sp * 100.0).clamp(0.0, 100.0), end_pct)
        }
        _ => format!("{end_pct:.0}% complete"),
    };

    // Daily context (ring fraction & copy)
    let goal_frac = data
        .day_goal
        .map(|g| {
            let d = rs::Day {
                read_secs: data.day_total_secs,
                read_chars: data.day_total_chars,
                ..Default::default()
            };
            g.progress(&d)
        })
        .unwrap_or(0.0);

    let header_bg = linear_gradient(
        135.0,
        linear_color_stop(
            with_alpha(cover_accent, if th.dark { 0.16 } else { 0.12 }),
            0.0,
        ),
        linear_color_stop(with_alpha(th.blue, if th.dark { 0.06 } else { 0.05 }), 1.0),
    );

    let metric_tile =
        |lbl: &'static str, val: String, val_col: gpui::Hsla, sub_el: gpui::AnyElement| {
            div()
                .flex_1()
                .min_w(px(0.0))
                .p(px(14.0))
                .rounded(px(12.0))
                .bg(th.mantle)
                .border_1()
                .border_color(th.hairline)
                .flex()
                .flex_col()
                .gap(px(5.0))
                .child(kicker(lbl, th.muted))
                .child(
                    div()
                        .text_size(gpui::rems(21.0 / 16.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(val_col)
                        .whitespace_nowrap()
                        .child(val),
                )
                .child(sub_el)
        };

    let mut shell = div()
        .w(th.sz(560.0))
        .max_w_full()
        .max_h_full()
        .rounded(px(16.0))
        .bg(th.base)
        .border_1()
        .border_color(th.popover_border)
        .shadow(th.popover_shadow())
        .overflow_hidden()
        .flex()
        .flex_col();

    // 1. Tinted editorial header with cover + title + time range
    shell = shell.child(
        div()
            .flex_none()
            .w_full()
            .px(px(22.0))
            .py(px(18.0))
            .rounded_t(px(15.0))
            .bg(header_bg)
            .border_b_1()
            .border_color(th.hairline)
            .flex()
            .items_start()
            .gap(px(16.0))
            .child(book_cover(
                &data.book_title,
                cover_img,
                th.mauve,
                50.0,
                71.0,
                false,
                th,
            ))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .flex_wrap()
                            .gap(px(6.0))
                            .child(pill_badge(
                                if data.is_past_session {
                                    "PAST SESSION"
                                } else {
                                    "READING SESSION"
                                },
                                th.mauve,
                                th.mauve_ink,
                                th.dark,
                            ))
                            .when(data.segment_count > 1, |row| {
                                row.child(pill_badge(
                                    format!("{} sessions merged", data.segment_count),
                                    th.blue,
                                    th.blue_ink,
                                    th.dark,
                                ))
                            }),
                    )
                    .child(
                        div()
                            .when_some(
                                data.lang
                                    .is_zh()
                                    .then(|| app.chinese_ui_font_family())
                                    .flatten(),
                                |d, f| d.font_family(f),
                            )
                            .text_size(gpui::rems(17.0 / 16.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(th.text)
                            .line_height(gpui::relative(1.25))
                            .child(data.book_title.clone()),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .text_size(gpui::rems(12.5 / 16.0))
                            .text_color(th.subtext1)
                            .child(icon(Icon::Calendar, 13.0, false, th.muted))
                            .child(date_line.clone()),
                    ),
            )
            .child(
                icon_button("session-summary-close", Icon::Close, false, None, th).on_click(
                    cx.listener(|this, _, window, cx| {
                        this.close_active_modal(Some(window), cx);
                    }),
                ),
            ),
    );

    // 2. Body: hero metrics + book progress + daily context
    let mut body = div()
        .id("session-summary-body")
        .w_full()
        .flex_auto()
        .min_h_0()
        .overflow_y_scroll()
        .px(px(22.0))
        .py(px(18.0))
        .flex()
        .flex_col()
        .gap(px(14.0));

    // Hero 3-metric strip
    let speed_str = speed
        .map(|s| format!("{} {pace_unit}", fmt_int(s.round() as u64)))
        .unwrap_or_else(|| "—".to_owned());
    let pace_sub_el = if let Some((txt, ink, tint)) = pace_sub {
        div()
            .flex()
            .items_center()
            .child(pill_badge(txt, tint, ink, th.dark))
            .into_any_element()
    } else {
        div()
            .text_size(gpui::rems(11.5 / 16.0))
            .text_color(th.muted)
            .child("Read more for pace")
            .into_any_element()
    };

    body = body.child(
        div()
            .w_full()
            .flex()
            .gap(px(10.0))
            .child(metric_tile(
                "TIME READ",
                fmt_duration(eff_secs),
                th.mauve_ink,
                div()
                    .text_size(gpui::rems(11.5 / 16.0))
                    .text_color(th.muted)
                    .child(duration_sub)
                    .into_any_element(),
            ))
            .child(metric_tile(
                match data.lang.spec().count_unit {
                    CountUnit::Syllables => "SYLLABLES",
                    CountUnit::Words => "WORDS",
                    _ => "CHARACTERS",
                },
                if eff_chars > 0 {
                    fmt_int(eff_chars)
                } else {
                    "—".to_owned()
                },
                th.text,
                div()
                    .text_size(gpui::rems(11.5 / 16.0))
                    .text_color(th.muted)
                    .child(unit_lbl)
                    .into_any_element(),
            ))
            .child(metric_tile("PACE", speed_str, th.blue_ink, pace_sub_el)),
    );

    // Book Progress Card
    if data.book_total_chars > 0 || data.book_progress_end > 0.0 {
        let rem_text = if end_pct >= 99.5 {
            "Book finished!".to_owned()
        } else if let Some(rem) = data.est_remaining_secs {
            let speed_note = speed
                .map(|s| format!(" at {} {pace_unit}", fmt_int(s.round() as u64)))
                .unwrap_or_default();
            format!("~{} remaining{speed_note}", fmt_duration(rem))
        } else {
            format!("{:.0}% through the book", end_pct)
        };

        body = body.child(
            div()
                .w_full()
                .p(px(14.0))
                .rounded(px(12.0))
                .bg(th.mantle)
                .border_1()
                .border_color(th.hairline)
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .child(icon(Icon::Reader, 13.0, false, th.teal_ink))
                                .child(kicker("BOOK PROGRESS", th.subtext1)),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .when_some(gained_pct.filter(|&g| g >= 0.05), |row, g| {
                                    let label = if g >= 1.0 {
                                        format!("+{g:.1}%")
                                    } else {
                                        format!("+{g:.2}%")
                                    };
                                    row.child(pill_badge(label, th.teal, th.teal_ink, th.dark))
                                })
                                .child(
                                    div()
                                        .text_size(gpui::rems(12.5 / 16.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(th.text)
                                        .child(progress_headline),
                                ),
                        ),
                )
                .child(progress_bar(
                    data.book_progress_end,
                    8.0,
                    th.teal,
                    th.blue,
                    th,
                ))
                .child(
                    div()
                        .text_size(gpui::rems(11.5 / 16.0))
                        .text_color(th.muted)
                        .child(rem_text),
                ),
        );
    }

    // Daily Goal & Streak Context Card
    let day_title = if data.is_past_session {
        format!(
            "{} total",
            format_short_day_name(data.end_unix.max(data.start_unix))
        )
    } else {
        "Today's reading".to_owned()
    };
    let goal_detail = if let Some(goal) = data.day_goal {
        let mut parts = Vec::new();
        if goal.minutes > 0 {
            parts.push(format!(
                "{} / {} min",
                fmt_duration(data.day_total_secs),
                goal.minutes
            ));
        }
        if goal.chars > 0 {
            parts.push(format!(
                "{} / {} {}",
                fmt_int(data.day_total_chars),
                fmt_int(goal.chars),
                unit_short(data.lang)
            ));
        }
        parts.join(" · ")
    } else {
        let mut parts = vec![fmt_duration(data.day_total_secs)];
        if data.day_total_chars > 0 {
            parts.push(format!(
                "{} {}",
                fmt_int(data.day_total_chars),
                unit_short(data.lang)
            ));
        }
        parts.join(" · ")
    };

    let ring_col = if data.day_goal_met {
        th.green
    } else {
        th.mauve
    };
    body = body.child(
        div()
            .w_full()
            .p(px(14.0))
            .rounded(px(12.0))
            .bg(th.mantle)
            .border_1()
            .border_color(th.hairline)
            .flex()
            .items_center()
            .gap(px(14.0))
            .when(data.day_goal.is_some(), |row| {
                row.child(progress_ring(
                    goal_frac,
                    58.0,
                    6.0,
                    ring_col,
                    with_alpha(th.surface1, 0.7),
                    div()
                        .text_size(gpui::rems(12.5 / 16.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(if data.day_goal_met {
                            th.green_ink
                        } else {
                            th.text
                        })
                        .child(format!("{:.0}%", (goal_frac * 100.0).min(100.0))),
                ))
            })
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .flex_wrap()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .text_size(gpui::rems(13.5 / 16.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(th.text)
                                    .child(if data.day_goal_met {
                                        if data.is_past_session {
                                            "Daily goal reached".to_owned()
                                        } else {
                                            "Daily goal met!".to_owned()
                                        }
                                    } else {
                                        day_title
                                    }),
                            )
                            .when(data.day_goal_met, |r| {
                                r.child(icon(Icon::Complete, 14.0, true, th.green_ink))
                            }),
                    )
                    .child(
                        div()
                            .text_size(gpui::rems(12.0 / 16.0))
                            .text_color(th.muted)
                            .child(goal_detail),
                    ),
            )
            .when(!data.is_past_session && data.streak_current > 0, |row| {
                let is_record =
                    data.streak_current >= data.streak_longest && data.streak_current > 1;
                row.child(
                    div()
                        .flex_none()
                        .px(px(11.0))
                        .py(px(8.0))
                        .rounded(px(10.0))
                        .bg(with_alpha(th.peach, if th.dark { 0.14 } else { 0.11 }))
                        .border_1()
                        .border_color(with_alpha(th.peach, if th.dark { 0.30 } else { 0.25 }))
                        .flex()
                        .flex_col()
                        .items_end()
                        .gap(px(2.0))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(4.0))
                                .child(icon(Icon::Streak, 14.0, true, th.peach_ink))
                                .child(
                                    div()
                                        .text_size(gpui::rems(13.0 / 16.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(th.peach_ink)
                                        .whitespace_nowrap()
                                        .child(format!("{}-day streak", data.streak_current)),
                                ),
                        )
                        .child(
                            div()
                                .text_size(gpui::rems(10.5 / 16.0))
                                .text_color(th.muted)
                                .whitespace_nowrap()
                                .child(if is_record {
                                    "Personal best!".to_owned()
                                } else {
                                    format!("Best: {}d", data.streak_longest)
                                }),
                        ),
                )
            }),
    );

    shell = shell.child(body);

    // 3. Footer actions
    let can_remove = data.is_past_session && !data.session_ids.is_empty();
    let remove_info = can_remove.then(|| crate::app::RemoveSessionConfirm {
        session_ids: data.session_ids.clone(),
        book_title: data.book_title.clone(),
        lang: data.lang,
        date_label: date_line,
        duration_secs: eff_secs,
        chars: eff_chars,
        segment_count: data.segment_count.max(1),
        from_summary: true,
    });
    shell = shell.child(
        div()
            .flex_none()
            .px(px(22.0))
            .py(px(14.0))
            .border_t_1()
            .border_color(th.hairline)
            .rounded_b(px(15.0))
            .bg(th.mantle)
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_x(th.sz(10.0))
            .gap_y(th.sz(8.0))
            .child(if let Some(info) = remove_info {
                button(
                    "session-summary-remove",
                    "Remove…",
                    Some(Icon::Delete),
                    ButtonVariant::Ghost,
                    false,
                    th,
                )
                .text_color(th.red_ink)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.request_remove_sessions(info.clone(), cx);
                }))
                .into_any_element()
            } else {
                let merge_gap_mins = rs::with(|st| {
                    st.settings
                        .session_merge_gap_mins
                        .min(hanstat_stats::stats::MAX_SESSION_MERGE_GAP_MINS)
                });
                let footer_note = if data.is_past_session {
                    if merge_gap_mins > 0 {
                        format!("Merged sessions < {merge_gap_mins} min apart")
                    } else {
                        "Past reading session".to_owned()
                    }
                } else {
                    "Sessions > 5 min · toggle in Settings".to_owned()
                };
                div()
                    .flex_1()
                    .min_w(th.sz(140.0))
                    .max_w_full()
                    .text_size(gpui::rems(11.5 / 16.0))
                    .text_color(th.muted)
                    .child(footer_note)
                    .into_any_element()
            })
            .child(
                div()
                    .ml_auto()
                    .max_w_full()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_end()
                    .gap(th.sz(8.0))
                    .child({
                        let (id, lang) = (data.book_id.clone(), data.lang);
                        button(
                            "session-summary-words",
                            "Words from this book",
                            Some(Icon::Learned),
                            ButtonVariant::Ghost,
                            false,
                            th,
                        )
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.close_active_modal(Some(window), cx);
                                crate::views::progress::vocabulary::book(
                                    this, lang, "Transfer", &id, cx,
                                );
                            },
                        ))
                    })
                    .when(data.can_resume_reader, |row| {
                        row.child(
                            button(
                                "session-summary-resume",
                                "Resume reading",
                                Some(Icon::Play),
                                ButtonVariant::Secondary,
                                false,
                                th,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.resume_reader_tracking_from_summary(cx);
                            })),
                        )
                    })
                    .child(
                        button(
                            "session-summary-done",
                            "Done",
                            None,
                            ButtonVariant::Primary,
                            false,
                            th,
                        )
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.close_active_modal(Some(window), cx);
                        })),
                    ),
            ),
    );

    shell
}

/// Compact "Reading sessions" card shown in Book Overview, listing merged sessions
/// (< 15 min apart) with click-to-inspect into the Reading Session Summary modal.
pub fn render_book_sessions_card(
    app: &YeduApp,
    book_id: &str,
    book_title: &str,
    book_lang: Lang,
    book_total_chars: u64,
    th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> Option<Div> {
    let merged = rs::merged_book_sessions(book_id);
    if merged.is_empty() {
        return None;
    }
    let (goal_listening, speed_audio) =
        rs::with(|st| (st.settings.goal_listening, st.settings.speed_audio));
    let total_sessions = merged.len();
    let total_secs: f64 = merged
        .iter()
        .map(|s| session_effective_secs(&s.totals, goal_listening))
        .sum();
    let (_, pace_unit) = unit_labels(book_lang);
    let u_short = unit_short(book_lang);

    let visible_limit = if app.book_sessions_expanded {
        merged.len()
    } else {
        5.min(merged.len())
    };
    let hover_bg = with_alpha(th.surface0, if th.dark { 0.55 } else { 0.70 });

    let mut list = div().flex().flex_col().gap(px(4.0));
    for (idx, sess) in merged.iter().take(visible_limit).enumerate() {
        let sess_copy: MergedBookSession = sess.clone();
        let bid = book_id.to_owned();
        let btitle = book_title.to_owned();
        let eff_secs = session_effective_secs(&sess.totals, goal_listening);
        let eff_chars = session_effective_chars(&sess.totals, goal_listening);
        let spd = session_speed_cpm(&sess.totals, speed_audio);
        let pct_gain = match (sess.start_progress, sess.end_progress) {
            (Some(sp), Some(ep)) if ep > sp + 0.0005 => Some((ep - sp) * 100.0),
            _ if book_total_chars > 0 && eff_chars > 0 => {
                Some(((eff_chars as f64 / book_total_chars as f64) * 100.0).min(100.0) as f32)
            }
            _ => None,
        };
        let date_str = format_session_date_label(sess.start_secs, sess.end_secs);
        let remove_info =
            (!sess.session_ids.is_empty()).then(|| crate::app::RemoveSessionConfirm {
                session_ids: sess.session_ids.clone(),
                book_title: book_title.to_owned(),
                lang: book_lang,
                date_label: date_str.clone(),
                duration_secs: eff_secs,
                chars: eff_chars,
                segment_count: sess.segment_count.max(1),
                from_summary: false,
            });

        let mut meta_parts = Vec::new();
        if eff_chars > 0 {
            meta_parts.push(format!("{} {u_short}", fmt_int(eff_chars)));
        }
        if let Some(s) = spd {
            meta_parts.push(format!("{} {pace_unit}", fmt_int(s.round() as u64)));
        }
        if let Some(g) = pct_gain.filter(|&v| v >= 0.1) {
            meta_parts.push(format!("+{g:.1}%"));
        }

        let red_hover = with_alpha(th.red, if th.dark { 0.16 } else { 0.12 });
        list = list.child(
            div()
                .id(("book-session-row", idx))
                .w_full()
                .px(px(12.0))
                .py(px(9.0))
                .rounded(px(9.0))
                .cursor(CursorStyle::PointingHand)
                .hover(move |s| s.bg(hover_bg))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.open_past_session_summary(
                        bid.clone(),
                        btitle.clone(),
                        book_lang,
                        book_total_chars,
                        sess_copy.clone(),
                        cx,
                    );
                }))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .min_w(px(0.0))
                        .child(icon(Icon::Duration, 13.0, false, th.mauve_ink))
                        .child(
                            div()
                                .text_size(gpui::rems(13.0 / 16.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(th.text)
                                .truncate()
                                .child(date_str),
                        )
                        .when(sess.segment_count > 1, |row| {
                            row.child(pill_badge(
                                format!("{} merged", sess.segment_count),
                                th.blue,
                                th.blue_ink,
                                th.dark,
                            ))
                        }),
                )
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap(px(12.0))
                        .when(!meta_parts.is_empty(), |row| {
                            row.child(
                                div()
                                    .text_size(gpui::rems(12.0 / 16.0))
                                    .text_color(th.muted)
                                    .whitespace_nowrap()
                                    .child(meta_parts.join(" · ")),
                            )
                        })
                        .child(
                            div()
                                .min_w(px(58.0))
                                .text_right()
                                .text_size(gpui::rems(13.0 / 16.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(th.mauve_ink)
                                .whitespace_nowrap()
                                .child(fmt_duration(eff_secs)),
                        )
                        .when_some(remove_info, |row, info| {
                            row.child(
                                div()
                                    .id(("book-session-remove", idx))
                                    .w(px(26.0))
                                    .h(px(26.0))
                                    .rounded(px(7.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor(CursorStyle::PointingHand)
                                    .hover(move |s| s.bg(red_hover))
                                    .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation();
                                    })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.request_remove_sessions(info.clone(), cx);
                                    }))
                                    .child(icon(Icon::Delete, 13.0, false, th.muted)),
                            )
                        })
                        .child(icon(Icon::Next, 13.0, false, th.muted)),
                ),
        );
    }

    let mut agg_totals = hanstat_stats::stats::SessionTotals::default();
    for s in &merged {
        agg_totals.add(&s.totals);
    }
    let avg_pace = session_speed_cpm(&agg_totals, speed_audio);
    let mut summary_parts = vec![
        format!(
            "{total_sessions} {}",
            if total_sessions == 1 {
                "session"
            } else {
                "sessions"
            }
        ),
        format!("{} total", fmt_duration(total_secs)),
    ];
    if let Some(spd) = avg_pace {
        summary_parts.push(format!("avg {} {pace_unit}", fmt_int(spd.round() as u64)));
    }
    let summary_str = summary_parts.join(" · ");

    Some(
        card(th)
            .p(px(18.0))
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.0))
                            .child(kicker("READING SESSIONS", th.subtext1))
                            .child(
                                div()
                                    .text_size(gpui::rems(12.0 / 16.0))
                                    .text_color(th.muted)
                                    .child(SharedString::from(summary_str)),
                            ),
                    )
                    .when(total_sessions > 5, |row| {
                        let expanded = app.book_sessions_expanded;
                        row.child(
                            button(
                                "book-sessions-toggle-all",
                                if expanded {
                                    "Show recent".to_owned()
                                } else {
                                    format!("View all ({total_sessions})")
                                },
                                Some(if expanded {
                                    Icon::Collapse
                                } else {
                                    Icon::Expand
                                }),
                                ButtonVariant::Ghost,
                                false,
                                th,
                            )
                            .h(th.sz(26.0))
                            .px(px(8.0))
                            .text_size(gpui::rems(11.5 / 16.0))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.book_sessions_expanded = !this.book_sessions_expanded;
                                cx.notify();
                            })),
                        )
                    }),
            )
            .child(list),
    )
}

/// Confirmation modal before permanently removing one or more past reading sessions.
pub fn render_remove_session_confirm_modal(
    app: &YeduApp,
    th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> Div {
    let Some(info) = app.remove_session_confirm.clone() else {
        return div();
    };
    let count = info.segment_count.max(info.session_ids.len() as u32).max(1);
    let heading = if count > 1 {
        format!("Remove {count} reading sessions?")
    } else {
        "Remove reading session?".to_owned()
    };
    let confirm_label = if count > 1 {
        format!("Remove {count} sessions")
    } else {
        "Remove".to_owned()
    };
    let (unit_lbl, _) = unit_labels(info.lang);
    let unit_plural = info.lang.spec().count_unit.plural();
    let chars_str = if info.chars > 0 {
        format!("{} {unit_plural}", fmt_int(info.chars))
    } else {
        format!("0 {unit_plural}")
    };
    let dur_str = fmt_duration(info.duration_secs.max(0.0));

    let fact_row = |label: &'static str, val: String, is_zh_title: bool| {
        div()
            .w_full()
            .flex()
            .items_baseline()
            .justify_between()
            .gap(px(12.0))
            .child(
                div()
                    .text_size(th.sz(12.0))
                    .text_color(th.muted)
                    .flex_none()
                    .child(label),
            )
            .child(
                div()
                    .min_w(px(0.0))
                    .text_right()
                    .text_size(th.sz(13.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(th.text)
                    .truncate()
                    .when_some(
                        (is_zh_title && info.lang.is_zh())
                            .then(|| app.chinese_ui_font_family())
                            .flatten(),
                        |d, f| d.font_family(f),
                    )
                    .child(val),
            )
    };

    let summary_box = div()
        .w_full()
        .p(px(12.0))
        .rounded(px(10.0))
        .bg(th.mantle)
        .border_1()
        .border_color(th.hairline)
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(fact_row("Book", info.book_title.clone(), true))
        .child(fact_row("Date", info.date_label.clone(), false))
        .child(fact_row("Duration", dur_str, false))
        .child(fact_row(unit_lbl, chars_str, false));

    let kept_note = if count > 1 {
        "This can’t be undone. Only these reading sessions are removed — the book, reading position, read mark, notes, saved words, known words and flashcards are kept."
    } else {
        "This can’t be undone. Only this reading session is removed — the book, reading position, read mark, notes, saved words, known words and flashcards are kept."
    };

    let sync_note = app.is_sync_active().then_some(if count > 1 {
        "These sessions will also be removed on synced devices."
    } else {
        "This session will also be removed on synced devices."
    });

    let mut content = div()
        .p(px(20.0))
        .flex()
        .flex_col()
        .gap(px(12.0))
        .child(summary_box);

    if count > 1 {
        let merge_gap_mins = rs::with(|st| {
            st.settings
                .session_merge_gap_mins
                .min(hanstat_stats::stats::MAX_SESSION_MERGE_GAP_MINS)
        });
        let merge_note = if merge_gap_mins > 0 {
            let unit = if merge_gap_mins == 1 {
                "minute"
            } else {
                "minutes"
            };
            format!(
                "This row combines {count} sessions less than {merge_gap_mins} {unit} apart. All {count} sessions will be removed. To remove a single session, open it in Progress."
            )
        } else {
            format!(
                "This row combines {count} sessions. All {count} sessions will be removed. To remove a single session, open it in Progress."
            )
        };
        content = content.child(
            div()
                .p(px(10.0))
                .rounded(px(8.0))
                .bg(with_alpha(th.blue, if th.dark { 0.14 } else { 0.10 }))
                .border_1()
                .border_color(with_alpha(th.blue, if th.dark { 0.30 } else { 0.25 }))
                .text_size(th.sz(12.0))
                .line_height(th.sz(18.0))
                .text_color(th.subtext1)
                .child(merge_note),
        );
    }

    content = content.child(
        div()
            .text_size(th.sz(12.5))
            .line_height(th.sz(19.0))
            .text_color(th.subtext1)
            .child(kept_note),
    );

    if let Some(sn) = sync_note {
        content = content.child(div().text_size(th.sz(12.0)).text_color(th.muted).child(sn));
    }

    let footer = div()
        .flex()
        .flex_wrap()
        .justify_end()
        .gap(px(8.0))
        .child(
            button(
                "remove-sess-cancel",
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
                "remove-sess-confirm",
                confirm_label,
                Some(Icon::Delete),
                ButtonVariant::Danger,
                false,
                th,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.confirm_remove_sessions(cx);
            })),
        );

    let close_btn = icon_button("remove-sess-x", Icon::Close, false, None, th)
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
        content.into_any_element(),
        Some(footer.into_any_element()),
        th,
    )
}

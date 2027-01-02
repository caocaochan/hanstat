//! The Stats tab: reading activity.

use super::*;
use hanstat_reading_core::lang::CountUnit;

pub(super) fn month_start_day(y: i64, m: i64) -> i32 {
    let (y, m) = (y + (m - 1).div_euclid(12), (m - 1).rem_euclid(12) + 1);
    rs::days_from_civil(y, m, 1) as i32
}

fn format_span_label(start: i32, end_inclusive: i32) -> String {
    let (sy, sm, sd) = rs::civil(start as i64);
    let (ey, em, ed) = rs::civil(end_inclusive as i64);
    if start == end_inclusive {
        format!("{sd} {} {sy}", MONTHS_FULL[(sm - 1).clamp(0, 11) as usize])
    } else if sy == ey && sm == em {
        format!(
            "{sd}–{ed} {} {sy}",
            MONTHS_SHORT[(sm - 1).clamp(0, 11) as usize]
        )
    } else if sy == ey {
        format!(
            "{sd} {} – {ed} {} {sy}",
            MONTHS_SHORT[(sm - 1).clamp(0, 11) as usize],
            MONTHS_SHORT[(em - 1).clamp(0, 11) as usize]
        )
    } else {
        format!(
            "{sd} {} {sy} – {ed} {} {ey}",
            MONTHS_SHORT[(sm - 1).clamp(0, 11) as usize],
            MONTHS_SHORT[(em - 1).clamp(0, 11) as usize]
        )
    }
}

pub(super) fn period_bounds(
    unit: ReadingUnit,
    anchor: i32,
    week_start: u8,
    custom: Option<(i32, i32)>,
) -> Option<(i32, i32, String)> {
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
            let ws = (week_start % 7) as i32;
            let off = (rs::weekday(anchor) as i32 - ws).rem_euclid(7);
            let s = anchor - off;
            Some((s, s + 7, format_span_label(s, s + 6)))
        }
        ReadingUnit::Day => Some((
            anchor,
            anchor + 1,
            format!("{d} {} {y}", MONTHS_FULL[(m - 1).clamp(0, 11) as usize]),
        )),
        ReadingUnit::Custom => {
            let (from, to) = custom.unwrap_or_else(|| {
                let ws = (week_start % 7) as i32;
                let off = (rs::weekday(anchor) as i32 - ws).rem_euclid(7);
                let s = anchor - off;
                (s, s + 6)
            });
            let (a, b) = if from <= to { (from, to) } else { (to, from) };
            Some((a, b + 1, format_span_label(a, b)))
        }
    }
}

pub(in crate::views) fn reading_activity(app: &YeduApp) -> std::sync::Arc<Activity> {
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
                app.store
                    .books
                    .iter()
                    .filter(|b| b.lang == lang)
                    .filter_map(|b| Some((b, st.started_day(&b.id)?))),
            )
        }));
        *c.borrow_mut() = Some((key, std::sync::Arc::clone(&built)));
        built
    })
}

pub(super) fn render_reading_activity_stats(
    app: &YeduApp,
    books: &[BookRow],
    th: &YeduTheme,
    window: &mut Window,
    cx: &mut Context<YeduApp>,
) -> Div {
    let counted_in = app.library_lang.spec().count_unit;
    let activity = reading_activity(app);
    let summary = &activity.summary;
    let tracker_settings = &activity.settings;
    let week_start = tracker_settings.week_start_day.min(6);

    let anchor = app.reading_anchor_day.unwrap_or(summary.today);
    let unit = app.reading_unit;
    let measure = app.reading_measure;
    let custom_pair = app
        .reading_custom_from
        .zip(app.reading_custom_to)
        .map(|(a, b)| if a <= b { (a, b) } else { (b, a) });
    let bounds = period_bounds(unit, anchor, week_start, custom_pair);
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
    let mut measured = rs::Day::default();
    for (day, d) in &activity.timed_days {
        if bounds
            .as_ref()
            .is_none_or(|(s, e, _)| (*s..*e).contains(day))
        {
            measured.add(d);
        }
    }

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
            read_secs: measured.audio_secs,
            read_chars: measured.audio_chars,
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
                counted_in.plural_short()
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
                        ReadingMeasure::Chars => {
                            format!("{} {}", fmt_int(val as u64), counted_in.plural_short())
                        }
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
                        ReadingMeasure::Chars => {
                            format!("{} {}", fmt_int(val as u64), counted_in.plural_short())
                        }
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
            let ws = (week_start % 7) as usize;
            (s..e)
                .enumerate()
                .map(|(i, dn)| {
                    let (y, m, day_of_m) = rs::civil(dn as i64);
                    let d = summary.days.get(&dn).copied().unwrap_or_default();
                    let val = bar_val(&d);
                    let detail = match measure {
                        ReadingMeasure::Time => fmt_duration((val as f64) * 60.0),
                        ReadingMeasure::Chars => {
                            format!("{} {}", fmt_int(val as u64), counted_in.plural_short())
                        }
                    };
                    let wd_name = wd[(ws + i) % 7];
                    BarItem {
                        label: SharedString::from(wd_name),
                        value: val,
                        color: if dn == summary.today {
                            th.mauve
                        } else {
                            th.blue
                        },
                        tooltip_title: Some(format!(
                            "{wd_name}, {} {day_of_m}, {y}",
                            MONTHS_SHORT[(m - 1).clamp(0, 11) as usize]
                        )),
                        tooltip_detail: Some(detail),
                        book_id: None,
                        drill_day: Some((ReadingUnit::Day, dn)),
                    }
                })
                .collect()
        }
        ReadingUnit::Custom => {
            let (s, e, _) = bounds.clone().unwrap();
            let span_days = (e - s).max(1);
            let wd = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
            if span_days <= 31 {
                (s..e)
                    .enumerate()
                    .map(|(i, dn)| {
                        let (y, m, day_of_m) = rs::civil(dn as i64);
                        let d = summary.days.get(&dn).copied().unwrap_or_default();
                        let val = bar_val(&d);
                        let detail = match measure {
                            ReadingMeasure::Time => fmt_duration((val as f64) * 60.0),
                            ReadingMeasure::Chars => {
                                format!("{} {}", fmt_int(val as u64), counted_in.plural_short())
                            }
                        };
                        let wd_name = wd[rs::weekday(dn) as usize];
                        let lbl = if span_days <= 7 {
                            format!("{wd_name} {day_of_m}")
                        } else if span_days <= 14
                            || i == 0
                            || i + 1 == span_days as usize
                            || i % 5 == 0
                        {
                            format!("{day_of_m} {}", MONTHS_SHORT[(m - 1).clamp(0, 11) as usize])
                        } else {
                            String::new()
                        };
                        BarItem {
                            label: SharedString::from(lbl),
                            value: val,
                            color: if dn == summary.today {
                                th.mauve
                            } else {
                                th.blue
                            },
                            tooltip_title: Some(format!(
                                "{wd_name}, {} {day_of_m}, {y}",
                                MONTHS_SHORT[(m - 1).clamp(0, 11) as usize]
                            )),
                            tooltip_detail: Some(detail),
                            book_id: None,
                            drill_day: Some((ReadingUnit::Day, dn)),
                        }
                    })
                    .collect()
            } else if span_days <= 190 {
                let mut out = Vec::new();
                let mut cur = s;
                let ws = (week_start % 7) as i32;
                while cur < e {
                    let off = (rs::weekday(cur) as i32 - ws).rem_euclid(7);
                    let w_end = (cur - off + 7).min(e);
                    let mut sum = rs::Day::default();
                    for (_, d) in summary.days.range(cur..w_end) {
                        sum.add(d);
                    }
                    let val = bar_val(&sum);
                    let detail = match measure {
                        ReadingMeasure::Time => fmt_duration((val as f64) * 60.0),
                        ReadingMeasure::Chars => {
                            format!("{} {}", fmt_int(val as u64), counted_in.plural_short())
                        }
                    };
                    let (_, sm, sd) = rs::civil(cur as i64);
                    out.push(BarItem {
                        label: SharedString::from(format!(
                            "{sd} {}",
                            MONTHS_SHORT[(sm - 1).clamp(0, 11) as usize]
                        )),
                        value: val,
                        color: th.mauve,
                        tooltip_title: Some(format_span_label(cur, w_end - 1)),
                        tooltip_detail: Some(detail),
                        book_id: None,
                        drill_day: Some((ReadingUnit::Week, cur)),
                    });
                    cur = w_end;
                }
                out
            } else {
                let mut out = Vec::new();
                let mut cur = s;
                while cur < e {
                    let (cy, cm, _) = rs::civil(cur as i64);
                    let m_end = month_start_day(cy, cm as i64 + 1).min(e);
                    let mut sum = rs::Day::default();
                    for (_, d) in summary.days.range(cur..m_end) {
                        sum.add(d);
                    }
                    let val = bar_val(&sum);
                    let detail = match measure {
                        ReadingMeasure::Time => fmt_duration((val as f64) * 60.0),
                        ReadingMeasure::Chars => {
                            format!("{} {}", fmt_int(val as u64), counted_in.plural_short())
                        }
                    };
                    out.push(BarItem {
                        label: SharedString::from(format!(
                            "{} {}",
                            MONTHS_SHORT[(cm - 1).clamp(0, 11) as usize],
                            cy % 100
                        )),
                        value: val,
                        color: th.mauve,
                        tooltip_title: Some(format!(
                            "{} {cy}",
                            MONTHS_FULL[(cm - 1).clamp(0, 11) as usize]
                        )),
                        tooltip_detail: Some(detail),
                        book_id: None,
                        drill_day: Some((ReadingUnit::Month, cur)),
                    });
                    cur = m_end;
                }
                out
            }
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
                        counted_in.plural_short()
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
                        counted_in.plural_short()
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
                        ReadingMeasure::Chars => {
                            format!("{} {}", fmt_int(val as u64), counted_in.plural_short())
                        }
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
                        )
                        .child(
                            segmented_item("ru-custom", "Custom", unit == ReadingUnit::Custom, th)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    let today = this.store.summary.today;
                                    let ws =
                                        rs::with(|st| st.settings.week_start_day.min(6)) as i32;
                                    let def_from =
                                        today - (rs::weekday(today) as i32 - ws).rem_euclid(7);
                                    let from = this.reading_custom_from.unwrap_or(def_from);
                                    let to = this.reading_custom_to.unwrap_or(today).max(from);
                                    this.reading_custom_from = Some(from);
                                    this.reading_custom_to = Some(to);
                                    this.reading_custom_error = None;
                                    let fs = rs::date(from);
                                    let ts = rs::date(to);
                                    this.reading_custom_from_input.update(cx, |i, cx| {
                                        i.set_value(fs);
                                        cx.notify();
                                    });
                                    this.reading_custom_to_input.update(cx, |i, cx| {
                                        i.set_value(ts);
                                        cx.notify();
                                    });
                                    this.reading_unit = ReadingUnit::Custom;
                                    cx.notify();
                                })),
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
                                    Some(Icon::Previous),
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
                                    Some(Icon::Next),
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
                            .when(
                                (unit != ReadingUnit::Custom && anchor != summary.today)
                                    || (unit == ReadingUnit::Custom
                                        && custom_pair.is_some_and(|(_, b)| b != summary.today)),
                                |row| {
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
                                        .on_click(
                                            cx.listener(|this, _, _, cx| {
                                                if this.reading_unit == ReadingUnit::Custom {
                                                    let today = this.store.summary.today;
                                                    let from = this
                                                        .reading_custom_from
                                                        .unwrap_or(today - 6);
                                                    let to = this
                                                        .reading_custom_to
                                                        .unwrap_or(today)
                                                        .max(from);
                                                    let span = (to - from).max(0);
                                                    let nf = today - span;
                                                    this.reading_custom_from = Some(nf);
                                                    this.reading_custom_to = Some(today);
                                                    this.reading_custom_error = None;
                                                    let fs = rs::date(nf);
                                                    let ts = rs::date(today);
                                                    this.reading_custom_from_input.update(
                                                        cx,
                                                        |i, cx| {
                                                            i.set_value(fs);
                                                            cx.notify();
                                                        },
                                                    );
                                                    this.reading_custom_to_input.update(
                                                        cx,
                                                        |i, cx| {
                                                            i.set_value(ts);
                                                            cx.notify();
                                                        },
                                                    );
                                                } else {
                                                    this.reading_anchor_day = None;
                                                }
                                                cx.notify();
                                            }),
                                        ),
                                    )
                                },
                            ),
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
                        counted_in.plural_title(),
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
            let unit_word = counted_in.plural();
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
    let mut speed_pts: Vec<SpeedTrendPoint> = Vec::new();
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
        let first = speeds[0].0;
        let span = (speeds.last().unwrap().0 - first).max(1) as f32;
        for (day, v) in speeds {
            let (_, m, dom) = rs::civil(day as i64);
            speed_pts.push(SpeedTrendPoint {
                nx: (day - first) as f32 / span,
                cpm: v,
                date_label: format!("{dom} {}", MONTHS_SHORT[(m - 1).clamp(0, 11) as usize]),
            });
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
            match counted_in {
                CountUnit::Syllables => "HANGUL SYLLABLES READ",
                CountUnit::Words => "WORDS READ",
                _ => "CHARACTERS READ",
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
            .map_or_else(|| "no goal now".to_owned(), goal_words);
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
                Some(g) if met(*s) => kpi_row.child(
                    card(th)
                        .flex_1()
                        .min_w(th.sz(165.0))
                        .p(px(16.0))
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .child(kicker("DAILY GOAL", th.muted))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .text_size(gpui::rems(21.0 / 16.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(th.green_ink)
                                .child(icon(Icon::Complete, 18.0, true, th.green_ink))
                                .child("Met"),
                        )
                        .child(
                            div()
                                .text_size(gpui::rems(11.5 / 16.0))
                                .text_color(th.muted)
                                .truncate()
                                .child(goal_words(&g)),
                        ),
                ),
                Some(g) => kpi_row.child(kpi_tile(
                    "DAILY GOAL",
                    "Not met".to_owned(),
                    goal_words(&g),
                    th.muted,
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
                counted_in.plural_short()
            ),
            th.teal_ink,
            th,
        ));
    }

    let custom_picker_row = if unit == ReadingUnit::Custom {
        let from_in = app.reading_custom_from_input.update(cx, |i, cx| {
            i.render_with_theme(th, window, cx).into_any_element()
        });
        let to_in = app.reading_custom_to_input.update(cx, |i, cx| {
            i.render_with_theme(th, window, cx).into_any_element()
        });
        let err_msg = app.reading_custom_error.clone();
        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(10.0))
                        .child(
                            div()
                                .text_size(gpui::rems(12.0 / 16.0))
                                .text_color(th.muted)
                                .child("From"),
                        )
                        .child(div().w(th.sz(130.0)).child(from_in))
                        .child(
                            div()
                                .text_size(gpui::rems(12.0 / 16.0))
                                .text_color(th.muted)
                                .child("To"),
                        )
                        .child(div().w(th.sz(130.0)).child(to_in))
                        .child(
                            button(
                                "rp-custom-apply",
                                "Apply",
                                None,
                                ButtonVariant::Primary,
                                false,
                                th,
                            )
                            .h(th.sz(28.0))
                            .px(th.sz(12.0))
                            .text_size(gpui::rems(12.0 / 16.0))
                            .on_click(cx.listener(|this, _, _, cx| {
                                let raw_a = this
                                    .reading_custom_from_input
                                    .read(cx)
                                    .value
                                    .trim()
                                    .to_owned();
                                let raw_b = this
                                    .reading_custom_to_input
                                    .read(cx)
                                    .value
                                    .trim()
                                    .to_owned();
                                let parse_ymd = |s: &str| -> Result<i32, &'static str> {
                                    let d = s
                                        .parse::<jiff::civil::Date>()
                                        .map_err(|_| "Enter valid YYYY-MM-DD dates.")?;
                                    let day = rs::days_from_civil(
                                        d.year() as i64,
                                        d.month() as i64,
                                        d.day() as i64,
                                    ) as i32;
                                    if d.year() < 1900 || rs::date(day) != s {
                                        return Err("Enter valid YYYY-MM-DD dates.");
                                    }
                                    Ok(day)
                                };
                                match (parse_ymd(&raw_a), parse_ymd(&raw_b)) {
                                    (Ok(a), Ok(b)) if a <= b => {
                                        let today = this.store.summary.today;
                                        let clamped_b = b.min(today);
                                        let clamped_a = a.min(clamped_b);
                                        this.reading_custom_from = Some(clamped_a);
                                        this.reading_custom_to = Some(clamped_b);
                                        this.reading_custom_error = None;
                                    }
                                    (Ok(_), Ok(_)) => {
                                        this.reading_custom_error = Some(
                                            "Start date must be on or before end date.".to_owned(),
                                        );
                                    }
                                    (Err(e), _) | (_, Err(e)) => {
                                        this.reading_custom_error = Some(e.to_owned());
                                    }
                                }
                                cx.notify();
                            })),
                        ),
                )
                .when_some(err_msg, |d, e| {
                    d.child(
                        div()
                            .text_size(gpui::rems(12.0 / 16.0))
                            .text_color(th.red_ink)
                            .child(e),
                    )
                }),
        )
    } else {
        None
    };

    let mut out = div()
        .flex()
        .flex_col()
        .gap(px(18.0))
        .child(period_controls)
        .when_some(custom_picker_row, |d, row| d.child(row))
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
                            ReadingMeasure::Time => "MINUTES".to_owned(),
                            ReadingMeasure::Chars => counted_in.plural().to_uppercase(),
                        }
                    ),
                    th.subtext1,
                ))
                .child(bar_chart_interactive(
                    "read-act",
                    &bars,
                    match measure {
                        ReadingMeasure::Time => BarChartScale::TimeMinutes,
                        ReadingMeasure::Chars => BarChartScale::CompactCount,
                    },
                    216.0,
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
                                format!("{} READ OVER TIME", counted_in.plural().to_uppercase()),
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
            let avg_cpm = speed_pts.iter().map(|p| p.cpm).sum::<f64>() / speed_pts.len() as f64;
            let peak_cpm = speed_pts.iter().map(|p| p.cpm).fold(0.0f64, f64::max);
            let unit_lbl = match counted_in {
                CountUnit::Syllables => "syl/min",
                CountUnit::Words => "wpm",
                _ => "ch/min",
            };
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
                                match counted_in {
                                    CountUnit::Syllables => "READING SPEED TREND (SYLLABLES/MIN)",
                                    CountUnit::Words => "READING SPEED TREND (WORDS/MIN)",
                                    _ => "READING SPEED TREND (CH/MIN)",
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
                        &speed_pts, avg_cpm, unit_lbl, 162.0, th.teal, th,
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
                            counted_in.plural_short(),
                            week_start,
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
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(8.0))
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
                            .child(format!("{} {}", fmt_int(bchars), counted_in.plural_short())),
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
            let in_period = |d: &i32| bounds.as_ref().is_none_or(|(s, e, _)| (*s..*e).contains(d));
            if counted.read_secs < 1.0
                && counted.read_chars == 0
                && !activity.finish_day(id, br).as_ref().is_some_and(in_period)
                && !activity.started.get(id).is_some_and(in_period)
            {
                return None;
            }
            let measured = rs::Day {
                read_chars: day_tot
                    .read_chars
                    .saturating_sub(activity.manual_in(Some(id), &bounds)),
                ..day_tot
            };
            let spd = measured
                .speed_over(tracker_settings.speed_audio, 60.0)
                .filter(|_| !hanstat_stats::stats::is_comic(id));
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
                        .child(counted_in.plural_short().to_uppercase()),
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
                .map(|m| m.start)
                .or_else(|| activity.started.get(id).copied())
                .map(rs::date)
                .or_else(|| br.first_read.map(fmt_short_ts))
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

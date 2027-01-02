//! The More and statistics popovers.

use super::*;

#[allow(clippy::too_many_arguments)]
pub(super) fn render_more_popover(
    app: &YeduApp,
    open: &crate::store::OpenBook,
    ch_label: &str,
    first_para: &str,
    ch_idx: usize,
    is_bookmarked: bool,
    linux_csd: bool,
    rth: &ReaderTheme,
    app_th: &YeduTheme,
    reduce: bool,
    cx: &mut Context<YeduApp>,
) -> impl IntoElement {
    let bm_book_id = open.id.clone();
    let bm_label = ch_label.to_owned();
    let bm_excerpt: String = first_para.chars().take(64).collect();
    let hover = with_alpha(rth.muted(), 0.16);
    let autohide = app.reader_prefs.autohide_bar;

    let item = |id: &'static str,
                label: String,
                ic: Icon,
                shortcut: Option<&'static str>,
                active: bool| {
        let fg = if active { rth.accent() } else { rth.text() };
        div()
            .id(id)
            .w_full()
            .px(px(10.0))
            .py(px(7.0))
            .rounded(px(7.0))
            .cursor(CursorStyle::PointingHand)
            .hover(move |s| s.bg(hover))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .text_size(gpui::rems(12.5 / 16.0))
                    .font_weight(if active {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::NORMAL
                    })
                    .text_color(fg)
                    .child(icon(ic, 14.5, active, fg))
                    .child(label),
            )
            .when_some(shortcut, |d, sc| {
                d.child(
                    div()
                        .text_size(gpui::rems(11.0 / 16.0))
                        .text_color(rth.muted())
                        .child(sc),
                )
            })
    };

    #[cfg(feature = "lastingtales")]
    let lt_row = {
        let lt_book_id = open.id.clone();
        let lt_book_path = open.path.clone();
        let lt_spine = open.current_chapter as u32;
        let linked = app.lt_book_has_active_journey(&lt_book_id);
        let summary = app.lt_book_summary(&lt_book_id);
        let fg = if linked { rth.accent() } else { rth.text() };
        let label = match summary {
            Some(s) => format!("LastingTales ({s})"),
            None => "LastingTales…".to_owned(),
        };
        Some(
            div()
                .id("rmore-lt")
                .w_full()
                .px(px(10.0))
                .py(px(7.0))
                .rounded(px(7.0))
                .cursor(CursorStyle::PointingHand)
                .hover(move |s| s.bg(hover))
                .flex()
                .items_center()
                .gap(px(8.0))
                .text_size(gpui::rems(12.5 / 16.0))
                .font_weight(if linked {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::NORMAL
                })
                .text_color(fg)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.close_reader_overlays();
                    this.lt_open_book(&lt_book_id, &lt_book_path, Some(lt_spine), cx);
                }))
                .child(crate::lastingtales::lt_icon(14.5, fg))
                .child(label),
        )
    };
    #[cfg(not(feature = "lastingtales"))]
    let lt_row: Option<gpui::Stateful<Div>> = None;

    div()
        .id("reader-more-popover")
        .occlude()
        .absolute()
        .top(app_th.sz(52.0))
        .right(reader_popover_right(linux_csd, app_th, 0.0))
        .w(app_th.sz(240.0))
        .p(px(6.0))
        .rounded(px(11.0))
        .bg(rth.bar())
        .border_1()
        .border_color(rth.border())
        .shadow(app_th.popover_shadow())
        .font_family(SharedString::from(FONT_UI))
        .flex()
        .flex_col()
        .gap(px(2.0))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
        .child(
            item(
                "rmore-bookmark",
                if is_bookmarked {
                    "Delete bookmark".to_owned()
                } else {
                    "Bookmark chapter".to_owned()
                },
                Icon::Bookmark,
                Some("B"),
                is_bookmarked,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                let offset = this.current_bookmark_offset();
                let added = this.bookmarks.toggle_bookmark_at(
                    &bm_book_id,
                    ch_idx,
                    offset,
                    bm_label.clone(),
                    bm_excerpt.clone(),
                );
                this.reader_more_open = false;
                this.push_toast(
                    if added {
                        "Bookmarked chapter"
                    } else {
                        "Deleted bookmark"
                    },
                    cx,
                );
                if !added {
                    this.trigger_dropbox_sync_soon(cx);
                }
            })),
        )
        .child(
            item(
                "rmore-focus",
                if autohide {
                    "Exit focus mode".to_owned()
                } else {
                    "Focus mode (auto-hide bar)".to_owned()
                },
                Icon::Focus,
                Some("F"),
                autohide,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.reader_prefs.autohide_bar = !this.reader_prefs.autohide_bar;
                this.reader_bar_hovered = false;
                this.reader_more_open = false;
                this.save_reader_prefs();
                cx.notify();
            })),
        )
        .child(
            item(
                "rmore-guide",
                "Icons & buttons".into(),
                Icon::Help,
                app.guide_f1_available().then_some("F1"),
                false,
            )
            .on_click(cx.listener(|this, _, win, cx| this.open_guide(win, cx))),
        )
        .when_some(lt_row, |d, row| d.child(divider_h(app_th)).child(row))
        .with_animation("more-pop", motion::snappy(reduce), |el, t| el.opacity(t))
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_stats_popover(
    app: &YeduApp,
    open: &crate::store::OpenBook,
    window: &Window,
    linux_csd: bool,
    rth: &ReaderTheme,
    app_th: &YeduTheme,
    reduce: bool,
    cx: &mut Context<YeduApp>,
) -> impl IntoElement {
    let today = app
        .store
        .summary
        .days
        .get(&app.store.summary.today)
        .copied()
        .unwrap_or_default();
    let goal = app.store.summary.goal;
    let target_mins = goal.map(|g| g.minutes).unwrap_or(0);
    let target_chars = goal.map(|g| g.chars).unwrap_or(0);
    let goal_listening = app.store.summary.goal_listening;
    let base_today_secs = if goal_listening {
        today.read_secs + today.listen_secs
    } else {
        today.read_secs
    };
    let live_unflushed_secs = app.reader_timer.unflushed_read_secs()
        + if goal_listening {
            (app.reader_timer.listen_secs - app.reader_timer.flushed_totals.listen_secs).max(0.0)
        } else {
            0.0
        };
    let total_today_secs = base_today_secs + live_unflushed_secs;
    let base_today_chars = if goal_listening {
        today.read_chars.saturating_add(today.listen_chars)
    } else {
        today.read_chars
    };
    let live_unflushed_chars = app
        .reader_timer
        .chars_read
        .saturating_sub(app.reader_timer.flushed_totals.read_chars)
        .saturating_add(if goal_listening {
            app.reader_timer
                .listen_chars
                .saturating_sub(app.reader_timer.flushed_totals.listen_chars)
        } else {
            0
        });
    let total_today_chars = base_today_chars.saturating_add(live_unflushed_chars);
    let mins_frac = if target_mins > 0 {
        (total_today_secs as f32 / (target_mins as f32 * 60.0)).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let chars_frac = if target_chars > 0 {
        (total_today_chars as f32 / target_chars as f32).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let frac = if target_mins > 0 && target_chars > 0 {
        mins_frac.min(chars_frac)
    } else if target_mins > 0 {
        mins_frac
    } else if target_chars > 0 {
        chars_frac
    } else {
        0.0
    };
    let paused = app.reader_timer.paused;
    let idle_paused = app.reader_timer.idle_paused;
    let has_session = app.reader_timer.has_session_data();
    let close_hover = with_alpha(rth.muted(), 0.18);

    let vp = window.viewport_size();
    let vp_w = f32::from(vp.width);
    let vp_h = f32::from(vp.height);
    let pop_w = (330.0 * app_th.ui_scale).min((vp_w - 28.0).max(240.0));
    let pop_max_h = (vp_h - 72.0 * app_th.ui_scale).max(200.0);

    div()
        .id("reader-stats-pop")
        .occlude()
        .absolute()
        .top(app_th.sz(52.0))
        .right(super::bars::reader_popover_right_clamped(
            linux_csd, app_th, 72.0, pop_w, vp_w,
        ))
        .w(px(pop_w))
        .max_w(px((vp_w - 28.0).max(240.0)))
        .max_h(px(pop_max_h))
        .overflow_y_scroll()
        .p(px(16.0))
        .rounded(px(12.0))
        .bg(rth.bar())
        .border_1()
        .border_color(rth.border())
        .shadow(app_th.popover_shadow())
        .flex()
        .flex_col()
        .gap(px(12.0))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(6.0))
                .child(
                    div()
                        .text_size(gpui::rems(11.5 / 16.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rth.muted())
                        .child("READING SESSION"),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .when(has_session, |row| {
                            row.child(
                                button(
                                    "rstat-discard",
                                    "Discard",
                                    Some(Icon::Delete),
                                    ButtonVariant::Ghost,
                                    false,
                                    app_th,
                                )
                                .h(app_th.sz(24.0))
                                .px(app_th.sz(7.0))
                                .text_size(gpui::rems(11.0 / 16.0))
                                .tooltip(tip("Discard this session without saving it", app_th.dark))
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.discard_reading_session(cx);
                                    },
                                )),
                            )
                        })
                        .child(
                            button(
                                "rstat-pause",
                                if paused {
                                    "Start (P)"
                                } else if idle_paused {
                                    "Resume"
                                } else {
                                    "Stop (P)"
                                },
                                Some(if paused || idle_paused {
                                    Icon::Play
                                } else {
                                    Icon::Pause
                                }),
                                ButtonVariant::Secondary,
                                false,
                                app_th,
                            )
                            .h(app_th.sz(24.0))
                            .px(app_th.sz(8.0))
                            .text_size(gpui::rems(11.5 / 16.0))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.toggle_reader_tracking(cx);
                            })),
                        )
                        .child(
                            div()
                                .id("rstat-close-x")
                                .w(app_th.sz(24.0))
                                .h(app_th.sz(24.0))
                                .rounded(px(6.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor(CursorStyle::PointingHand)
                                .hover(move |s| s.bg(close_hover))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.reader_stats_open = false;
                                    cx.notify();
                                }))
                                .child(icon(Icon::Close, 13.0, false, rth.muted())),
                        ),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(16.0))
                .child(progress_ring(
                    frac,
                    (80.0 * app_th.ui_scale).round(),
                    (7.0 * app_th.ui_scale).round(),
                    rth.accent(),
                    with_alpha(rth.muted(), 0.25),
                    div()
                        .text_size(gpui::rems(14.5 / 16.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rth.text())
                        .child(format!("{:.0}%", frac * 100.0)),
                ))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .child(
                            div()
                                .text_size(gpui::rems(13.5 / 16.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rth.text())
                                .child(format!("Today: {}", fmt_duration(total_today_secs))),
                        )
                        .child(
                            div()
                                .text_size(gpui::rems(12.0 / 16.0))
                                .text_color(rth.subtle())
                                .child({
                                    let speed_audio = app.store.summary.speed_audio;
                                    let eff_secs = if goal_listening {
                                        app.reader_timer.active_secs + app.reader_timer.listen_secs
                                    } else {
                                        app.reader_timer.active_secs
                                    };
                                    let eff_chars = if goal_listening {
                                        app.reader_timer.chars_read + app.reader_timer.listen_chars
                                    } else {
                                        app.reader_timer.chars_read
                                    };
                                    let book_lang = app
                                        .store
                                        .open_book
                                        .as_ref()
                                        .map(|b| b.lang)
                                        .unwrap_or(Lang::Zh);
                                    let unit_labels = reader_unit_labels(book_lang);
                                    let mut parts =
                                        vec![format!("Session: {}", fmt_duration(eff_secs))];
                                    if eff_chars > 0 {
                                        parts.push(format!(
                                            "{} {}",
                                            fmt_int(eff_chars),
                                            unit_labels.short
                                        ));
                                    }
                                    if let Some(spd) = app.reader_timer.cpm_for(speed_audio) {
                                        parts.push(format!(
                                            "{} {}",
                                            fmt_int(spd.round() as u64),
                                            unit_labels.speed
                                        ));
                                    }
                                    parts.join(" · ")
                                }),
                        )
                        .child(
                            div()
                                .text_size(gpui::rems(11.5 / 16.0))
                                .text_color(rth.muted())
                                .child(format!(
                                    "Chapter {} of {}",
                                    open.current_chapter + 1,
                                    open.chapters.len()
                                )),
                        ),
                ),
        )
        .child(
            div()
                .pt(px(8.0))
                .border_t_1()
                .border_color(rth.border())
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .id("rstat-open-settings")
                        .cursor(CursorStyle::PointingHand)
                        .text_size(gpui::rems(12.0 / 16.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rth.accent())
                        .hover(|s| s.underline())
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.reader_stats_open = false;
                            this.open_settings(SettingsPage::Reading, cx);
                        }))
                        .child("Reading & timing settings…"),
                )
                .child(
                    div()
                        .id("rstat-open-bottombar")
                        .cursor(CursorStyle::PointingHand)
                        .text_size(gpui::rems(11.5 / 16.0))
                        .text_color(rth.muted())
                        .hover(|s| s.text_color(rth.text()))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.reader_stats_open = false;
                            this.reader_aa_tab = AaTab::Layout;
                            this.reader_aa_open = true;
                            this.sync_numeric_inputs(cx);
                            cx.notify();
                        }))
                        .child("Bottom bar…"),
                ),
        )
        .with_animation("stats-pop", motion::snappy(reduce), |el, t| el.opacity(t))
}

//! The top bar and the footer.

use super::*;

pub(super) fn reader_popover_right(linux_csd: bool, app_th: &YeduTheme, extra_px: f32) -> Pixels {
    let base = if cfg!(windows) {
        148.0 * app_th.ui_scale
    } else if linux_csd {
        138.0 * app_th.ui_scale
    } else {
        14.0
    };
    // Shift left by the width of the trailing Settings gear button to the right of More.
    px(base + (extra_px + 34.0) * app_th.ui_scale)
}

/// Clamp `reader_popover_right` against the viewport width so popovers never
/// extend past the left edge of compact windows or at 150% interface scale.
pub(super) fn reader_popover_right_clamped(
    linux_csd: bool,
    app_th: &YeduTheme,
    extra_px: f32,
    popover_w: f32,
    viewport_w: f32,
) -> Pixels {
    let desired = f32::from(reader_popover_right(linux_csd, app_th, extra_px));
    let max_right = (viewport_w - popover_w - 14.0).max(14.0);
    px(desired.min(max_right))
}

/// A button in a reader's bar.
pub fn bar_button(
    id: &'static str,
    label: Option<&str>,
    ic: Option<Icon>,
    active: bool,
    rth: &ReaderTheme,
    app_th: &YeduTheme,
) -> Stateful<Div> {
    let fg = if active { rth.accent() } else { rth.subtle() };
    let bg = if active {
        with_alpha(rth.accent(), 0.16)
    } else {
        with_alpha(rth.bar(), 0.0)
    };
    let hover = with_alpha(rth.muted(), 0.16);
    let mut b = div()
        .id(id)
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap(app_th.sz(5.0))
        .h(app_th.sz(28.0))
        .px(app_th.sz(8.0))
        .rounded(px(7.0))
        .bg(bg)
        .cursor(CursorStyle::PointingHand)
        .text_size(gpui::rems(12.5 / 16.0))
        .whitespace_nowrap()
        .font_weight(if active {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::MEDIUM
        })
        .text_color(fg)
        .hover(move |s| s.bg(hover))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
    if let Some(i) = ic {
        b = b.child(icon(i, 15.0, active, fg));
    }
    if let Some(l) = label {
        b = b.child(l.to_owned());
    }
    b
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_reader_bar(
    app: &YeduApp,
    title: &str,
    width: Pixels,
    progress_pct: f32,
    is_bookmarked: bool,
    is_fullscreen: bool,
    is_maximized: bool,
    linux_csd: bool,
    win_controls: WindowControls,
    rth: &ReaderTheme,
    app_th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> Div {
    // Buttons lose their labels where those would run into each other.
    let room = width / app_th.sz(1.0);
    let small = room < 760.0 || (room < 1000.0 && app.reader_peek_return.is_some());
    let tiny = room < 700.0;
    let r_btn = |id: &'static str, label: Option<&str>, ic: Option<Icon>, active: bool| {
        bar_button(id, label, ic, active, rth, app_th)
    };

    let left_inset = if cfg!(target_os = "macos") && !is_fullscreen {
        76.0
    } else {
        14.0
    };

    let right_inset = if cfg!(windows) || linux_csd {
        0.0
    } else {
        14.0
    };
    let show_top_pct = !app.bottom_bar.book_percent && !app.reader_prefs.autohide_bar;
    let more_has_dot = is_bookmarked || {
        #[cfg(feature = "lastingtales")]
        {
            app.store
                .open_book
                .as_ref()
                .is_some_and(|b| app.lt_book_has_active_journey(&b.id))
        }
        #[cfg(not(feature = "lastingtales"))]
        {
            false
        }
    };

    div()
        .w_full()
        .h(app_th.sz(44.0))
        .pl(px(left_inset))
        .pr(px(right_inset))
        .bg(rth.bar())
        .border_b_1()
        .border_color(rth.border())
        .flex()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .child(
            div()
                .flex()
                .flex_shrink()
                .items_center()
                .gap(px(10.0))
                .min_w_0()
                .child(
                    r_btn("reader-back", (!tiny).then_some("Back"), Some(Icon::Back), false).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.exit_reader(cx);
                        }),
                    ),
                )
                .child(divider_v(16.0, app_th))
                .child(
                    div()
                        .when_some(
                            app.store
                                .open_book
                                .as_ref()
                                .is_some_and(|b| b.lang.is_zh())
                                .then(|| app.chinese_ui_font_family())
                                .flatten(),
                            |d, f| d.font_family(f),
                        )
                        .min_w_0()
                        .text_size(gpui::rems(14.0 / 16.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rth.text())
                        .truncate()
                        .child(title.to_owned()),
                )
                .when(show_top_pct && !tiny, |d| {
                    d.child(
                        div()
                            .flex_shrink_0()
                            .text_size(gpui::rems(12.0 / 16.0))
                            .text_color(rth.muted())
                            .child(format!("{progress_pct:.0}%")),
                    )
                })
                .when_some(app.store.open_book.as_ref().and_then(|b| then(app, &b.id)), |d, t| {
                    d.child(
                        div()
                            .id("reader-then")
                            .flex_shrink_0()
                            .px(app_th.sz(9.0))
                            .py(app_th.sz(3.0))
                            .rounded_full()
                            .bg(with_alpha(rth.accent(), 0.18))
                            .border_1()
                            .border_color(with_alpha(rth.accent(), 0.40))
                            .cursor(CursorStyle::PointingHand)
                            .text_size(gpui::rems(11.5 / 16.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .whitespace_nowrap()
                            .text_color(rth.accent())
                            .tooltip(tip(
                                "Highlights the words you didn’t know then. Your vocabulary is unchanged.",
                                app_th.dark,
                            ))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.reader_then = None;
                                crate::reader_state::invalidate_word_mark_cache();
                                cx.notify();
                            }))
                            .child(format!("Unknown on {} · Show current", t.day)),
                    )
                })
                .when_some(
                    app.reader_peek_return.filter(|_| app.review.return_to.is_none()),
                    |d, _ret| {
                    let depth = app.reader_back_stack.len().max(1);
                    let back_lbl = if depth > 1 {
                        format!("Back to place ({depth})")
                    } else {
                        "Back to place".to_owned()
                    };
                    // The open search panel has these buttons too.
                    let has_search_hits =
                        !app.reader_search_hits.is_empty() && !(small && app.reader_search_open);
                    d.child(
                        div()
                            .flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .id("reader-peek-return")
                                    .flex()
                                    .flex_shrink_0()
                                    .items_center()
                                    .gap(px(5.0))
                                    .px(app_th.sz(9.0))
                                    .py(app_th.sz(3.0))
                                    .rounded_full()
                                    .bg(with_alpha(rth.accent(), 0.18))
                                    .border_1()
                                    .border_color(with_alpha(rth.accent(), 0.40))
                                    .cursor(CursorStyle::PointingHand)
                                    .text_size(gpui::rems(11.5 / 16.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .whitespace_nowrap()
                                    .text_color(rth.accent())
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.return_from_reader_peek(cx);
                                    }))
                                    .child(icon(Icon::Undo, 12.0, false, rth.accent()))
                                    .tooltip(tip("Back to where you were reading", app_th.dark))
                                    .when(!tiny, |d| d.child(back_lbl)),
                            )
                            .child(
                                div()
                                    .id("reader-peek-read-here")
                                    .flex()
                                    .flex_shrink_0()
                                    .items_center()
                                    .gap(px(4.0))
                                    .px(app_th.sz(8.0))
                                    .py(app_th.sz(3.0))
                                    .rounded_full()
                                    .bg(with_alpha(rth.muted(), 0.12))
                                    .border_1()
                                    .border_color(rth.border())
                                    .cursor(CursorStyle::PointingHand)
                                    .text_size(gpui::rems(11.0 / 16.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .whitespace_nowrap()
                                    .text_color(rth.subtle())
                                    .tooltip(tip(
                                        "Stay at this location and clear the back stack",
                                        app_th.dark,
                                    ))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.accept_reader_peek_here(cx);
                                    }))
                                    .child(icon(Icon::Confirm, 12.0, false, rth.subtle()))
                                    .when(!tiny, |d| d.child("Read here")),
                            )
                            .when(has_search_hits, |row| {
                                row.child(
                                    div()
                                        .id("reader-peek-prev-hit")
                                        .px(px(5.0))
                                        .py(px(3.0))
                                        .rounded(px(5.0))
                                        .cursor(CursorStyle::PointingHand)
                                        .hover(|s| s.bg(with_alpha(rth.muted(), 0.16)))
                                        .tooltip(tip("Previous search match", app_th.dark))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.step_reader_search_hit(-1, cx);
                                        }))
                                        .child(icon(Icon::Collapse, 12.0, false, rth.subtle())),
                                )
                                .child(
                                    div()
                                        .id("reader-peek-next-hit")
                                        .px(px(5.0))
                                        .py(px(3.0))
                                        .rounded(px(5.0))
                                        .cursor(CursorStyle::PointingHand)
                                        .hover(|s| s.bg(with_alpha(rth.muted(), 0.16)))
                                        .tooltip(tip("Next search match", app_th.dark))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.step_reader_search_hit(1, cx);
                                        }))
                                        .child(icon(Icon::Expand, 12.0, false, rth.subtle())),
                                )
                            }),
                    )
                }),
        )
        .child(title_drag(is_maximized))
        .child(
            div()
                .flex()
                .flex_shrink_0()
                .items_center()
                .gap(px(3.0))
                .child(
                    r_btn(
                        "reader-contents-btn",
                        (!small).then_some("Contents"),
                        Some(Icon::Contents),
                        app.reader_contents_open,
                    )
                    .tooltip(tip(
                        "Table of Contents, Bookmarks & Saved Passages (C)",
                        app_th.dark,
                    ))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.toggle_reader_contents(cx);
                    })),
                )
                .child(
                    r_btn(
                        "reader-search-btn",
                        None,
                        Some(Icon::Find),
                        app.reader_search_open,
                    )
                    .tooltip(tip("Search text inside this book (Ctrl+F)", app_th.dark))
                    .on_click(cx.listener(|this, _, win, cx| {
                        this.toggle_reader_search(win, cx);
                    })),
                )
                .child(
                    r_btn(
                        "reader-tts-btn",
                        (!small).then(|| {
                            if app.tts.is_playing() {
                                "Reading…"
                            } else if app.tts.is_paused() {
                                "Paused"
                            } else {
                                "Read aloud"
                            }
                        }),
                        Some(if app.tts.is_playing() {
                            Icon::Pause
                        } else if app.tts.is_paused() {
                            Icon::Play
                        } else {
                            Icon::ReadAloud
                        }),
                        app.tts.is_active() || app.reader_tts_open,
                    )
                    .tooltip(tip(
                        "Read aloud controls, voice switcher, speed & pre-generation (K)",
                        app_th.dark,
                    ))
                    .on_click(cx.listener(|this, _, _, cx| {
                        let next = !this.reader_tts_open;
                        this.close_reader_overlays();
                        this.reader_tts_open = next;
                        cx.notify();
                    })),
                )
                .child({
                    let tracking = !app.reader_timer.paused && !app.reader_timer.idle_paused;
                    r_btn(
                        "reader-track-toggle-btn",
                        None,
                        Some(if tracking { Icon::Pause } else { Icon::Play }),
                        false,
                    )
                    .tooltip(tip(
                        if tracking {
                            "Stop reading tracking (P)"
                        } else if app.reader_timer.idle_paused {
                            "Resume reading tracking (P)"
                        } else {
                            "Start reading tracking (P)"
                        },
                        app_th.dark,
                    ))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.toggle_reader_tracking(cx);
                    }))
                })
                .child(
                    r_btn(
                        "reader-stats-btn",
                        (!small).then_some("Stats"),
                        Some(Icon::Session),
                        app.reader_stats_open,
                    )
                    .tooltip(tip(
                        "Live session time, reading speed & daily goal progress",
                        app_th.dark,
                    ))
                    .on_click(cx.listener(|this, _, _, cx| {
                        let next = !this.reader_stats_open;
                        this.close_reader_overlays();
                        this.reader_stats_open = next;
                        cx.notify();
                    })),
                )
                .child(
                    r_btn("reader-aa-btn", None, Some(Icon::Type), app.reader_aa_open)
                        .tooltip(tip(
                            "Reader layout, typography, themes & bottom bar",
                            app_th.dark,
                        ))
                        .on_click(cx.listener(|this, _, _, cx| {
                            let next = !this.reader_aa_open;
                            this.close_reader_overlays();
                            this.reader_aa_open = next;
                            if next {
                                this.sync_numeric_inputs(cx);
                            }
                            cx.notify();
                        })),
                )
                .child(
                    r_btn(
                        "reader-more-btn",
                        None,
                        Some(Icon::More),
                        app.reader_more_open,
                    )
                    .relative()
                    .tooltip(tip("Bookmark, Focus mode & more", app_th.dark))
                    .on_click(cx.listener(|this, _, _, cx| {
                        let next = !this.reader_more_open;
                        this.close_reader_overlays();
                        this.reader_more_open = next;
                        cx.notify();
                    }))
                    .when(more_has_dot, |btn| {
                        btn.child(
                            div()
                                .absolute()
                                .top(px(4.0))
                                .right(px(4.0))
                                .w(px(5.0))
                                .h(px(5.0))
                                .rounded_full()
                                .bg(rth.accent()),
                        )
                    }),
                )
                .child({
                    let settings_dot = if app.installed_update.is_some() {
                        Some(app_th.green)
                    } else if app.pending_update.is_some() {
                        Some(app_th.blue)
                    } else {
                        None
                    };
                    r_btn(
                        "reader-settings-btn",
                        None,
                        Some(Icon::Settings),
                        app.active_modal == Some(ActiveModal::Settings),
                    )
                    .relative()
                    .tooltip(tip(
                        if let Some((_, tag)) = &app.installed_update {
                            format!(
                                "Settings — Update {} ready to restart (Ctrl+,)",
                                format_update_tag(tag)
                            )
                        } else if let Some(rel) = &app.pending_update {
                            format!(
                                "Settings — Update available ({}) (Ctrl+,)",
                                format_update_tag(&rel.tag)
                            )
                        } else {
                            "Settings — Appearance, Reader, Dictionary, Anki & Read aloud (Ctrl+,)"
                                .to_owned()
                        },
                        app_th.dark,
                    ))
                    .on_click(cx.listener(|this, _, _, cx| {
                        if this.active_modal == Some(ActiveModal::Settings) {
                            this.modal_return = None;
                            this.close_active_modal(None, cx);
                        } else {
                            this.close_reader_overlays();
                            this.modal_return = None;
                            let target = if this.installed_update.is_some()
                                || this.pending_update.is_some()
                            {
                                this.settings_about_tab = AboutTab::Updates;
                                SettingsPage::About
                            } else {
                                this.settings_page
                            };
                            this.open_settings(target, cx);
                        }
                    }))
                    .when_some(settings_dot, |btn, dot| {
                        btn.child(
                            div()
                                .absolute()
                                .top(app_th.sz(4.0))
                                .right(app_th.sz(4.0))
                                .w(app_th.sz(6.0))
                                .h(app_th.sz(6.0))
                                .rounded_full()
                                .bg(dot)
                                .border_1()
                                .border_color(rth.bar()),
                        )
                    })
                })
                .map(|d| {
                    window_buttons(d, is_maximized, linux_csd, win_controls, rth, app_th, cx)
                }),
        )
}

/// The window's own buttons at the end of a bar that stands for its title bar.
pub fn window_buttons(
    bar: Div,
    is_maximized: bool,
    linux_csd: bool,
    win_controls: WindowControls,
    rth: &ReaderTheme,
    app_th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> Div {
    let cap_hover = with_alpha(rth.muted(), 0.16);
    let cap_fg = rth.subtle();
    bar.when(cfg!(windows), |d| {
        d.child(divider_v(16.0, app_th))
            .child(
                div()
                    .id("reader-win-min")
                    .w(app_th.sz(44.0))
                    .h(app_th.sz(44.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor(CursorStyle::PointingHand)
                    .hover(move |s| s.bg(cap_hover))
                    .window_control_area(WindowControlArea::Min)
                    .child(icon(Icon::Minimise, 14.0, false, cap_fg)),
            )
            .child(
                div()
                    .id("reader-win-max")
                    .w(app_th.sz(44.0))
                    .h(app_th.sz(44.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor(CursorStyle::PointingHand)
                    .hover(move |s| s.bg(cap_hover))
                    .window_control_area(WindowControlArea::Max)
                    .child(icon(
                        if is_maximized {
                            Icon::Restore
                        } else {
                            Icon::Maximise
                        },
                        13.0,
                        false,
                        cap_fg,
                    )),
            )
            .child(
                div()
                    .id("reader-win-close")
                    .w(app_th.sz(46.0))
                    .h(app_th.sz(44.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor(CursorStyle::PointingHand)
                    .hover(|s| s.bg(hex(0xc42b1c)))
                    .window_control_area(WindowControlArea::Close)
                    .child(icon(Icon::Close, 14.0, false, cap_fg)),
            )
    })
    .when(linux_csd, |d| {
        d.child(divider_v(16.0, app_th))
            .when(win_controls.minimize, |d| {
                d.child(
                    div()
                        .id("reader-win-min")
                        .w(app_th.sz(40.0))
                        .h(app_th.sz(44.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor(CursorStyle::PointingHand)
                        .hover(move |s| s.bg(cap_hover))
                        .tooltip(tip("Minimize", app_th.dark))
                        .on_click(|_, window, _| window.minimize_window())
                        .child(icon(Icon::Minimise, 14.0, false, cap_fg)),
                )
            })
            .when(win_controls.maximize, |d| {
                d.child(
                    div()
                        .id("reader-win-max")
                        .w(app_th.sz(40.0))
                        .h(app_th.sz(44.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor(CursorStyle::PointingHand)
                        .hover(move |s| s.bg(cap_hover))
                        .tooltip(tip(
                            if is_maximized { "Restore" } else { "Maximize" },
                            app_th.dark,
                        ))
                        .on_click(|_, window, _| window.zoom_window())
                        .child(icon(
                            if is_maximized {
                                Icon::Restore
                            } else {
                                Icon::Maximise
                            },
                            13.0,
                            false,
                            cap_fg,
                        )),
                )
            })
            .child(
                div()
                    .id("reader-win-close")
                    .w(app_th.sz(44.0))
                    .h(app_th.sz(44.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor(CursorStyle::PointingHand)
                    .hover(|s| s.bg(hex(0xc42b1c)))
                    .tooltip(tip("Close", app_th.dark))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.close_window(window, cx);
                    }))
                    .child(icon(Icon::Close, 14.0, false, cap_fg)),
            )
    })
}

/// The empty part of such a bar, which moves the window.
pub fn title_drag(is_maximized: bool) -> Div {
    if cfg!(windows) {
        div()
            .flex_1()
            .min_w(px(20.0))
            .h_full()
            .pt(if is_maximized { px(0.0) } else { px(5.0) })
            .child(
                div()
                    .id("reader-titlebar-drag")
                    .size_full()
                    .window_control_area(WindowControlArea::Drag),
            )
    } else {
        div().flex_1().min_w(px(20.0)).h_full().child(
            div()
                .id("reader-titlebar-drag")
                .size_full()
                .on_mouse_down(MouseButton::Left, |ev, window, _| {
                    if ev.click_count == 2 {
                        window.zoom_window();
                    } else {
                        window.start_window_move();
                    }
                })
                .on_mouse_down(MouseButton::Right, |ev, window, _| {
                    window.show_window_menu(ev.position);
                }),
        )
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_reader_footer(
    app: &YeduApp,
    ch_idx: usize,
    total_chapters: usize,
    page_idx: usize,
    last_visible_page: usize,
    total_pages: usize,
    ch_pct: f64,
    book_pct: f64,
    ch_through_chars: u64,
    ch_total_chars: u64,
    book_through_chars: u64,
    book_total_chars: u64,
    ch_secs_left: f64,
    book_secs_left: f64,
    rth: &ReaderTheme,
    app_th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> Stateful<Div> {
    let bb = app.bottom_bar;

    let goal_listening = app.store.summary.goal_listening;
    let speed_audio = app.store.summary.speed_audio;
    let eff_sess_secs = if goal_listening {
        app.reader_timer.active_secs + app.reader_timer.listen_secs
    } else {
        app.reader_timer.active_secs
    };
    let eff_sess_chars = if goal_listening {
        app.reader_timer.chars_read + app.reader_timer.listen_chars
    } else {
        app.reader_timer.chars_read
    };
    let mut left_parts: Vec<String> = Vec::new();
    if bb.session_time {
        let dur = fmt_duration(eff_sess_secs);
        if app.reader_tts_playing {
            left_parts.push(format!("Listening · {dur}"));
        } else if app.reader_timer.paused {
            left_parts.push(format!("Paused (P) · {dur}"));
        } else if app.reader_timer.idle_paused {
            left_parts.push(format!("Idle · {dur}"));
        } else {
            left_parts.push(dur);
        }
    }
    let book_lang = app
        .store
        .open_book
        .as_ref()
        .map(|b| b.lang)
        .unwrap_or(Lang::Zh);
    let unit_labels = reader_unit_labels(book_lang);
    if bb.session_chars {
        left_parts.push(format!("{} {}", fmt_int(eff_sess_chars), unit_labels.short));
    }
    if bb.session_speed {
        if let Some(spd) = app.reader_timer.cpm_for(speed_audio) {
            left_parts.push(format!(
                "{} {}",
                fmt_int(spd.round() as u64),
                unit_labels.speed
            ));
        } else {
            left_parts.push(format!("— {}", unit_labels.speed));
        }
    }
    let left_text = left_parts.join(" · ");

    let center_text = if bb.page_number {
        let page_str = if last_visible_page > page_idx {
            format!(
                "{}–{} / {}",
                page_idx + 1,
                last_visible_page + 1,
                total_pages
            )
        } else {
            format!("{} / {}", page_idx + 1, total_pages)
        };
        format!(
            "Page {page_str}  ·  Ch. {} / {}",
            ch_idx + 1,
            total_chapters
        )
    } else {
        String::new()
    };

    let mut right_parts: Vec<String> = Vec::new();
    let mut ch_bits = Vec::new();
    if bb.chapter_percent {
        ch_bits.push(format!("{ch_pct:.0}%"));
    }
    if bb.chapter_chars {
        ch_bits.push(format!(
            "{} / {}",
            fmt_int(ch_through_chars),
            fmt_int(ch_total_chars)
        ));
    }
    if bb.chapter_time_left {
        if ch_secs_left < 60.0 {
            ch_bits.push("<1 min left".to_owned());
        } else {
            ch_bits.push(format!("{} left", fmt_duration(ch_secs_left)));
        }
    }
    if !ch_bits.is_empty() {
        right_parts.push(format!("Chapter {}", ch_bits.join(" · ")));
    }

    let mut book_bits = Vec::new();
    if bb.book_percent {
        book_bits.push(format!("{book_pct:.0}%"));
    }
    if bb.book_chars {
        book_bits.push(format!(
            "{} / {}",
            fmt_int(book_through_chars),
            fmt_int(book_total_chars)
        ));
    }
    if bb.book_time_left {
        if book_secs_left < 60.0 {
            book_bits.push("<1 min left".to_owned());
        } else {
            book_bits.push(format!("{} left", fmt_duration(book_secs_left)));
        }
    }
    if !book_bits.is_empty() {
        right_parts.push(format!("Book {}", book_bits.join(" · ")));
    }
    let right_text = right_parts.join("  ·  ");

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
    let goal_frac = if target_mins > 0 && target_chars > 0 {
        mins_frac.min(chars_frac)
    } else if target_mins > 0 {
        mins_frac
    } else if target_chars > 0 {
        chars_frac
    } else {
        0.0
    };
    let has_goal = target_mins > 0 || target_chars > 0;
    let goal_fill = if has_goal && goal_frac >= 1.0 {
        app_th.green
    } else {
        rth.accent()
    };

    let has_text = bb.has_any_text();
    if !has_text && !bb.goal_bar {
        return div().id("reader-footer-empty");
    }

    let mut bar = div()
        .id("reader-footer-bar")
        .w_full()
        .when(has_text, |d| d.h(app_th.sz(32.0)))
        .bg(rth.desk())
        .flex()
        .flex_col()
        .when(has_text, |d| {
            d.cursor(CursorStyle::PointingHand)
                .tooltip(tip(
                    "Click to open live reading session & daily goal stats",
                    app_th.dark,
                ))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(|this, _, _, cx| {
                    let next = !this.reader_stats_open;
                    this.close_reader_overlays();
                    this.reader_stats_open = next;
                    cx.notify();
                }))
        })
        .when(bb.goal_bar, |d| {
            let celebrating = app
                .goal_celebrate_until
                .is_some_and(|u| std::time::Instant::now() < u);
            if celebrating {
                // 5-second Catppuccin rainbow shimmer celebration bar
                let palette = [
                    app_th.red,
                    app_th.peach,
                    app_th.yellow,
                    app_th.green,
                    app_th.teal,
                    app_th.blue,
                    app_th.mauve,
                    app_th.pink,
                ];
                let shift = app.mascot_view.read(cx).state.frame % palette.len();
                let mut bar = div().w_full().h(px(3.5)).flex();
                for i in 0..palette.len() {
                    let c = palette[(i + shift) % palette.len()];
                    bar = bar.child(div().flex_1().h_full().bg(c));
                }
                d.child(bar)
            } else {
                d.child(
                    div()
                        .w_full()
                        .h(px(2.0))
                        .bg(with_alpha(rth.border(), 0.45))
                        .child(div().h_full().w(gpui::relative(goal_frac)).bg(goal_fill)),
                )
            }
        });

    if has_text {
        bar = bar.child(
            div()
                .flex_1()
                .w_full()
                .px(px(22.0))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(16.0))
                .text_size(gpui::rems(11.5 / 16.0))
                .text_color(rth.muted())
                .child(div().flex_1().min_w_0().truncate().child(left_text))
                .child(
                    div()
                        .flex_none()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rth.subtle())
                        .child(center_text),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .justify_end()
                        .child(div().min_w_0().max_w_full().truncate().child(right_text)),
                ),
        );
    }
    bar
}

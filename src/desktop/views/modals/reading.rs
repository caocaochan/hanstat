//! Settings: Reading and Reader.

use super::*;

pub(super) fn render_settings_reading(
    app: &YeduApp,
    th: &YeduTheme,
    window: &Window,
    cx: &mut Context<YeduApp>,
) -> Div {
    let goal_str = match app.store.summary.goal {
        Some(g) if g.minutes > 0 && g.chars > 0 => {
            format!("{} min · {} chars / day", g.minutes, fmt_int(g.chars))
        }
        Some(g) if g.minutes > 0 => format!("{} min / day", g.minutes),
        Some(g) if g.chars > 0 => format!("{} chars / day", fmt_int(g.chars)),
        _ => "Off".to_owned(),
    };
    let (
        auto_start,
        idle_mins,
        day_start_hour,
        goal_listening,
        speed_audio,
        goal_glow,
        goal_sound,
        session_summary_popup,
    ) = rs::with(|st| {
        (
            st.settings.auto_start,
            st.settings.idle_mins,
            st.settings.day_start_hour,
            st.settings.goal_listening,
            st.settings.speed_audio,
            st.settings.goal_glow,
            st.settings.goal_sound,
            st.settings.session_summary_popup,
        )
    });

    div()
        .flex()
        .flex_col()
        .gap(px(16.0))
        .child(
            card(th)
                .flex()
                .flex_col()
                .child(setting_row(
                    "Start counting reading time",
                    "Start timing automatically when a book opens, or wait until you press P",
                    segmented_track(th)
                        .child(
                            segmented_item("set-timer-auto", "When book opens", auto_start, th)
                                .on_click(cx.listener(|_, _, _, cx| {
                                    rs::update_meta(|st| st.settings.auto_start = true);
                                    let _ = rs::save();
                                    crate::sync_backend::touch_sync_settings(&["tracker"]);
                                    cx.notify();
                                })),
                        )
                        .child(
                            segmented_item("set-timer-manual", "Manually (P)", !auto_start, th)
                                .on_click(cx.listener(|_, _, _, cx| {
                                    rs::update_meta(|st| st.settings.auto_start = false);
                                    let _ = rs::save();
                                    crate::sync_backend::touch_sync_settings(&["tracker"]);
                                    cx.notify();
                                })),
                        ),
                    th,
                ))
                .child(setting_row(
                    "Pause timer after idle",
                    "Automatically pause reading time after this many minutes without input",
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            button("set-idle-dec", "−", None, ButtonVariant::Secondary, idle_mins <= 1, th)
                                .w(th.sz(26.0))
                                .h(th.sz(26.0))
                                .px(px(0.0))
                                .when(idle_mins > 1, |b| {
                                    b.on_click(cx.listener(|_, _, _, cx| {
                                        rs::update_meta(|st| {
                                            st.settings.idle_mins =
                                                st.settings.idle_mins.saturating_sub(1).max(1);
                                        });
                                        let _ = rs::save();
                                        crate::sync_backend::touch_sync_settings(&["tracker"]);
                                        cx.notify();
                                    }))
                                }),
                        )
                        .child(
                            div()
                                .min_w(th.sz(54.0))
                                .text_center()
                                .text_size(th.sz(12.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(th.text)
                                .child(format!("{idle_mins} min")),
                        )
                        .child(
                            button("set-idle-inc", "+", None, ButtonVariant::Secondary, idle_mins >= 60, th)
                                .w(th.sz(26.0))
                                .h(th.sz(26.0))
                                .px(px(0.0))
                                .when(idle_mins < 60, |b| {
                                    b.on_click(cx.listener(|_, _, _, cx| {
                                        rs::update_meta(|st| {
                                            st.settings.idle_mins =
                                                (st.settings.idle_mins + 1).min(60);
                                        });
                                        let _ = rs::save();
                                        crate::sync_backend::touch_sync_settings(&["tracker"]);
                                        cx.notify();
                                    }))
                                }),
                        ),
                    th,
                ))
                .child(setting_row(
                    "New day starts at",
                    "Local hour when streaks and daily totals roll over (helpful for late-night reading)",
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            button("set-daystart-dec", "−", None, ButtonVariant::Secondary, false, th)
                                .w(th.sz(26.0))
                                .h(th.sz(26.0))
                                .px(px(0.0))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    rs::update_meta(|st| {
                                        st.settings.day_start_hour =
                                            (st.settings.day_start_hour + 23) % 24;
                                    });
                                    let _ = rs::save();
                                    crate::sync_backend::touch_sync_settings(&["tracker"]);
                                    this.store.refresh_reading_summary();
                                    cx.notify();
                                })),
                        )
                        .child(
                            div()
                                .min_w(th.sz(54.0))
                                .text_center()
                                .text_size(th.sz(12.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(th.text)
                                .child(format!("{day_start_hour:02}:00")),
                        )
                        .child(
                            button("set-daystart-inc", "+", None, ButtonVariant::Secondary, false, th)
                                .w(th.sz(26.0))
                                .h(th.sz(26.0))
                                .px(px(0.0))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    rs::update_meta(|st| {
                                        st.settings.day_start_hour =
                                            (st.settings.day_start_hour + 1) % 24;
                                    });
                                    let _ = rs::save();
                                    crate::sync_backend::touch_sync_settings(&["tracker"]);
                                    this.store.refresh_reading_summary();
                                    cx.notify();
                                })),
                        ),
                    th,
                ))
                .child(setting_row(
                    "Daily reading goal",
                    if goal_listening {
                        "Includes Read aloud listening · edit minutes, characters & listening"
                    } else {
                        "Set a daily minutes target, character target, or both"
                    },
                    button(
                        "set-goal-btn",
                        goal_str,
                        None,
                        ButtonVariant::Secondary,
                        false,
                        th,
                    )
                    .h(th.sz(28.0))
                    .px(px(10.0))
                    .on_click(cx.listener(|this, _, _, cx| this.open_goal_modal(cx))),
                    th,
                ))
                .child(setting_row(
                    "Count listening toward reading speed",
                    "Blend Read aloud pace into your measured 30-day reading speed",
                    toggle_switch("set-speed-audio", speed_audio, th).on_click(cx.listener(
                        |this, _, _, cx| {
                            rs::update_meta(|st| {
                                st.settings.speed_audio = !st.settings.speed_audio;
                            });
                            let _ = rs::save();
                            crate::sync_backend::touch_sync_settings(&["tracker"]);
                            this.store.refresh_reading_summary();
                            cx.notify();
                        },
                    )),
                    th,
                ))
                .child(setting_row(
                    "Goal met celebration",
                    "Show the rainbow glow bar and chime when you reach today's reading goal",
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.0))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(5.0))
                                .child(
                                    div()
                                        .text_size(th.sz(11.5))
                                        .text_color(th.muted)
                                        .child("Glow"),
                                )
                                .child(toggle_switch("set-goal-glow", goal_glow, th).on_click(
                                    cx.listener(|_, _, _, cx| {
                                        rs::update_meta(|st| {
                                            st.settings.goal_glow = !st.settings.goal_glow;
                                        });
                                        let _ = rs::save();
                                        cx.notify();
                                    }),
                                )),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(5.0))
                                .child(
                                    div()
                                        .text_size(th.sz(11.5))
                                        .text_color(th.muted)
                                        .child("Sound"),
                                )
                                .child(toggle_switch("set-goal-sound", goal_sound, th).on_click(
                                    cx.listener(|_, _, _, cx| {
                                        rs::update_meta(|st| {
                                            st.settings.goal_sound = !st.settings.goal_sound;
                                        });
                                        let _ = rs::save();
                                        cx.notify();
                                    }),
                                )),
                        ),
                    th,
                ))
                .child({
                    let goal_voice = rs::with(|st| st.settings.goal_sound_voice.clone());
                    let has_custom = goal_voice.is_some()
                        && hanstat::models::app_dir().join("goal-sound.opus").is_file();
                    let goal_inp = app.goal_sound_text_input.update(cx, |i, cx| {
                        i.render_with_theme(th, window, cx).into_any_element()
                    });
                    div()
                        .px(px(16.0))
                        .py(px(12.0))
                        .border_t_1()
                        .border_color(th.hairline)
                        .flex()
                        .flex_col()
                        .gap(px(8.0))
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
                                        .flex_col()
                                        .gap(px(2.0))
                                        .child(
                                            div()
                                                .text_size(th.sz(13.0))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(th.text)
                                                .child("Custom daily-goal sound"),
                                        )
                                        .child(
                                            div()
                                                .text_size(th.sz(11.5))
                                                .text_color(th.muted)
                                                .child(if has_custom {
                                                    format!(
                                                        "Active custom sound ({})",
                                                        goal_voice.as_deref().unwrap_or("custom")
                                                    )
                                                } else {
                                                    "Import an audio file (.opus/.wav/.mp3/.ogg) or synthesise cheer text with TTS".to_owned()
                                                }),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(6.0))
                                        .child(
                                            button(
                                                "gs-import",
                                                "Import audio…",
                                                Some(Icon::FolderOpen),
                                                ButtonVariant::Secondary,
                                                false,
                                                th,
                                            )
                                            .h(th.sz(26.0))
                                            .px(px(9.0))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.import_custom_goal_sound(cx);
                                            })),
                                        )
                                        .child(
                                            button(
                                                "gs-preview",
                                                "Preview",
                                                Some(Icon::Play),
                                                ButtonVariant::Secondary,
                                                false,
                                                th,
                                            )
                                            .h(th.sz(26.0))
                                            .px(px(9.0))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.preview_goal_sound(cx);
                                            })),
                                        )
                                        .when(has_custom, |row| {
                                            row.child(
                                                button(
                                                    "gs-reset",
                                                    "Reset",
                                                    None,
                                                    ButtonVariant::Ghost,
                                                    false,
                                                    th,
                                                )
                                                .h(th.sz(26.0))
                                                .px(px(8.0))
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.ask_delete_file(
                                                        "goal_sound",
                                                        String::new(),
                                                        String::new(),
                                                        cx,
                                                    );
                                                })),
                                            )
                                        }),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap(px(8.0))
                                .child(div().flex_1().min_w(th.sz(220.0)).child(goal_inp))
                                .child(
                                    button(
                                        "gs-synth",
                                        if app.goal_sound_synth_busy {
                                            "Synthesising…"
                                        } else {
                                            "Synthesise with TTS"
                                        },
                                        Some(Icon::SpeakerHigh),
                                        ButtonVariant::Secondary,
                                        app.goal_sound_synth_busy,
                                        th,
                                    )
                                    .h(th.sz(28.0))
                                    .px(px(10.0))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.synthesize_custom_goal_sound(cx);
                                    })),
                                ),
                        )
                })
                .child(setting_row(
                    "Reading session summary popup",
                    "Show a summary card when you stop tracking or leave the reader after more than 5 minutes",
                    toggle_switch("set-session-summary-popup", session_summary_popup, th).on_click(
                        cx.listener(|_, _, _, cx| {
                            rs::update_meta(|st| {
                                st.settings.session_summary_popup =
                                    !st.settings.session_summary_popup;
                            });
                            let _ = rs::save();
                            crate::sync_backend::touch_sync_settings(&["tracker"]);
                            cx.notify();
                        }),
                    ),
                    th,
                ))
                .children(hanstat_reading_core::lang::Lang::ALL.into_iter().enumerate().map(|(li, lang)| {
                    let sp = app.store.settings.speed(lang);
                    let measured = rs::with(|st| {
                        let today = rs::local_day(rs::now(), st.settings.day_start_hour);
                        st.measured_speed_of(today, lang)
                    });
                    let unit_short = match lang.spec().count_unit {
                        hanstat_reading_core::lang::CountUnit::Syllables => "syl/min",
                        hanstat_reading_core::lang::CountUnit::Words => "wpm",
                        _ => "ch/min",
                    };
                    let subtitle = match measured {
                        Some(m) => format!(
                            "30-day measured: {:.0} {unit_short} · toggle to override manually",
                            m
                        ),
                        None => format!(
                            "No 30-day measured speed yet (default {:.0} {unit_short})",
                            sp.cpm
                        ),
                    };
                    setting_row(
                        format!("{} reading speed", lang.name()),
                        subtitle,
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .when(sp.by_hand, |row| {
                                row.child(
                                    button(("lang-sp-dec", li), "−10", None, ButtonVariant::Secondary, false, th)
                                        .h(th.sz(26.0))
                                        .px(px(8.0))
                                        .tooltip(tip("Decrease by 10 (Shift+click for 50)", th.dark))
                                        .on_click(cx.listener(move |this, ev: &gpui::ClickEvent, _, cx| {
                                            let step = if ev.modifiers().shift { 50.0 } else { 10.0 };
                                            let mut cur = this.store.settings.speed(lang);
                                            cur.cpm = (cur.cpm - step).max(30.0);
                                            this.store.settings.set_speed(lang, cur);
                                            let _ = this.store.settings.save();
                                            crate::sync_backend::touch_sync_settings(&["reading_speeds"]);
                                            this.store.refresh_reading_summary();
                                            cx.notify();
                                        })),
                                )
                                .child(
                                    div()
                                        .text_size(th.sz(12.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(th.text)
                                        .child(format!("{:.0} {unit_short}", sp.cpm)),
                                )
                                .child(
                                    button(("lang-sp-inc", li), "+10", None, ButtonVariant::Secondary, false, th)
                                        .h(th.sz(26.0))
                                        .px(px(8.0))
                                        .tooltip(tip("Increase by 10 (Shift+click for 50)", th.dark))
                                        .on_click(cx.listener(move |this, ev: &gpui::ClickEvent, _, cx| {
                                            let step = if ev.modifiers().shift { 50.0 } else { 10.0 };
                                            let mut cur = this.store.settings.speed(lang);
                                            cur.cpm = (cur.cpm + step).min(1500.0);
                                            this.store.settings.set_speed(lang, cur);
                                            let _ = this.store.settings.save();
                                            crate::sync_backend::touch_sync_settings(&["reading_speeds"]);
                                            this.store.refresh_reading_summary();
                                            cx.notify();
                                        })),
                                )
                            })
                            .child(
                                toggle_switch(("set-lang-sp-hand", li), sp.by_hand, th)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        let mut cur = this.store.settings.speed(lang);
                                        cur.by_hand = !cur.by_hand;
                                        this.store.settings.set_speed(lang, cur);
                                        let _ = this.store.settings.save();
                                        crate::sync_backend::touch_sync_settings(&["reading_speeds"]);
                                        this.store.refresh_reading_summary();
                                        cx.notify();
                                    })),
                            ),
                        th,
                    )
                })),
        )
        .child(
            card(th).flex().flex_col().child(setting_row(
                "Reset all reading statistics",
                if app.is_sync_active() {
                    "Creates a backup copy first, then clears all reading sessions, daily totals, and streaks across synced devices"
                } else {
                    "Creates a backup copy first, then clears all reading sessions, daily totals, and streaks"
                },
                button(
                    "reset-stats-btn",
                    if app.reset_stats_armed {
                        "Click again to confirm reset"
                    } else {
                        "Reset all reading stats…"
                    },
                    None,
                    if app.reset_stats_armed {
                        ButtonVariant::Danger
                    } else {
                        ButtonVariant::Secondary
                    },
                    false,
                    th,
                )
                .h(th.sz(28.0))
                .px(px(10.0))
                .on_click(cx.listener(|this, _, _, cx| {
                    if !this.reset_stats_armed {
                        this.reset_stats_armed = true;
                        cx.notify();
                    } else {
                        this.reset_stats_armed = false;
                        match rs::reset_all() {
                            Ok(_) => {
                                let now = hanstat::android_lan_core::tombstones::now_unix_ms();
                                let _ = hanstat::android_lan_core::tombstones::LocalSyncTombstones::update(
                                    |ts| ts.record_stats_reset(now),
                                );
                                this.store.refresh_reading_summary();
                                this.trigger_dropbox_sync_soon(cx);
                                this.push_toast("Reading statistics reset (backup saved)", cx);
                            }
                            Err(e) => this.push_toast(format!("Reset failed: {e}"), cx),
                        }
                    }
                })),
                th,
            )),
        )
}

pub(super) fn render_settings_reader(
    app: &YeduApp,
    th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> Div {
    let bb = app.bottom_bar;
    type BarItem = (
        &'static str,
        &'static str,
        bool,
        fn(&mut crate::reader_state::BottomBarConfig),
    );
    let bar_items: &[BarItem] = &[
        ("bb-pg", "Page number", bb.page_number, |b| {
            b.page_number = !b.page_number
        }),
        ("bb-gb", "Daily goal bar", bb.goal_bar, |b| {
            b.goal_bar = !b.goal_bar
        }),
        ("bb-st", "Session time", bb.session_time, |b| {
            b.session_time = !b.session_time
        }),
        ("bb-ct", "Chapter time left", bb.chapter_time_left, |b| {
            b.chapter_time_left = !b.chapter_time_left
        }),
        ("bb-sc", "Session characters", bb.session_chars, |b| {
            b.session_chars = !b.session_chars
        }),
        ("bb-bt", "Book time left", bb.book_time_left, |b| {
            b.book_time_left = !b.book_time_left
        }),
        ("bb-sp", "Reading speed (cpm)", bb.session_speed, |b| {
            b.session_speed = !b.session_speed
        }),
        ("bb-cc", "Chapter characters", bb.chapter_chars, |b| {
            b.chapter_chars = !b.chapter_chars
        }),
        ("bb-bc", "Book characters", bb.book_chars, |b| {
            b.book_chars = !b.book_chars
        }),
        ("bb-cp", "Chapter read %", bb.chapter_percent, |b| {
            b.chapter_percent = !b.chapter_percent
        }),
        ("bb-bp", "Book read %", bb.book_percent, |b| {
            b.book_percent = !b.book_percent
        }),
    ];

    let mut bar_grid = div().flex().flex_wrap().gap(px(8.0));
    for &(id, label, on, flip) in bar_items {
        bar_grid = bar_grid.child(
            button(
                id,
                label,
                if on { Some(Icon::Check) } else { None },
                if on {
                    ButtonVariant::Primary
                } else {
                    ButtonVariant::Secondary
                },
                false,
                th,
            )
            .h(th.sz(28.0))
            .px(px(10.0))
            .text_size(th.sz(12.0))
            .on_click(cx.listener(move |this, _, _, cx| {
                flip(&mut this.bottom_bar);
                this.save_reader_prefs();
                cx.notify();
            })),
        );
    }

    div()
        .flex()
        .flex_col()
        .gap(px(16.0))
        .child(
            card(th)
                .flex()
                .flex_col()
                .child(setting_row(
                    "Default page layout",
                    "Horizontal single page, 2-page spread, traditional vertical, or Visual Novel",
                    segmented_track(th)
                        .child(
                            segmented_item(
                                "sr-1",
                                "1 Page",
                                app.reader_layout == ReaderLayoutMode::SinglePage,
                                th,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.set_reader_layout(ReaderLayoutMode::SinglePage, cx);
                            })),
                        )
                        .child(
                            segmented_item(
                                "sr-2",
                                "2 Pages",
                                app.reader_layout == ReaderLayoutMode::TwoPageSpread,
                                th,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.set_reader_layout(ReaderLayoutMode::TwoPageSpread, cx);
                            })),
                        )
                        .child(
                            segmented_item(
                                "sr-scr",
                                "Scroll",
                                app.reader_layout == ReaderLayoutMode::ContinuousScroll,
                                th,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.set_reader_layout(ReaderLayoutMode::ContinuousScroll, cx);
                            })),
                        )
                        .child(
                            segmented_item(
                                "sr-v",
                                "Vertical",
                                app.reader_layout == ReaderLayoutMode::Vertical,
                                th,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.set_reader_layout(ReaderLayoutMode::Vertical, cx);
                            })),
                        )
                        .child(
                            segmented_item(
                                "sr-vn",
                                "VN",
                                app.reader_layout == ReaderLayoutMode::VisualNovel,
                                th,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.set_reader_layout(ReaderLayoutMode::VisualNovel, cx);
                            })),
                        ),
                    th,
                ))
                .child(setting_row(
                    "Mouse wheel turns pages",
                    "Scroll up or down to move back or forward a page",
                    toggle_switch("sr-wheel", app.reader_prefs.mouse_wheel, th).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.reader_prefs.mouse_wheel = !this.reader_prefs.mouse_wheel;
                            this.save_reader_prefs();
                            cx.notify();
                        }),
                    ),
                    th,
                ))
                .child(setting_row(
                    "Click margins to turn pages",
                    "Click left or right of the page column to turn back or forward",
                    toggle_switch("sr-margins", app.reader_prefs.click_margins, th).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.reader_prefs.click_margins = !this.reader_prefs.click_margins;
                            this.save_reader_prefs();
                            cx.notify();
                        }),
                    ),
                    th,
                ))
                .child(setting_row(
                    "Auto-hide Reader top bar (Focus mode)",
                    "Hide the top toolbar while reading and reveal it when moving the pointer to the top edge (F)",
                    toggle_switch("sr-autohide", app.reader_prefs.autohide_bar, th).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.reader_prefs.autohide_bar = !this.reader_prefs.autohide_bar;
                            this.reader_bar_hovered = false;
                            this.save_reader_prefs();
                            cx.notify();
                        }),
                    ),
                    th,
                ))
                .child(
                    div()
                        .px(px(16.0))
                        .pt(px(12.0))
                        .pb(px(4.0))
                        .border_t_1()
                        .border_color(th.hairline)
                        .child(kicker("EAST ASIAN", th.muted)),
                )
                .child(setting_row(
                    "Squeeze adjacent punctuation",
                    "Tighten CJK pairs like 。」 and ，「, or Korean brackets & middle dots",
                    toggle_switch("sr-squeeze", app.reader_prefs.squeeze_punct, th).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.reader_prefs.squeeze_punct = !this.reader_prefs.squeeze_punct;
                            this.reader_pages_cache_key = None;
                            this.save_reader_prefs();
                            cx.notify();
                        }),
                    ),
                    th,
                ))
                .child(setting_row(
                    "Space around Latin letters & digits",
                    "Add subtle breathing room between Chinese/Japanese and Latin text",
                    toggle_switch("sr-latin", app.reader_prefs.latin_gap, th).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.reader_prefs.latin_gap = !this.reader_prefs.latin_gap;
                            this.reader_pages_cache_key = None;
                            this.save_reader_prefs();
                            cx.notify();
                        }),
                    ),
                    th,
                ))
                .child(setting_row(
                    "Korean line breaks",
                    "Auto breaks between words, inside one only when that sets much better",
                    hanstat_reading_core::typeset::KoBreaks::ALL
                        .into_iter()
                        .fold(segmented_track(th), |track, mode| {
                            track.child(
                                segmented_item(
                                    gpui::SharedString::from(format!("sr-kob-{mode:?}")),
                                    mode.title(),
                                    app.reader_prefs.ko_breaks == mode,
                                    th,
                                )
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.reader_prefs.ko_breaks = mode;
                                        this.reader_pages_cache_key = None;
                                        this.save_reader_prefs();
                                        cx.notify();
                                    },
                                )),
                            )
                        }),
                    th,
                ))
                .child(setting_row(
                    "Korean paragraph indent",
                    "First-line 1 em indent for Korean body paragraphs when the book doesn't set one",
                    hanstat_reading_core::typeset::KoIndent::ALL
                        .into_iter()
                        .fold(segmented_track(th), |track, mode| {
                            track.child(
                                segmented_item(
                                    gpui::SharedString::from(format!("sr-koi-{mode:?}")),
                                    mode.title(),
                                    app.reader_prefs.ko_indent == mode,
                                    th,
                                )
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.reader_prefs.ko_indent = mode;
                                        this.reader_pages_cache_key = None;
                                        this.save_reader_prefs();
                                        cx.notify();
                                    },
                                )),
                            )
                        }),
                    th,
                ))
                .child(
                    div()
                        .px(px(16.0))
                        .pt(px(12.0))
                        .pb(px(4.0))
                        .border_t_1()
                        .border_color(th.hairline)
                        .child(kicker("LATIN", th.muted)),
                )
                .child(setting_row(
                    "Latin hyphenation",
                    "Language-aware hyphenation for English, German, French, and Spanish books",
                    hanstat_reading_core::typeset::HyphenationMode::ALL
                        .into_iter()
                        .fold(segmented_track(th), |track, mode| {
                            track.child(
                                segmented_item(
                                    gpui::SharedString::from(format!("sr-lhyph-{mode:?}")),
                                    mode.title(),
                                    app.reader_prefs.latin_hyphenation == mode,
                                    th,
                                )
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.reader_prefs.latin_hyphenation = mode;
                                        this.reader_pages_cache_key = None;
                                        this.save_reader_prefs();
                                        cx.notify();
                                    },
                                )),
                            )
                        }),
                    th,
                ))
                .child(setting_row(
                    "Optical margin alignment",
                    "Hang opening/closing quotes, periods, commas, and hyphens slightly past the margin",
                    toggle_switch("sr-opt-margins", app.reader_prefs.latin_optical_margins, th)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.reader_prefs.latin_optical_margins =
                                !this.reader_prefs.latin_optical_margins;
                            this.reader_pages_cache_key = None;
                            this.save_reader_prefs();
                            cx.notify();
                        })),
                    th,
                ))
                .child(
                    div()
                        .px(px(16.0))
                        .pt(px(12.0))
                        .pb(px(4.0))
                        .border_t_1()
                        .border_color(th.hairline)
                        .child(kicker("TRANSLATION & HIGHLIGHTING", th.muted)),
                )
                .child(setting_block(
                    "Inline translation target",
                    "Target language for local offline reader translations (Auto translates non-English books into English)",
                    div().w_full().flex().flex_wrap().items_center().gap(px(6.0)).children(
                        hanstat::llm::TranslationTarget::ALL
                            .into_iter()
                            .map(|target| {
                                let active = app.reader_prefs.translation_target == target;
                                button(
                                    gpui::SharedString::from(format!("sr-tr-{target:?}")),
                                    target.label(),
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
                                .px(px(10.0))
                                .text_size(th.sz(11.5))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.reader_prefs.translation_target = target;
                                    this.save_reader_prefs();
                                    cx.notify();
                                }))
                            }),
                    ),
                    th,
                ))
                .child(setting_row(
                    crate::reader_state::WORD_FORMS_LABEL,
                    crate::reader_state::WORD_FORMS_HELP,
                    toggle_switch("set-word-forms", app.store.known.match_word_forms, th)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.set_match_word_forms(!this.store.known.match_word_forms, cx);
                        })),
                    th,
                ))
                .child(setting_row(
                    "Word-status underlines",
                    "Subtly underline unknown words or colour-code by Anki status while reading",
                    segmented_track(th)
                        .child(
                            segmented_item(
                                "swh-off",
                                "Off",
                                app.reader_word_highlights == WordHighlightMode::Off,
                                th,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.reader_word_highlights = WordHighlightMode::Off;
                                this.save_reader_prefs();
                                cx.notify();
                            })),
                        )
                        .child(
                            segmented_item(
                                "swh-unk",
                                "Unknown",
                                app.reader_word_highlights == WordHighlightMode::UnknownOnly,
                                th,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.reader_word_highlights = WordHighlightMode::UnknownOnly;
                                this.save_reader_prefs();
                                cx.notify();
                            })),
                        )
                        .child(
                            segmented_item(
                                "swh-anki",
                                "Anki",
                                app.reader_word_highlights == WordHighlightMode::ByAnkiStatus,
                                th,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.reader_word_highlights = WordHighlightMode::ByAnkiStatus;
                                this.save_reader_prefs();
                                cx.notify();
                            })),
                        ),
                    th,
                ))
                .child(setting_row(
                    "Japanese furigana",
                    "Generated readings above kanji in Japanese books (book ruby always wins)",
                    segmented_track(th)
                        .child(
                            segmented_item(
                                "sfuri-unk",
                                FuriganaMode::UnknownOnly.label(),
                                app.reader_furigana == FuriganaMode::UnknownOnly,
                                th,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.reader_furigana = FuriganaMode::UnknownOnly;
                                this.save_reader_prefs();
                                cx.notify();
                            })),
                        )
                        .child(
                            segmented_item(
                                "sfuri-all",
                                FuriganaMode::AllKanji.label(),
                                app.reader_furigana == FuriganaMode::AllKanji,
                                th,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.reader_furigana = FuriganaMode::AllKanji;
                                this.save_reader_prefs();
                                cx.notify();
                            })),
                        )
                        .child(
                            segmented_item(
                                "sfuri-off",
                                FuriganaMode::Off.label(),
                                app.reader_furigana == FuriganaMode::Off,
                                th,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.reader_furigana = FuriganaMode::Off;
                                this.save_reader_prefs();
                                cx.notify();
                            })),
                        ),
                    th,
                )),
        )
        .child(
            card(th)
                .p(px(16.0))
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(kicker("READER BOTTOM BAR (ALL 11 ITEMS)", th.muted))
                .child(bar_grid),
        )
}

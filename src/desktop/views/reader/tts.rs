//! Read aloud: the mini bar and the popover.

use super::*;

pub(super) fn render_tts_mini_bar(
    app: &YeduApp,
    rth: &ReaderTheme,
    app_th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> impl IntoElement {
    let playing = app.tts.is_playing();
    let spd = app.tts.config.playback_speed;
    let (s_idx, s_total, _) = app.tts.sentence_progress();
    let sleep_badge = app.tts.sleep_timer_badge();
    let hover = with_alpha(rth.muted(), 0.16);
    let btn = |id: &'static str, symbol, color| {
        div()
            .id(id)
            .h(app_th.sz(26.0))
            .px(app_th.sz(8.0))
            .rounded(px(6.0))
            .flex()
            .items_center()
            .justify_center()
            .cursor(CursorStyle::PointingHand)
            .hover(move |s| s.bg(hover))
            .child(icon(symbol, 14.0, false, color))
    };
    let count_pill = if s_total > 0 {
        format!("{}/{} · {spd:.2}×", s_idx + 1, s_total)
    } else {
        format!("{spd:.2}×")
    };
    div()
        .id("reader-tts-mini-bar")
        .occlude()
        .absolute()
        .bottom(app_th.sz(34.0))
        .left_0()
        .right_0()
        .flex()
        .justify_center()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(
            div()
                .px(px(10.0))
                .py(px(5.0))
                .rounded(px(10.0))
                .bg(rth.bar())
                .border_1()
                .border_color(rth.border())
                .shadow(app_th.popover_shadow())
                .font_family(SharedString::from(FONT_UI))
                .flex()
                .items_center()
                .gap(px(4.0))
                .child(
                    btn("rtts-mini-prev", Icon::Previous, rth.text())
                        .tooltip(tip("Previous sentence", app_th.dark))
                        .on_click(cx.listener(|this, _, _, _| this.tts.step_sentence(-1))),
                )
                .child(
                    btn("rtts-mini-restart", Icon::Replay, rth.text())
                        .tooltip(tip("Restart current sentence", app_th.dark))
                        .on_click(cx.listener(|this, _, _, _| this.tts.restart_sentence())),
                )
                .child(
                    btn(
                        "rtts-mini-toggle",
                        if playing { Icon::Pause } else { Icon::Play },
                        rth.accent(),
                    )
                    .tooltip(tip(if playing { "Pause" } else { "Play" }, app_th.dark))
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_reader_tts(cx))),
                )
                .child(
                    btn("rtts-mini-next", Icon::Next, rth.text())
                        .tooltip(tip("Next sentence", app_th.dark))
                        .on_click(cx.listener(|this, _, _, _| this.tts.step_sentence(1))),
                )
                .child(
                    div()
                        .id("rtts-mini-meta")
                        .h(app_th.sz(24.0))
                        .px(px(8.0))
                        .rounded(px(6.0))
                        .bg(rth.page())
                        .border_1()
                        .border_color(rth.border())
                        .flex()
                        .items_center()
                        .cursor(CursorStyle::PointingHand)
                        .text_size(gpui::rems(11.0 / 16.0))
                        .text_color(rth.muted())
                        .tooltip(tip("Open Read aloud controls", app_th.dark))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.reader_tts_open = !this.reader_tts_open;
                            cx.notify();
                        }))
                        .child(count_pill),
                )
                .child(
                    div()
                        .id("rtts-mini-sleep")
                        .h(app_th.sz(24.0))
                        .px(px(8.0))
                        .rounded(px(6.0))
                        .bg(if sleep_badge.is_some() {
                            with_alpha(rth.accent(), 0.16)
                        } else {
                            rth.page()
                        })
                        .border_1()
                        .border_color(if sleep_badge.is_some() {
                            rth.accent()
                        } else {
                            rth.border()
                        })
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .cursor(CursorStyle::PointingHand)
                        .text_size(gpui::rems(11.0 / 16.0))
                        .text_color(if sleep_badge.is_some() {
                            rth.accent()
                        } else {
                            rth.muted()
                        })
                        .tooltip(tip("Sleep timer", app_th.dark))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.reader_tts_open = true;
                            cx.notify();
                        }))
                        .child(icon(
                            Icon::SleepTimer,
                            12.5,
                            sleep_badge.is_some(),
                            if sleep_badge.is_some() {
                                rth.accent()
                            } else {
                                rth.muted()
                            },
                        ))
                        .when_some(sleep_badge, |d, b| d.child(b)),
                )
                .child(
                    btn("rtts-mini-stop", Icon::Stop, rth.muted())
                        .tooltip(tip("Stop Read aloud", app_th.dark))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.tts.stop();
                            this.reader_tts_playing = false;
                            cx.notify();
                        })),
                ),
        )
}

pub(super) fn render_tts_popover(
    app: &YeduApp,
    window: &Window,
    linux_csd: bool,
    rth: &ReaderTheme,
    app_th: &YeduTheme,
    reduce: bool,
    cx: &mut Context<YeduApp>,
) -> impl IntoElement {
    let active = app.tts.is_active();
    let playing = app.tts.is_playing();
    let src = app.tts.config.source;
    let prefer_native = app.tts.config.prefer_duchinese_audio;
    let spd = app.tts.config.playback_speed;
    let available_native_label: Option<&'static str> =
        app.store.open_book.as_ref().and_then(|open| {
            let ch_idx = open
                .current_chapter
                .min(open.chapters.len().saturating_sub(1));
            let ch = open.chapters.get(ch_idx)?;
            let ctx = crate::tts_engine::NativeAudioCtx {
                book_path: open.path.clone(),
                epub: open.epub.clone(),
                spine_idx: ch.spine_idx,
                spine_href: ch.spine_href.clone(),
            };
            crate::tts_engine::native_audio_label(&open.id, ch_idx, Some(&ctx))
        });
    let active_native_label: Option<String> = app.tts.active_source_label().or_else(|| {
        if prefer_native {
            available_native_label.map(str::to_owned)
        } else {
            None
        }
    });
    let using_native = active_native_label.is_some();
    let batch_snap = app
        .tts
        .batch
        .as_ref()
        .map(|b| (b.label.clone(), b.snapshot()));

    let primary_ink = if rth.dark {
        hex(0x11111b)
    } else {
        hex(0xffffff)
    };
    let r_btn = |id: &'static str, lbl: &str, primary: bool| {
        div()
            .id(id)
            .h(app_th.sz(28.0))
            .px(app_th.sz(10.0))
            .rounded(px(7.0))
            .bg(if primary { rth.accent() } else { rth.page() })
            .border_1()
            .border_color(if primary { rth.accent() } else { rth.border() })
            .flex()
            .items_center()
            .justify_center()
            .gap(px(5.0))
            .cursor(CursorStyle::PointingHand)
            .text_size(gpui::rems(11.5 / 16.0))
            .whitespace_nowrap()
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(if primary { primary_ink } else { rth.text() })
            .when(!lbl.is_empty(), |d| d.child(lbl.to_owned()))
    };
    let r_btn_icon = |id: &'static str, ic: Icon, lbl: &str, primary: bool| {
        let fg = if primary { primary_ink } else { rth.text() };
        r_btn(id, "", primary)
            .child(icon(ic, 13.0, primary, fg))
            .when(!lbl.is_empty(), |d| d.child(lbl.to_owned()))
    };

    let vp = window.viewport_size();
    let vp_w = f32::from(vp.width);
    let vp_h = f32::from(vp.height);
    let want_w = if app.tts_picker.is_some() {
        400.0
    } else {
        340.0
    } * app_th.ui_scale;
    let pop_w = want_w.min((vp_w - 28.0).max(240.0));
    let pop_max_h = (vp_h - 72.0 * app_th.ui_scale).max(200.0);

    let panel = div()
        .id("reader-tts-popover")
        .occlude()
        .absolute()
        .top(app_th.sz(52.0))
        .right(super::bars::reader_popover_right_clamped(
            linux_csd, app_th, 136.0, pop_w, vp_w,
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
        .font_family(SharedString::from(FONT_UI))
        .flex()
        .flex_col()
        .gap(px(12.0))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_scroll_wheel(|_, _, cx| cx.stop_propagation());

    if let Some(choices) = &app.tts_picker {
        let count = choices.iter().filter(|c| c.checked).count();
        let voice = match src {
            crate::tts_engine::TtsSource::Local => {
                format!("Qwen3 · {}", app.tts.config.active_local_voice_name())
            }
            crate::tts_engine::TtsSource::Azure => app.tts.config.active_azure_voice().to_owned(),
            crate::tts_engine::TtsSource::System => {
                if app.tts.config.system_voice.is_empty() {
                    "System TTS".to_owned()
                } else {
                    format!("System · {}", app.tts.config.system_voice)
                }
            }
        };
        let ent = cx.entity();
        let accent = rth.accent();
        let text = rth.text();
        let muted = rth.muted();
        let dark = app_th.dark;
        let hover = with_alpha(muted, 0.12);
        let list = gpui::uniform_list("tts-chapters", choices.len(), move |range, _, cx| {
            let app = ent.read(cx);
            let Some(chapters) = &app.tts_picker else {
                return Vec::new();
            };
            range
                .map(|i| {
                    let chapter = &chapters[i];
                    let checked = chapter.checked;
                    let ent = ent.clone();
                    div()
                        .id(("tts-choice", i))
                        .w_full()
                        .h(gpui::rems(32.0 / 16.0))
                        .px(px(6.0))
                        .rounded(px(6.0))
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .cursor(CursorStyle::PointingHand)
                        .hover(move |s| s.bg(hover))
                        .on_click(move |_, _, cx| {
                            ent.update(cx, |app, cx| {
                                if let Some(c) = app.tts_picker.as_mut().and_then(|v| v.get_mut(i))
                                {
                                    c.checked = !c.checked;
                                    cx.notify();
                                }
                            });
                        })
                        .child(
                            div()
                                .flex_none()
                                .size(gpui::rems(15.0 / 16.0))
                                .rounded(px(4.0))
                                .border_1()
                                .border_color(if checked { accent } else { muted })
                                .flex()
                                .items_center()
                                .justify_center()
                                .when(checked, |d| {
                                    d.bg(with_alpha(accent, 0.16)).child(icon(
                                        Icon::Confirm,
                                        12.0,
                                        true,
                                        accent,
                                    ))
                                }),
                        )
                        .child(
                            div()
                                .id(("tts-label", i))
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(gpui::rems(13.0 / 16.0))
                                .text_color(text)
                                .tooltip(tip(chapter.label.clone(), dark))
                                .child(chapter.label.clone()),
                        )
                        .when_some(
                            app.chapter_audio
                                .get(chapter.range.start)
                                .and_then(Option::as_ref),
                            |d, a| d.child(chapter_audio_badge(i, a, accent, dark)),
                        )
                })
                .collect()
        })
        .track_scroll(app.nested_list_scroll("tts-chapters"))
        .flex_1()
        .min_h_0()
        .w_full();

        let mut actions = div().flex().gap(px(6.0));
        for (id, label, checked) in [("tts-all", "All", true), ("tts-none", "None", false)] {
            actions = actions.child(r_btn(id, label, false).on_click(cx.listener(
                move |this, _, _, cx| {
                    if let Some(choices) = &mut this.tts_picker {
                        for c in choices {
                            c.checked = checked;
                        }
                        cx.notify();
                    }
                },
            )));
        }
        return panel
            .w(app_th.sz(400.0))
            .h(app_th.sz(392.0))
            .max_h(gpui::relative(0.75))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .text_size(gpui::rems(13.5 / 16.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(text)
                                    .child("Pre-generate chapters"),
                            )
                            .child(
                                div()
                                    .text_size(gpui::rems(11.5 / 16.0))
                                    .text_color(accent)
                                    .truncate()
                                    .child(voice),
                            ),
                    )
                    .child(actions),
            )
            .child(list)
            .child(
                div()
                    .flex()
                    .gap(px(8.0))
                    .child(
                        r_btn_icon("tts-back", Icon::Back, "Back", false).on_click(cx.listener(
                            |this, _, _, cx| {
                                this.tts_picker = None;
                                cx.notify();
                            },
                        )),
                    )
                    .child(
                        r_btn(
                            "tts-generate",
                            &format!("Generate selected ({count})"),
                            true,
                        )
                        .flex_1()
                        .when(count == 0, |d| d.opacity(0.45).cursor(CursorStyle::Arrow))
                        .when(count > 0, |d| {
                            d.on_click(cx.listener(|this, _, _, cx| this.pregenerate_selected(cx)))
                        }),
                    ),
            )
            .with_animation("tts-pop", motion::snappy(reduce), |el, t| el.opacity(t))
            .into_any_element();
    }

    let tts_close_hover = with_alpha(rth.muted(), 0.18);
    panel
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
                        .gap(px(8.0))
                        .min_w_0()
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_size(gpui::rems(11.0 / 16.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rth.muted())
                                .child("READ ALOUD"),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_size(gpui::rems(11.0 / 16.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rth.accent())
                                .child(if let Some(ref native_lbl) = active_native_label {
                                    native_lbl.clone()
                                } else if src == crate::tts_engine::TtsSource::Local {
                                    if let Some(ref did) = app.tts.config.local_designed {
                                        app.tts
                                            .config
                                            .saved_local_voices
                                            .iter()
                                            .find(|v| &v.id == did)
                                            .map(|v| v.name.clone())
                                            .unwrap_or_else(|| "Custom voice".to_owned())
                                    } else {
                                        format!("Qwen3 · {}", app.tts.config.local_speaker)
                                    }
                                } else if src == crate::tts_engine::TtsSource::System {
                                    if app.tts.config.system_voice.is_empty() {
                                        "System TTS".to_owned()
                                    } else {
                                        format!("System · {}", app.tts.config.system_voice)
                                    }
                                } else {
                                    app.tts.config.active_azure_voice().to_owned()
                                }),
                        ),
                )
                .child(
                    div()
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .child(
                            div()
                                .id("rtts-voice-settings")
                                .h(app_th.sz(24.0))
                                .px(app_th.sz(7.0))
                                .rounded(px(6.0))
                                .flex()
                                .items_center()
                                .gap(px(4.0))
                                .cursor(CursorStyle::PointingHand)
                                .hover(move |s| s.bg(tts_close_hover))
                                .text_size(gpui::rems(11.0 / 16.0))
                                .text_color(rth.subtle())
                                .tooltip(tip("Open Read aloud voice settings", app_th.dark))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.close_reader_overlays();
                                    this.open_settings(SettingsPage::Audio, cx);
                                }))
                                .child(icon(Icon::Settings, 12.5, false, rth.subtle()))
                                .child("Voices…"),
                        )
                        .child(
                            div()
                                .id("rtts-close-x")
                                .w(app_th.sz(24.0))
                                .h(app_th.sz(24.0))
                                .rounded(px(6.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor(CursorStyle::PointingHand)
                                .hover(move |s| s.bg(tts_close_hover))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.reader_tts_open = false;
                                    this.tts_picker = None;
                                    cx.notify();
                                }))
                                .child(icon(Icon::Close, 13.0, false, rth.muted())),
                        ),
                ),
        )
        // Transport controls + Sentence X of Y preview
        .child({
            let (s_idx, s_total, s_text) = app.tts.sentence_progress();
            div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .when(active && s_total > 0, |col| {
                    col.child(
                        div()
                            .p(px(8.0))
                            .rounded(px(7.0))
                            .bg(rth.page())
                            .border_1()
                            .border_color(rth.border())
                            .flex()
                            .flex_col()
                            .gap(px(3.0))
                            .child(
                                div()
                                    .text_size(gpui::rems(10.5 / 16.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rth.accent())
                                    .child(format!("Sentence {} of {s_total}", s_idx + 1)),
                            )
                            .when(!s_text.is_empty(), |d| {
                                d.child(
                                    div()
                                        .text_size(gpui::rems(11.5 / 16.0))
                                        .text_color(rth.text())
                                        .truncate()
                                        .child(s_text),
                                )
                            }),
                    )
                })
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            r_btn("rtts-prev", "", false)
                                .child(icon(Icon::Previous, 14., false, rth.text()))
                                .on_click(cx.listener(|this, _, _, _| {
                                    this.tts.step_sentence(-1);
                                })),
                        )
                        .when(active, |d| {
                            d.child(
                                r_btn("rtts-restart", "", false)
                                    .child(icon(Icon::Replay, 14., false, rth.text()))
                                    .tooltip(tip("Restart current sentence", app_th.dark))
                                    .on_click(cx.listener(|this, _, _, _| {
                                        this.tts.restart_sentence();
                                    })),
                            )
                        })
                        .child(
                            r_btn("rtts-play", "", true)
                                .gap(px(4.0))
                                .child(icon(
                                    if playing { Icon::Pause } else { Icon::Play },
                                    14.0,
                                    false,
                                    primary_ink,
                                ))
                                .child(if playing {
                                    "Pause"
                                } else if active {
                                    "Resume"
                                } else {
                                    "Play"
                                })
                                .flex_1()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.toggle_reader_tts(cx);
                                })),
                        )
                        .child(
                            r_btn("rtts-next", "", false)
                                .child(icon(Icon::Next, 14., false, rth.text()))
                                .on_click(cx.listener(|this, _, _, _| {
                                    this.tts.step_sentence(1);
                                })),
                        )
                        .when(active, |d| {
                            d.child(r_btn_icon("rtts-stop", Icon::Stop, "Stop", false).on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.tts.stop();
                                    this.reader_tts_playing = false;
                                    cx.notify();
                                }),
                            ))
                        }),
                )
        })
        // Quick source switch (shows native DuChinese / Slow Chinese / 두루책방 / EPUB narration when available)
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .when_some(available_native_label, |d, native_lbl| {
                    d.child(
                        r_btn("rtts-src-native", native_lbl, using_native)
                            .w_full()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.tts.config.prefer_duchinese_audio = true;
                                this.tts.config.save();
                                if this.tts.is_active() {
                                    this.tts.stop();
                                    this.toggle_reader_tts(cx);
                                } else {
                                    cx.notify();
                                }
                            })),
                    )
                })
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            r_btn(
                                "rtts-src-az",
                                "Azure Neural",
                                !using_native && src == crate::tts_engine::TtsSource::Azure,
                            )
                            .flex_1()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.tts.config.prefer_duchinese_audio = false;
                                this.tts.config.source = crate::tts_engine::TtsSource::Azure;
                                this.tts.config.save();
                                if this.tts.is_active() {
                                    this.tts.stop();
                                    this.toggle_reader_tts(cx);
                                } else {
                                    cx.notify();
                                }
                            })),
                        )
                        .when(app.tts.config.active_slot.supports_local(), |row| {
                            row.child(
                                r_btn(
                                    "rtts-src-loc",
                                    "Local Qwen3",
                                    !using_native && src == crate::tts_engine::TtsSource::Local,
                                )
                                .flex_1()
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.tts.config.prefer_duchinese_audio = false;
                                        this.tts.config.source =
                                            crate::tts_engine::TtsSource::Local;
                                        this.tts.config.save();
                                        if this.tts.is_active() {
                                            this.tts.stop();
                                            this.toggle_reader_tts(cx);
                                        } else {
                                            cx.notify();
                                        }
                                    },
                                )),
                            )
                        })
                        .child(
                            r_btn(
                                "rtts-src-sys",
                                "System",
                                !using_native && src == crate::tts_engine::TtsSource::System,
                            )
                            .flex_1()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.tts.config.prefer_duchinese_audio = false;
                                this.tts.config.source = crate::tts_engine::TtsSource::System;
                                this.tts.config.save();
                                if this.tts.is_active() {
                                    this.tts.stop();
                                    this.toggle_reader_tts(cx);
                                } else {
                                    cx.notify();
                                }
                            })),
                        ),
                )
                .when_some(active_native_label.clone(), |d, native_lbl| {
                    d.child(
                        div()
                            .text_size(gpui::rems(11.0 / 16.0))
                            .text_color(rth.muted())
                            .child(format!(
                                "Using built-in {native_lbl} instead of TTS for this chapter."
                            )),
                    )
                }),
        )
        // Speed control
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(gpui::rems(12.5 / 16.0))
                        .text_color(rth.text())
                        .child(format!("Speed · {spd:.2}× (pitch-preserved)")),
                )
                .child(
                    div()
                        .flex()
                        .gap(px(5.0))
                        .child(
                            r_btn("rtts-spd-dn", "", false)
                                .child(icon(Icon::Remove, 12.0, false, rth.text()))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    let s = ((this.tts.config.playback_speed - 0.1).max(0.5)
                                        * 10.0)
                                        .round()
                                        / 10.0;
                                    this.tts.set_speed(s);
                                    cx.notify();
                                })),
                        )
                        .child(
                            r_btn("rtts-spd-up", "", false)
                                .child(icon(Icon::Add, 12.0, false, rth.text()))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    let s = ((this.tts.config.playback_speed + 0.1).min(2.0)
                                        * 10.0)
                                        .round()
                                        / 10.0;
                                    this.tts.set_speed(s);
                                    cx.notify();
                                })),
                        ),
                ),
        )
        // Sleep Timer (Off / 15 / 30 / 45 / 60 min / End of chapter / custom 1-180)
        .child({
            use hanstat_media::audio::SleepTimerPreset;
            let st = app.tts.sleep_timer_state();
            let badge = app.tts.sleep_timer_badge();
            let presets = [
                ("Off", SleepTimerPreset::Off),
                ("15m", SleepTimerPreset::Minutes(15)),
                ("30m", SleepTimerPreset::Minutes(30)),
                ("45m", SleepTimerPreset::Minutes(45)),
                ("60m", SleepTimerPreset::Minutes(60)),
                ("End of ch.", SleepTimerPreset::EndOfChapter),
            ];
            let mut row = div().flex().flex_wrap().gap(px(5.0));
            for (i, (lbl, preset)) in presets.iter().enumerate() {
                let p_val = *preset;
                row = row.child(
                    r_btn(
                        match i {
                            0 => "rtts-st-0",
                            1 => "rtts-st-1",
                            2 => "rtts-st-2",
                            3 => "rtts-st-3",
                            4 => "rtts-st-4",
                            _ => "rtts-st-5",
                        },
                        lbl,
                        st.preset == p_val,
                    )
                    .h(app_th.sz(24.0))
                    .px(px(7.0))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.tts.set_sleep_timer(p_val);
                        cx.notify();
                    })),
                );
            }
            div()
                .pt(px(8.0))
                .border_t_1()
                .border_color(rth.border())
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(gpui::rems(10.5 / 16.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rth.muted())
                                .child("SLEEP TIMER"),
                        )
                        .when_some(badge, |d, b| {
                            d.child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(4.0))
                                    .text_size(gpui::rems(11.0 / 16.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rth.accent())
                                    .child(icon(Icon::SleepTimer, 12.0, true, rth.accent()))
                                    .child(b),
                            )
                        }),
                )
                .child(row)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(crate::components::text_input(
                                    &app.sleep_timer_custom_input,
                                    app_th,
                                    window,
                                    cx,
                                )),
                        )
                        .child(
                            r_btn("rtts-st-custom", "Set", false)
                                .h(app_th.sz(28.0))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.apply_custom_sleep_timer(cx);
                                })),
                        ),
                )
        })
        // Batch pre-generate + .hbook export + Audio Dashboard
        .child(
            div()
                .pt(px(8.0))
                .border_t_1()
                .border_color(rth.border())
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(gpui::rems(10.5 / 16.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rth.muted())
                                .child("PRE-GENERATE & AUDIOBOOK"),
                        )
                        .child(
                            r_btn_icon(
                                "rtts-dashboard",
                                Icon::Audiobook,
                                "Audio dashboard…",
                                false,
                            )
                            .h(app_th.sz(22.0))
                            .px(px(7.0))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.open_book_audio_dashboard(cx);
                            })),
                        ),
                )
                .child(
                    r_btn("rtts-select", "Select chapters…", false)
                        .when(batch_snap.as_ref().is_some_and(|(_, s)| !s.2), |d| {
                            d.opacity(0.45).cursor(CursorStyle::Arrow)
                        })
                        .when(batch_snap.as_ref().is_none_or(|(_, s)| s.2), |d| {
                            d.on_click(cx.listener(|this, _, _, cx| {
                                this.pick_tts_chapters(cx);
                            }))
                        }),
                )
                // In a row of their own: beside "Select chapters…" they ran out of the panel.
                .child(
                    div()
                        .flex()
                        .gap(px(6.0))
                        .child(
                            r_btn_icon("rtts-exp-hb", Icon::Export, ".hbook…", false)
                                .flex_1()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    let inc = this.hbook_export_include_book;
                                    this.export_book_hbook(inc, cx);
                                })),
                        )
                        .child(
                            r_btn_icon("rtts-exp-mp3", Icon::Export, "Audiobook…", false)
                                .flex_1()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.export_book_audiobook_mp3(cx);
                                })),
                        ),
                )
                .child(
                    div()
                        .id("rtts-hbook-inc-row")
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .cursor(CursorStyle::PointingHand)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.hbook_export_include_book = !this.hbook_export_include_book;
                            cx.notify();
                        }))
                        .child(
                            div()
                                .flex_none()
                                .size(app_th.sz(16.0))
                                .rounded(px(4.0))
                                .border_1()
                                .border_color(if app.hbook_export_include_book {
                                    rth.accent()
                                } else {
                                    rth.muted()
                                })
                                .flex()
                                .items_center()
                                .justify_center()
                                .when(app.hbook_export_include_book, |d| {
                                    d.bg(with_alpha(rth.accent(), 0.18)).child(icon(
                                        Icon::Confirm,
                                        10.0,
                                        true,
                                        rth.accent(),
                                    ))
                                }),
                        )
                        .child(
                            div()
                                .text_size(gpui::rems(11.0 / 16.0))
                                .text_color(rth.muted())
                                .child("Include book file in .hbook export"),
                        ),
                )
                .when_some(batch_snap, |d, (lbl, (done, total, finished, err))| {
                    d.child(
                        div()
                            .p(px(8.0))
                            .rounded(px(7.0))
                            .bg(rth.page())
                            .border_1()
                            .border_color(rth.border())
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(gpui::rems(11.0 / 16.0))
                                    .text_color(if err.is_some() {
                                        app_th.red_ink
                                    } else {
                                        rth.text()
                                    })
                                    // An error is shown whole: its end says what to do.
                                    .map(|d| {
                                        if err.is_some() {
                                            d.line_clamp(8)
                                        } else {
                                            d.truncate()
                                        }
                                    })
                                    .child(if let Some(e) = err {
                                        e
                                    } else if finished {
                                        format!("{lbl}: ready ({done}/{total} sentences)")
                                    } else if total == 0 {
                                        "Preparing selected chapters…".to_owned()
                                    } else {
                                        format!("Generating {lbl}: {done}/{total}…")
                                    }),
                            )
                            .when(!finished, |row| {
                                row.child(
                                    r_btn("rtts-batch-cancel", "Cancel", false)
                                        .h(app_th.sz(24.0))
                                        .px(app_th.sz(7.0))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.tts.cancel_batch();
                                            cx.notify();
                                        })),
                                )
                            }),
                    )
                }),
        )
        .with_animation("tts-pop", motion::snappy(reduce), |el, t| el.opacity(t))
        .into_any_element()
}

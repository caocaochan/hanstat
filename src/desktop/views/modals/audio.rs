//! Settings: Audio, and the audio of a book.

use super::*;

pub(super) fn render_settings_audio(
    app: &YeduApp,
    th: &YeduTheme,
    window: &Window,
    cx: &mut Context<YeduApp>,
) -> Div {
    let cfg = &app.tts.config;
    let slot = cfg.active_slot;
    let spd = cfg.playback_speed;
    let src = cfg.source;
    let (_cache_bytes, _cache_files) = audio_cache_bytes();

    // Language profile picker (scoped to visible languages + active slot)
    let mut vis_slots = app.visible_voice_slots();
    if !vis_slots.contains(&slot) {
        vis_slots.insert(0, slot);
    }
    let mut slot_list = div().flex().flex_wrap().gap(px(5.0)).pt(px(6.0));
    for (i, sl) in vis_slots.into_iter().enumerate() {
        slot_list = slot_list.child(
            button(
                ("tts-slot", i),
                sl.label(),
                if slot == sl {
                    Some(Icon::Confirm)
                } else {
                    None
                },
                if slot == sl {
                    ButtonVariant::Primary
                } else {
                    ButtonVariant::Secondary
                },
                false,
                th,
            )
            .h(th.sz(26.0))
            .px(px(9.0))
            .text_size(th.sz(11.5))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.tts.config.switch_slot(sl);
                this.tts_pause_for_popup = this.tts.config.pause_for_popup;
                this.reload_cached_azure_voices_for_active_slot();
                this.settings_tts_lang_open = false;
                let next_instruct = this.tts.config.local_instruct.clone();
                this.local_instruct_input.update(cx, |inp, cx| {
                    inp.set_value(next_instruct);
                    cx.notify();
                });
                cx.notify();
            })),
        );
    }
    let slot_seg = div()
        .flex()
        .flex_col()
        .items_end()
        .child(
            button(
                "tts-slot-toggle",
                slot.label(),
                Some(Icon::Languages),
                ButtonVariant::Secondary,
                false,
                th,
            )
            .child(icon(
                if app.settings_tts_lang_open {
                    Icon::Collapse
                } else {
                    Icon::Expand
                },
                11.5,
                false,
                th.text,
            ))
            .h(th.sz(28.0))
            .px(px(11.0))
            .on_click(cx.listener(|this, _, _, cx| {
                this.settings_tts_lang_open = !this.settings_tts_lang_open;
                cx.notify();
            })),
        )
        .when(app.settings_tts_lang_open, |d| d.child(slot_list));

    // Azure region pills
    let mut region_row = div().flex().flex_wrap().gap(px(5.0));
    for (i, &reg) in AZURE_REGIONS.iter().enumerate() {
        let active = cfg.region.eq_ignore_ascii_case(reg);
        region_row = region_row.child(
            button(
                ("az-reg", i),
                reg,
                None,
                if active {
                    ButtonVariant::Primary
                } else {
                    ButtonVariant::Secondary
                },
                false,
                th,
            )
            .h(th.sz(24.0))
            .px(px(8.0))
            .text_size(th.sz(11.0))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.tts.config.region = reg.to_owned();
                this.tts.config.save();
                this.reload_cached_azure_voices_for_active_slot();
                this.azure_region_input.update(cx, |inp, cx| {
                    inp.set_value(reg);
                    cx.notify();
                });
                cx.notify();
            })),
        );
    }

    // Azure voices: live/cached fetched list (uncapped!) or curated presets
    let active_az_voice = cfg.active_azure_voice().to_owned();
    let mut az_voice_row = div()
        .id("az-live-voices-scroll")
        .flex()
        .flex_wrap()
        .gap(px(6.0))
        .max_h(th.sz(220.0))
        .overflow_y_scroll();
    if !app.azure_live_voices.is_empty() {
        for (i, (vid, vlabel)) in app.azure_live_voices.iter().enumerate() {
            let active = active_az_voice == *vid;
            let vid_c = vid.clone();
            az_voice_row = az_voice_row.child(
                button(
                    ("az-live-v", i),
                    vlabel.clone(),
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
                .px(px(9.0))
                .text_size(th.sz(11.0))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.tts.config.source = TtsSource::Azure;
                    this.tts.config.set_active_azure_voice(vid_c.clone());
                    this.tts.config.save();
                    this.preview_selected_voice(cx);
                    cx.notify();
                })),
            );
        }
    } else {
        for (i, &(vid, vlabel)) in slot.preset_azure_voices().iter().enumerate() {
            let active = active_az_voice == vid;
            az_voice_row = az_voice_row.child(
                button(
                    ("az-voice", i),
                    vlabel,
                    None,
                    if active {
                        ButtonVariant::Primary
                    } else {
                        ButtonVariant::Secondary
                    },
                    false,
                    th,
                )
                .h(th.sz(28.0))
                .px(px(10.0))
                .text_size(th.sz(11.5))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.tts.config.source = TtsSource::Azure;
                    this.tts.config.set_active_azure_voice(vid.to_owned());
                    this.tts.config.save();
                    this.preview_selected_voice(cx);
                    cx.notify();
                })),
            );
        }
    }
    az_voice_row = az_voice_row.child(
        button(
            "az-fetch-all",
            "Fetch all voices…",
            Some(Icon::Refresh),
            ButtonVariant::Ghost,
            false,
            th,
        )
        .h(th.sz(26.0))
        .px(px(9.0))
        .text_size(th.sz(11.0))
        .on_click(cx.listener(|this, _, _, cx| {
            this.fetch_live_azure_voices(cx);
        })),
    );

    // Local Qwen3-TTS voices grid (Custom designed + 9 built-in speakers)
    let active_sp = cfg.local_speaker.clone();
    let active_des = cfg.local_designed.clone();
    let saved_voices = cfg.saved_local_voices.clone();
    let mut voice_grid = div().flex().flex_wrap().gap(px(8.0));

    for (i, sv) in saved_voices.iter().enumerate() {
        let is_sel = active_des.as_deref() == Some(sv.id.as_str());
        let id_c = sv.id.clone();
        let id_exp = sv.id.clone();
        let name_exp = sv.name.clone();
        let bg = if is_sel {
            with_alpha(th.mauve, if th.dark { 0.20 } else { 0.14 })
        } else {
            th.mantle
        };
        let border = if is_sel { th.mauve } else { th.hairline };
        let hover_bg = th.hover_fill;
        let (exp_bg, exp_border, exp_fg, exp_hover_bg, exp_hover_border, exp_hover_fg) = if is_sel {
            (
                with_alpha(th.mauve, if th.dark { 0.14 } else { 0.10 }),
                with_alpha(th.mauve, if th.dark { 0.34 } else { 0.28 }),
                th.mauve_ink,
                with_alpha(th.mauve, if th.dark { 0.28 } else { 0.20 }),
                with_alpha(th.mauve, 0.55),
                th.mauve_ink,
            )
        } else {
            (
                with_alpha(th.surface1, if th.dark { 0.22 } else { 0.18 }),
                with_alpha(th.hairline, 0.8),
                th.subtext1,
                th.hover_fill,
                th.surface2,
                th.text,
            )
        };
        let card_w = th.sz(210.0);
        let text_w = (card_w - px(22.0)).max(px(0.0));
        voice_grid = voice_grid.child(
            div()
                .id(("loc-saved-v", i))
                .w(card_w)
                .overflow_hidden()
                .p(px(10.0))
                .rounded(px(9.0))
                .bg(bg)
                .border_1()
                .border_color(border)
                .cursor(CursorStyle::PointingHand)
                .hover(move |s| if !is_sel { s.bg(hover_bg) } else { s })
                .flex()
                .flex_col()
                .justify_between()
                .gap(px(6.0))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.tts.config.source = TtsSource::Local;
                    this.tts.config.local_designed = Some(id_c.clone());
                    this.tts.config.save();
                    this.preview_selected_voice(cx);
                    cx.notify();
                }))
                .child(
                    div()
                        .w(text_w)
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(
                            div()
                                .w(text_w)
                                .text_size(th.sz(12.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(if is_sel { th.mauve_ink } else { th.text })
                                .truncate()
                                .child(sv.name.clone()),
                        )
                        .child(
                            div()
                                .w(text_w)
                                .text_size(th.sz(11.0))
                                .text_color(th.muted)
                                .truncate()
                                .child(if sv.description.is_empty() {
                                    "Saved VoiceDesign sample".to_owned()
                                } else {
                                    sv.description.clone()
                                }),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(6.0))
                        .child(pill_badge("Custom", th.peach, th.peach_ink, th.dark))
                        .child(
                            div()
                                .id(("loc-saved-v-export", i))
                                .flex_none()
                                .flex()
                                .items_center()
                                .gap(px(4.0))
                                .px(gpui::rems(7.0 / 16.0))
                                .py(gpui::rems(2.0 / 16.0))
                                .rounded(px(6.0))
                                .border_1()
                                .border_color(exp_border)
                                .bg(exp_bg)
                                .text_size(gpui::rems(11.0 / 16.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(exp_fg)
                                .whitespace_nowrap()
                                .cursor(CursorStyle::PointingHand)
                                .hover(move |s| {
                                    s.bg(exp_hover_bg)
                                        .border_color(exp_hover_border)
                                        .text_color(exp_hover_fg)
                                })
                                .tooltip(tip("Export as .voice file", th.dark))
                                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                                    cx.stop_propagation();
                                })
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.export_local_voice_dialog(
                                        id_exp.clone(),
                                        name_exp.clone(),
                                        cx,
                                    );
                                }))
                                .child(icon(Icon::Export, 11.5, false, exp_fg))
                                .child("Export"),
                        ),
                ),
        );
    }

    let vis_langs_tts = app.visible_languages(&[]);
    for (i, &(sp_id, sp_name, sp_lang, sp_desc)) in LOCAL_SPEAKERS.iter().enumerate() {
        let is_sel = active_des.is_none() && active_sp == sp_id;
        let speaker_lang = match sp_lang {
            "English" => hanstat_reading_core::lang::Lang::En,
            "Japanese" => hanstat_reading_core::lang::Lang::Ja,
            "Korean" => hanstat_reading_core::lang::Lang::Ko,
            _ => hanstat_reading_core::lang::Lang::Zh,
        };
        if !is_sel && !vis_langs_tts.contains(&speaker_lang) {
            continue;
        }
        let bg = if is_sel {
            with_alpha(th.mauve, if th.dark { 0.20 } else { 0.14 })
        } else {
            th.mantle
        };
        let border = if is_sel { th.mauve } else { th.hairline };
        let hover_bg = th.hover_fill;
        voice_grid = voice_grid.child(
            div()
                .id(("loc-sp", i))
                .w(th.sz(210.0))
                .overflow_hidden()
                .p(px(10.0))
                .rounded(px(9.0))
                .bg(bg)
                .border_1()
                .border_color(border)
                .cursor(CursorStyle::PointingHand)
                .hover(move |s| if !is_sel { s.bg(hover_bg) } else { s })
                .flex()
                .flex_col()
                .gap(px(3.0))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.tts.config.source = TtsSource::Local;
                    this.tts.config.local_designed = None;
                    this.tts.config.local_speaker = sp_id.to_owned();
                    this.tts.config.save();
                    this.preview_selected_voice(cx);
                    cx.notify();
                }))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(6.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(th.sz(12.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(if is_sel { th.mauve_ink } else { th.text })
                                .child(sp_name),
                        )
                        .child(pill_badge(sp_lang, th.blue, th.blue_ink, th.dark)),
                )
                .child(
                    div()
                        .text_size(th.sz(11.0))
                        .text_color(th.muted)
                        .child(sp_desc),
                ),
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
                    "Book language profile",
                    "Configure voices independently for each supported language",
                    slot_seg,
                    th,
                ))
                .child(setting_row(
                    "Read aloud source",
                    "Use Azure AI Speech neural voices, local Qwen3-TTS GPU synthesis, or offline OS System TTS",
                    segmented_track(th)
                        .child(
                            segmented_item("tts-src-az", "Azure Neural", src == TtsSource::Azure, th)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.tts.config.source = TtsSource::Azure;
                                    this.tts.config.save();
                                    cx.notify();
                                })),
                        )
                        .when(app.tts.config.active_slot.supports_local(), |track| {
                            track.child(
                                segmented_item(
                                    "tts-src-loc",
                                    "Local Qwen3-TTS",
                                    src == TtsSource::Local,
                                    th,
                                )
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.tts.config.source = TtsSource::Local;
                                    this.tts.config.save();
                                    cx.notify();
                                })),
                            )
                        })
                        .child(
                            segmented_item(
                                "tts-src-sys",
                                "System TTS",
                                src == TtsSource::System,
                                th,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.tts.config.source = TtsSource::System;
                                this.tts.config.save();
                                this.load_system_voices_async(cx);
                                cx.notify();
                            })),
                        ),
                    th,
                ))
                .child(setting_row(
                    "Playback speed",
                    "Real-time audio speed multiplier in the Reader (0.5×–2.0×)",
                    segmented_track(th)
                        .child(
                            segmented_item("tts-s075", "0.75×", (spd - 0.75).abs() < 0.05, th)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.tts.set_speed(0.75);
                                    cx.notify();
                                })),
                        )
                        .child(
                            segmented_item("tts-s100", "1.0×", (spd - 1.0).abs() < 0.05, th)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.tts.set_speed(1.0);
                                    cx.notify();
                                })),
                        )
                        .child(
                            segmented_item("tts-s125", "1.25×", (spd - 1.25).abs() < 0.05, th)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.tts.set_speed(1.25);
                                    cx.notify();
                                })),
                        )
                        .child(
                            segmented_item("tts-s150", "1.5×", (spd - 1.5).abs() < 0.05, th)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.tts.set_speed(1.5);
                                    cx.notify();
                                })),
                        )
                        .child(
                            segmented_item("tts-s175", "1.75×", (spd - 1.75).abs() < 0.05, th)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.tts.set_speed(1.75);
                                    cx.notify();
                                })),
                        ),
                    th,
                ))
                .child(setting_row(
                    "Pause while popup dictionary is open",
                    if app.store.settings.duchinese.enabled {
                        "Applies to Azure Neural, Local Qwen3-TTS, and DuChinese native audio"
                    } else {
                        "Applies to Azure Neural, Local Qwen3-TTS, and native chapter audio"
                    },
                    toggle_switch("set-tts-pause-pop", app.tts_pause_for_popup, th).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.tts_pause_for_popup = !this.tts_pause_for_popup;
                            this.tts.config.pause_for_popup = this.tts_pause_for_popup;
                            this.tts.config.save();
                            cx.notify();
                        }),
                    ),
                    th,
                ))
                .child({
                    let has_zh = app.has_visible_lang(hanstat_reading_core::lang::Lang::Zh);
                    let has_ko = app.has_visible_lang(hanstat_reading_core::lang::Lang::Ko);
                    let mut sources: Vec<&str> = Vec::new();
                    if has_zh {
                        if app.store.settings.duchinese.enabled {
                            sources.push("DuChinese");
                        }
                        sources.push("Slow Chinese");
                    }
                    if has_ko {
                        sources.push("두루책방");
                    }
                    sources.push("EPUB SMIL");
                    let title = if has_zh && app.store.settings.duchinese.enabled {
                        "Prefer DuChinese / native chapter narration"
                    } else {
                        "Prefer native chapter narration"
                    };
                    let subtitle = format!(
                        "Play recorded human narration ({}) when available",
                        sources.join(", ")
                    );
                    setting_row(
                        title,
                        subtitle,
                        toggle_switch("set-tts-du-pref", cfg.prefer_duchinese_audio, th).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.tts.config.prefer_duchinese_audio =
                                    !this.tts.config.prefer_duchinese_audio;
                                this.tts.config.save();
                                cx.notify();
                            }),
                        ),
                        th,
                    )
                }),
        )
        // Show only the active Read aloud provider card (Local Qwen3-TTS OR Azure Neural)
        .when(src == TtsSource::Local, |root| {
            root.child(
                card(th)
                    .p(px(16.0))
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
                            .child(kicker("LOCAL QWEN3-TTS VOICES", th.muted))
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(
                                        button(
                                            "loc-design-voice",
                                            "Design a voice…",
                                            Some(Icon::Add),
                                            ButtonVariant::Primary,
                                            false,
                                            th,
                                        )
                                        .h(th.sz(24.0))
                                        .px(px(9.0))
                                        .text_size(th.sz(11.0))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.open_voice_designer(cx);
                                        })),
                                    )
                                    .child(
                                        button(
                                            "loc-import-voices",
                                            "Import voices…",
                                            Some(Icon::Import),
                                            ButtonVariant::Secondary,
                                            false,
                                            th,
                                        )
                                        .h(th.sz(24.0))
                                        .px(px(9.0))
                                        .text_size(th.sz(11.0))
                                        .tooltip(tip("Import .voice files", th.dark))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.import_local_voices_dialog(cx);
                                        })),
                                    )
                                    .child(pill_badge(
                                        if cfg.local_models_ready {
                                            "Models ready"
                                        } else {
                                            "Models not downloaded"
                                        },
                                        if cfg.local_models_ready {
                                            th.green
                                        } else {
                                            th.surface2
                                        },
                                        if cfg.local_models_ready {
                                            th.green_ink
                                        } else {
                                            th.muted
                                        },
                                        th.dark,
                                    ))
                                    .child(pill_badge(
                                        format!("Selected: {}", cfg.active_local_voice_name()),
                                        th.mauve,
                                        th.mauve_ink,
                                        th.dark,
                                    ))
                                    .when(
                                        app.voice_preview_active
                                            .as_deref()
                                            .is_some_and(|id| id.starts_with("local:")),
                                        |row| {
                                            row.child(pill_badge(
                                                if app.voice_preview_generating {
                                                    "Generating preview…"
                                                } else {
                                                    "Playing preview"
                                                },
                                                th.blue,
                                                th.blue_ink,
                                                th.dark,
                                            ))
                                        },
                                    ),
                            ),
                    )
                    .child(voice_grid)
                    .child(
                        div()
                            .pt(px(6.0))
                            .border_t_1()
                            .border_color(with_alpha(th.hairline, 0.5))
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div().flex_1().min_w_0().child(text_input(&app.local_instruct_input, th, window, cx)),
                            )
                            .child(
                                button(
                                    "loc-save-instruct",
                                    "Save style prompt",
                                    None,
                                    ButtonVariant::Secondary,
                                    false,
                                    th,
                                )
                                .h(th.sz(30.0))
                                .px(px(10.0))
                                .text_size(th.sz(11.5))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    let txt = this
                                        .local_instruct_input
                                        .read(cx)
                                        .value
                                        .trim()
                                        .to_owned();
                                    this.tts.config.local_instruct = txt;
                                    this.tts.config.save();
                                    this.push_toast("Saved Qwen3-TTS style instruction", cx);
                                })),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .id("loc-engine-toggle")
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .cursor(CursorStyle::PointingHand)
                                    .text_size(th.sz(12.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(th.muted)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.settings_tts_engine_open = !this.settings_tts_engine_open;
                                        cx.notify();
                                    }))
                                    .child(icon(if app.settings_tts_engine_open { Icon::Expand } else { Icon::Next }, 12., false, th.subtext1))
                                    .child("Local engine & GPU controls"),
                            )
                            .when(app.settings_tts_engine_open, |d| {
                                d.child(
                                    div()
                                        .flex()
                                        .flex_wrap()
                                        .items_center()
                                        .gap(px(10.0))
                                        .text_size(th.sz(11.5))
                                        .text_color(th.subtext1)
                                        .child(format!("Parallel batch: {}", cfg.local_parallel))
                                        .child(
                                            button(
                                                "loc-par-dec",
                                                "Batch",
                                                None,
                                                ButtonVariant::Ghost,
                                                false,
                                                th,
                                            )
                                            .child(icon(Icon::Remove, 11.5, false, th.subtext1))
                                            .h(th.sz(22.0))
                                            .px(px(7.0))
                                            .text_size(th.sz(11.0))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.tts.config.local_parallel =
                                                    this.tts.config.local_parallel.saturating_sub(1).max(1);
                                                this.tts.config.save();
                                                cx.notify();
                                            })),
                                        )
                                        .child(
                                            button(
                                                "loc-par-inc",
                                                "Batch",
                                                None,
                                                ButtonVariant::Ghost,
                                                false,
                                                th,
                                            )
                                            .child(icon(Icon::Add, 11.5, false, th.subtext1))
                                            .h(th.sz(22.0))
                                            .px(px(7.0))
                                            .text_size(th.sz(11.0))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.tts.config.local_parallel =
                                                    (this.tts.config.local_parallel + 1).min(8);
                                                this.tts.config.save();
                                                cx.notify();
                                            })),
                                        )
                                        .child(pill_badge(
                                            crate::tts_engine::local_server_status_label(),
                                            th.blue,
                                            th.blue_ink,
                                            th.dark,
                                        ))
                                        .child(
                                            button("loc-unload-gpu", "Unload GPU", None, ButtonVariant::Secondary, false, th)
                                                .h(th.sz(22.0))
                                                .px(px(8.0))
                                                .text_size(th.sz(11.0))
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    crate::tts_engine::unload_local_server();
                                                    this.push_toast("Unloaded local Qwen3-TTS GPU server", cx);
                                                })),
                                        ),
                                )
                            }),
                    ),
            )
        })
        .when(src == TtsSource::Azure, |root| {
            root.child(
                card(th)
                    .p(px(16.0))
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(kicker("AZURE AI SPEECH CONFIGURATION", th.muted))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .when(
                                        app.voice_preview_active
                                            .as_deref()
                                            .is_some_and(|id| id.starts_with("azure:")),
                                        |row| {
                                            row.child(pill_badge(
                                                if app.voice_preview_generating {
                                                    "Generating preview…"
                                                } else {
                                                    "Playing preview"
                                                },
                                                th.blue,
                                                th.blue_ink,
                                                th.dark,
                                            ))
                                        },
                                    )
                                    .child(pill_badge(
                                        if cfg.has_azure_key {
                                            "Key stored securely"
                                        } else {
                                            "No key saved"
                                        },
                                        if cfg.has_azure_key {
                                            th.green
                                        } else {
                                            th.surface2
                                        },
                                        if cfg.has_azure_key {
                                            th.green_ink
                                        } else {
                                            th.muted
                                        },
                                        th.dark,
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div().flex_1().min_w_0().child(text_input(&app.azure_key_input, th, window, cx)),
                            )
                            .child(
                                button(
                                    "az-save-key",
                                    "Save key",
                                    None,
                                    ButtonVariant::Primary,
                                    false,
                                    th,
                                )
                                .h(th.sz(30.0))
                                .px(px(10.0))
                                .text_size(th.sz(11.5))
                                .on_click(cx.listener(|this, _, win, cx| {
                                    let k = this.azure_key_input.read(cx).value.trim().to_owned();
                                    if !k.is_empty() {
                                        match this.tts.config.save_azure_key(&k) {
                                            Ok(()) => {
                                                this.azure_key_input
                                                    .update(cx, |i, cx| i.clear(win, cx));
                                                this.push_toast("Azure Speech key saved securely", cx);
                                            }
                                            Err(e) => this.push_toast(e, cx),
                                        }
                                    }
                                })),
                            )
                            .when(cfg.has_azure_key, |row| {
                                row.child(
                                    button(
                                        "az-rm-key",
                                        "Remove",
                                        Some(Icon::Delete),
                                        ButtonVariant::Ghost,
                                        false,
                                        th,
                                    )
                                    .h(th.sz(30.0))
                                    .px(px(8.0))
                                    .text_size(th.sz(11.5))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        match this.tts.config.save_azure_key("") {
                                            Ok(()) => this.push_toast("Azure Speech key removed", cx),
                                            Err(e) => this.push_toast(
                                                format!("Could not remove Azure key: {e}"),
                                                cx,
                                            ),
                                        }
                                    })),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .text_size(th.sz(11.5))
                                    .text_color(th.muted)
                                    .child(format!("Region (current: {})", cfg.region)),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .child(text_input(&app.azure_region_input, th, window, cx)),
                                    )
                                    .child(
                                        button(
                                            "az-save-region",
                                            "Apply region",
                                            None,
                                            ButtonVariant::Secondary,
                                            false,
                                            th,
                                        )
                                        .h(th.sz(30.0))
                                        .px(px(10.0))
                                        .text_size(th.sz(11.5))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            let r = this
                                                .azure_region_input
                                                .read(cx)
                                                .value
                                                .trim()
                                                .to_ascii_lowercase();
                                            if hanstat::tts_core::azure::valid_region(&r) {
                                                this.tts.config.region = r;
                                                this.tts.config.save();
                                                this.reload_cached_azure_voices_for_active_slot();
                                                this.push_toast("Azure region updated", cx);
                                            } else {
                                                this.push_toast(
                                                    "Invalid Azure region (use e.g. eastus, westeurope)",
                                                    cx,
                                                );
                                            }
                                            cx.notify();
                                        })),
                                    ),
                            )
                            .child(region_row),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .text_size(th.sz(11.5))
                                    .text_color(th.muted)
                                    .child(format!(
                                        "{} voice ({})",
                                        slot.label(),
                                        cfg.active_azure_voice()
                                    )),
                            )
                            .child(az_voice_row),
                    )
                    .child({
                        let az_rate = cfg.azure_rate;
                        let mut rate_row = div().flex().flex_wrap().items_center().gap(px(5.0));
                        rate_row = rate_row.child(
                            button(
                                "az-rate-dec",
                                "−5%",
                                None,
                                ButtonVariant::Secondary,
                                false,
                                th,
                            )
                            .h(th.sz(24.0))
                            .px(px(7.0))
                            .text_size(th.sz(11.0))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.tts.config.azure_rate =
                                    (this.tts.config.azure_rate - 5).clamp(-50, 100);
                                this.tts.config.save();
                                cx.notify();
                            })),
                        );
                        for (i, &preset) in [-50, -25, -10, 0, 10, 25, 50, 100].iter().enumerate() {
                            let lbl = if preset == 0 {
                                "0%".to_owned()
                            } else {
                                format!("{preset:+}%")
                            };
                            rate_row = rate_row.child(
                                button(
                                    ("az-rate-p", i),
                                    lbl,
                                    None,
                                    if az_rate == preset {
                                        ButtonVariant::Primary
                                    } else {
                                        ButtonVariant::Secondary
                                    },
                                    false,
                                    th,
                                )
                                .h(th.sz(24.0))
                                .px(px(7.0))
                                .text_size(th.sz(11.0))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.tts.config.azure_rate = preset;
                                    this.tts.config.save();
                                    cx.notify();
                                })),
                            );
                        }
                        rate_row = rate_row.child(
                            button(
                                "az-rate-inc",
                                "+5%",
                                None,
                                ButtonVariant::Secondary,
                                false,
                                th,
                            )
                            .h(th.sz(24.0))
                            .px(px(7.0))
                            .text_size(th.sz(11.0))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.tts.config.azure_rate =
                                    (this.tts.config.azure_rate + 5).clamp(-50, 100);
                                this.tts.config.save();
                                cx.notify();
                            })),
                        );
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .text_size(th.sz(11.5))
                                    .text_color(th.muted)
                                    .child(format!(
                                        "Azure synthesis rate ({:+}% · range −50% to +100%)",
                                        az_rate
                                    )),
                            )
                            .child(rate_row)
                    }),
            )
        })
        .when(src == TtsSource::System, |root| {
            let traditional = slot == VoiceLangSlot::Traditional;
            let matched: Vec<_> = app
                .system_voices_cache
                .iter()
                .filter(|v| {
                    hanstat::tts_core::system::language_matches(&v.language, slot.lang(), traditional)
                })
                .cloned()
                .collect();
            let voices_shown = if matched.is_empty() {
                app.system_voices_cache.clone()
            } else {
                matched
            };
            let cur_sys = cfg.system_voice.clone();
            let mut vrow = div()
                .id("sys-voices-scroll")
                .flex()
                .flex_wrap()
                .gap(px(6.0))
                .max_h(th.sz(220.0))
                .overflow_y_scroll();
            vrow = vrow.child(
                button(
                    "sys-voice-auto",
                    "OS default for language",
                    None,
                    if cur_sys.is_empty() {
                        ButtonVariant::Primary
                    } else {
                        ButtonVariant::Secondary
                    },
                    false,
                    th,
                )
                .h(th.sz(26.0))
                .px(px(9.0))
                .text_size(th.sz(11.0))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.tts.config.source = TtsSource::System;
                    this.tts.config.system_voice.clear();
                    this.tts.config.save();
                    this.preview_selected_voice(cx);
                    cx.notify();
                })),
            );
            for (i, v) in voices_shown.iter().enumerate() {
                let is_sel = cur_sys == v.id || cur_sys == v.name;
                let vid = v.id.clone();
                vrow = vrow.child(
                    button(
                        ("sys-voice", i),
                        v.label(),
                        None,
                        if is_sel {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Secondary
                        },
                        false,
                        th,
                    )
                    .h(th.sz(26.0))
                    .px(px(9.0))
                    .text_size(th.sz(11.0))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.tts.config.source = TtsSource::System;
                        this.tts.config.system_voice = vid.clone();
                        this.tts.config.save();
                        this.preview_selected_voice(cx);
                        cx.notify();
                    })),
                );
            }
            root.child(
                card(th)
                    .p(px(16.0))
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(kicker("SYSTEM / OS OFFLINE TTS", th.muted))
                            .child(
                                button(
                                    "sys-voice-refresh",
                                    "Refresh OS voices",
                                    Some(Icon::Refresh),
                                    ButtonVariant::Ghost,
                                    false,
                                    th,
                                )
                                .h(th.sz(26.0))
                                .px(px(8.0))
                                .text_size(th.sz(11.0))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.system_voices_cache.clear();
                                    this.load_system_voices_async(cx);
                                })),
                            ),
                    )
                    .child(
                        div()
                            .text_size(th.sz(11.5))
                            .text_color(th.muted)
                            .child("Uses installed OS voices completely offline (Windows WinRT OneCore/SAPI, macOS AVSpeech, Linux espeak-ng). Also serves as offline fallback for Anki audio."),
                    )
                    .child(vrow),
            )
        })
}

pub(super) fn render_book_audio_dashboard_modal(
    app: &YeduApp,
    th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> Div {
    let body = if app.audio_dashboard_loading {
        div()
            .py(px(24.0))
            .text_size(th.sz(13.0))
            .text_color(th.muted)
            .child("Scanning cached clips and voice profiles…")
            .into_any_element()
    } else if let Some(info) = &app.audio_dashboard {
        let mb = info.total_bytes as f64 / (1024.0 * 1024.0);
        let pct = if info.total_sentences > 0 {
            ((info.cached_files.min(info.total_sentences) as f64 / info.total_sentences as f64)
                * 100.0)
                .round() as u32
        } else {
            0
        };
        let book_id = info.book_id.clone();
        let book_id_clear = info.book_id.clone();
        let mut prof_col = div().flex().flex_col().gap(px(8.0));
        if info.profiles.is_empty() {
            prof_col = prof_col.child(
                div()
                    .text_size(th.sz(12.0))
                    .text_color(th.muted)
                    .child("No cached TTS voice profiles found for this book yet."),
            );
        } else {
            for (i, p) in info.profiles.iter().enumerate() {
                let p_pct = if p.total_sentences > 0 {
                    ((p.cached_clips as f64 / p.total_sentences as f64) * 100.0).round() as u32
                } else {
                    0
                };
                let bid = book_id.clone();
                let pid = p.profile_id.clone();
                prof_col = prof_col.child(
                    div()
                        .id(("audio-dash-prof", i))
                        .p(px(10.0))
                        .rounded(px(9.0))
                        .bg(if p.preferred {
                            with_alpha(th.teal, 0.14)
                        } else {
                            th.mantle
                        })
                        .border_1()
                        .border_color(if p.preferred { th.teal } else { th.hairline })
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(10.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .text_size(th.sz(12.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(th.text)
                                        .child(p.label.clone()),
                                )
                                .child(div().text_size(th.sz(11.0)).text_color(th.muted).child(
                                    format!(
                                        "{} / {} sentences ({p_pct}%) · {}",
                                        p.cached_clips,
                                        p.total_sentences,
                                        p.ext.to_uppercase()
                                    ),
                                )),
                        )
                        .child(if p.preferred {
                            pill_badge("Active", th.teal, th.teal_ink, th.dark).into_any_element()
                        } else {
                            button(
                                ("audio-dash-use", i),
                                "Use for book",
                                Some(Icon::Confirm),
                                ButtonVariant::Secondary,
                                false,
                                th,
                            )
                            .h(th.sz(26.0))
                            .px(px(10.0))
                            .text_size(th.sz(11.0))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.switch_book_audio_profile(bid.clone(), pid.clone(), cx);
                            }))
                            .into_any_element()
                        }),
                );
            }
        }
        div()
            .p(px(20.0))
            .flex()
            .flex_col()
            .gap(px(14.0))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(10.0))
                    .child(
                        card(th)
                            .flex_1()
                            .min_w(th.sz(140.0))
                            .p(px(12.0))
                            .child(kicker("CACHED CLIPS", th.muted))
                            .child(
                                div()
                                    .text_size(th.sz(18.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(th.text)
                                    .child(format!("{} ({pct}%)", info.cached_files)),
                            ),
                    )
                    .child(
                        card(th)
                            .flex_1()
                            .min_w(th.sz(120.0))
                            .p(px(12.0))
                            .child(kicker("SENTENCES", th.muted))
                            .child(
                                div()
                                    .text_size(th.sz(18.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(th.text)
                                    .child(info.total_sentences.to_string()),
                            ),
                    )
                    .child(
                        card(th)
                            .flex_1()
                            .min_w(th.sz(120.0))
                            .p(px(12.0))
                            .child(kicker("ON DISK", th.muted))
                            .child(
                                div()
                                    .text_size(th.sz(18.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(th.text)
                                    .child(format!("{mb:.1} MB")),
                            ),
                    ),
            )
            .child(kicker("SAVED VOICE PROFILES FOR THIS BOOK", th.muted))
            .child(prof_col)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(10.0))
                    .pt(px(10.0))
                    .border_t_1()
                    .border_color(th.hairline)
                    .child(
                        div()
                            .flex_1()
                            .min_w(th.sz(180.0))
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                toggle_switch("hbook-inc-book", app.hbook_export_include_book, th)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.hbook_export_include_book =
                                            !this.hbook_export_include_book;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(th.sz(12.0))
                                    .text_color(th.text)
                                    .child("Include book file in .hbook export"),
                            ),
                    )
                    .child(
                        div()
                            .ml_auto()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .justify_end()
                            .gap(px(8.0))
                            .child(
                                button(
                                    "audio-dash-hbook",
                                    "Export .hbook…",
                                    Some(Icon::Audiobook),
                                    ButtonVariant::Secondary,
                                    false,
                                    th,
                                )
                                .h(th.sz(30.0))
                                .px(px(12.0))
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        let inc = this.hbook_export_include_book;
                                        this.export_book_hbook(inc, cx);
                                    },
                                )),
                            )
                            .when(info.total_bytes > 0, |row| {
                                row.child(
                                    button(
                                        "audio-dash-clear",
                                        "Clear audio",
                                        Some(Icon::Delete),
                                        ButtonVariant::Danger,
                                        false,
                                        th,
                                    )
                                    .h(th.sz(30.0))
                                    .px(px(12.0))
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            this.clear_book_audio_dashboard(
                                                book_id_clear.clone(),
                                                cx,
                                            );
                                        },
                                    )),
                                )
                            }),
                    ),
            )
            .into_any_element()
    } else {
        div()
            .py(px(20.0))
            .text_size(th.sz(12.5))
            .text_color(th.muted)
            .child("No book open.")
            .into_any_element()
    };

    let title = app
        .audio_dashboard
        .as_ref()
        .map(|d| format!("Book Audio — {}", d.book_title))
        .unwrap_or_else(|| "Book Audio Dashboard".to_owned());

    let close_btn = icon_button("audio-dash-close", Icon::Close, false, None, th)
        .on_click(cx.listener(|this, _, w, cx| this.close_active_modal(Some(w), cx)))
        .into_any_element();

    modal_frame(640.0, None, title, None, close_btn, body, None, th)
}

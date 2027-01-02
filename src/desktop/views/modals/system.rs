//! Settings: Comics, Shortcuts, Storage, System, About and the method.

use super::*;

/// Which engine reads the text in comics, and what each still needs.
pub(super) fn render_settings_comics(
    app: &YeduApp,
    th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> Div {
    use hanstat::ocr::{Choice, Engine};
    let on = app.store.settings.comics;
    let switch = card(th).flex().flex_col().child(setting_row(
        "Comics (Experimental)",
        "Adds a Comics tab for CBZ, CBR and folders of pictures, where you can look up words in the picture. It is new: expect mistakes, and parts that still change.",
        toggle_switch("set-comics", on, th)
            .on_click(cx.listener(|this, _, _, cx| this.switch_comics(cx))),
        th,
    ));
    let page = div().flex().flex_col().gap(px(16.0)).child(switch);
    if !on {
        return page;
    }
    let chosen = app.store.settings.comics_ocr;
    let mut choice = segmented_track(th);
    for (id, label, value) in [
        ("set-ocr-auto", "Automatic", Choice::Automatic),
        ("set-ocr-pp", "PP-OCRv6", Choice::PpOcr),
        ("set-ocr-screen", "Screen AI", Choice::ScreenAi),
    ] {
        choice = choice.child(segmented_item(id, label, chosen == value, th).on_click(
            cx.listener(move |this, _, _, cx| {
                this.store.settings.comics_ocr = value;
                let _ = this.store.settings.save();
                this.comic_engine_changed();
                cx.notify();
            }),
        ));
    }
    let has_ko_ocr = app.has_visible_lang(hanstat_reading_core::lang::Lang::Ko);
    let has_ja_ocr = app.has_visible_lang(hanstat_reading_core::lang::Lang::Ja);
    let mut rows = card(th).flex().flex_col().child(setting_row(
        "Text recognition",
        if has_ko_ocr {
            "Automatic uses Screen AI for Korean and PP-OCRv6 for other languages. If only one is downloaded, it reads everything."
        } else {
            "Automatic picks the best installed offline text recognition engine. If only one is downloaded, it reads everything."
        },
        choice,
        th,
    ));
    let pp_about = match (has_ja_ocr, has_ko_ocr) {
        (true, true) => {
            "Open source, fast on a graphics card. Has its own model for Japanese comics. Korean is less accurate."
        }
        (true, false) => {
            "Open source, fast on a graphics card. Has its own model for Japanese comics."
        }
        (false, true) => "Open source, fast on a graphics card. Korean is less accurate.",
        (false, false) => "Open source, fast on a graphics card. Runs offline.",
    };
    let screen_about = if has_ko_ocr {
        "Best for Korean. Closed source, downloaded from Google. Runs offline and sends nothing."
    } else {
        "Closed source, downloaded from Google. Runs offline and sends nothing."
    };
    for (id, engine, title, about) in [
        ("ocr-get-pp", Engine::PpOcr, "PP-OCRv6", pp_about),
        (
            "ocr-get-screen",
            Engine::ScreenAi,
            "Chrome Screen AI",
            screen_about,
        ),
    ] {
        let control = if !hanstat::ocr::supported(engine) {
            pill_badge("Not available here", th.surface2, th.muted, th.dark).into_any_element()
        } else {
            let missing = hanstat::ocr::missing_for_all(engine);
            match missing.first().copied() {
                None => {
                    pill_badge("Downloaded", th.green, th.green_ink, th.dark).into_any_element()
                }
                Some(_) if app.model_downloading.is_some() => {
                    pill_badge("Downloading…", th.blue, th.blue_ink, th.dark).into_any_element()
                }
                Some(_) => {
                    let size: u64 = missing.iter().map(|m| m.total_size()).sum();
                    button(
                        id,
                        format!("Download {}", fmt_mb(size)),
                        Some(Icon::Download),
                        ButtonVariant::Secondary,
                        false,
                        th,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.download_models_bg(hanstat::ocr::missing_for_all(engine), cx);
                    }))
                    .into_any_element()
                }
            }
        };
        rows = rows.child(setting_row(title, about, control, th));
    }
    let keep = app.store.settings.comics_keep_copies;
    let files = card(th).flex().flex_col().child(setting_row(
        "Keep copies of added comics",
        "Copies every comic you add into 夜读's data folder. Off, 夜读 reads the files where they are.",
        toggle_switch("set-comics-keep", keep, th).on_click(cx.listener(|this, _, _, cx| {
            let keep = &mut this.store.settings.comics_keep_copies;
            *keep = !*keep;
            let _ = this.store.settings.save();
            cx.notify();
        })),
        th,
    ));
    page.child(rows).child(files)
}

pub(super) fn render_settings_shortcuts(
    app: &YeduApp,
    th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> Div {
    let groups = [
        "NAVIGATION & WORKSPACE",
        "READER & TYPOGRAPHY",
        "DICTIONARY, TRANSLATION & READ ALOUD",
        "REVIEW",
    ];
    let review = app.store.settings.review;
    let groups = groups.into_iter().filter(|g| *g != "REVIEW" || review);
    let has_custom = !app.store.settings.shortcuts.is_empty();

    let mut root = div().flex().flex_col().gap(px(14.0)).child(
        div()
            .flex()
            .items_center()
            .justify_between()
            .child(div().text_size(th.sz(12.5)).text_color(th.subtext1).child(
                if app.capturing_shortcut.is_some() {
                    "Press any key combination now (Esc to cancel)…"
                } else {
                    "Click any shortcut badge to rebind it."
                },
            ))
            .when(has_custom, |d| {
                d.child(
                    button(
                        "sc-reset-all",
                        "Reset all to defaults",
                        Some(Icon::Undo),
                        ButtonVariant::Secondary,
                        false,
                        th,
                    )
                    .h(th.sz(26.0))
                    .px(px(10.0))
                    .text_size(th.sz(11.5))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.store.settings.shortcuts.clear();
                        this.capturing_shortcut = None;
                        let _ = this.store.settings.save();
                        crate::sync_backend::touch_sync_settings(&["shortcuts"]);
                        this.push_toast("Reset all shortcuts to defaults", cx);
                    })),
                )
            }),
    );

    for heading in groups {
        let mut c = card(th).flex().flex_col().child(
            div()
                .px(px(16.0))
                .pt(px(12.0))
                .pb(px(6.0))
                .child(kicker(heading, th.muted)),
        );
        for (i, spec) in crate::app::SHORTCUT_SPECS
            .iter()
            .enumerate()
            .filter(|(_, s)| {
                s.group == heading
                    && (s.id != "comics" || app.store.settings.comics)
                    && (s.id != "review" || review)
            })
        {
            let sid = spec.id;
            let capturing = app.capturing_shortcut.as_deref() == Some(sid);
            let combo = app.shortcut_combo(sid);
            let is_custom = app.store.settings.shortcuts.contains_key(sid);
            c = c.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(px(16.0))
                    .py(px(9.0))
                    .border_b_1()
                    .border_color(with_alpha(th.hairline, 0.45))
                    .child(
                        div()
                            .text_size(th.sz(13.0))
                            .text_color(th.text)
                            .child(spec.label),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .when(is_custom, |r| {
                                r.child(
                                    div()
                                        .id(("sc-rst", i))
                                        .px(px(6.0))
                                        .py(px(2.0))
                                        .rounded(px(5.0))
                                        .cursor(CursorStyle::PointingHand)
                                        .text_size(th.sz(11.0))
                                        .text_color(th.muted)
                                        .hover(|s| s.text_color(th.text))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.store.settings.shortcuts.remove(sid);
                                            let _ = this.store.settings.save();
                                            crate::sync_backend::touch_sync_settings(&[
                                                "shortcuts",
                                            ]);
                                            cx.notify();
                                        }))
                                        .child("Reset"),
                                )
                            })
                            .child(
                                div()
                                    .id(("sc-cap", i))
                                    .px(px(9.0))
                                    .py(px(3.0))
                                    .rounded(px(6.0))
                                    .cursor(CursorStyle::PointingHand)
                                    .bg(if capturing {
                                        with_alpha(th.mauve, 0.22)
                                    } else {
                                        th.surface0
                                    })
                                    .border_1()
                                    .border_color(if capturing {
                                        th.mauve
                                    } else if is_custom {
                                        with_alpha(th.blue, 0.55)
                                    } else {
                                        th.hairline
                                    })
                                    .text_size(th.sz(11.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(if capturing {
                                        th.mauve_ink
                                    } else if combo.is_empty() {
                                        th.muted
                                    } else {
                                        th.text
                                    })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.capturing_shortcut = if capturing {
                                            None
                                        } else {
                                            Some(sid.to_owned())
                                        };
                                        cx.notify();
                                    }))
                                    .child(if capturing {
                                        "Press keys…".to_owned()
                                    } else if combo.is_empty() {
                                        "Unbound".to_owned()
                                    } else {
                                        combo
                                    }),
                            ),
                    ),
            );
        }
        root = root.child(c);
    }
    root
}

pub(super) fn render_settings_storage(
    app: &YeduApp,
    th: &YeduTheme,
    window: &gpui::Window,
    cx: &mut Context<YeduApp>,
) -> Div {
    let models = hanstat::models::all();
    let app_dir = hanstat::models::app_dir();
    let app_dir_disp = app_dir.display().to_string();
    let default_app_dir = hanstat::data_dir::default_app_dir();
    let default_dir_tip = format!("Move all data back to {}", default_app_dir.display());
    let is_custom_dir = hanstat::data_dir::is_custom();
    let is_moving_dir = app.data_dir_moving.is_some();
    let cache_dir = hanstat::models::cache_dir();
    let (audio_bytes, audio_files) = audio_cache_bytes();

    // Collapsible groups, in the order of `group_titles`.
    // Keep models for visible languages + any already-cached item so users can inspect/delete downloads.
    let vis_langs = app.visible_languages(&[]);
    let has_latin = app.has_visible_latin();
    let mut grouped: [Vec<(usize, &'static hanstat::models::Model)>; 5] = Default::default();
    for (i, m) in models.into_iter().enumerate() {
        let cached = m.is_cached();
        let g = if let Some(font_spec) = hanstat::models::FONT_DOWNLOADS
            .iter()
            .find(|f| f.model.id == m.id)
        {
            let font_vis = if matches!(
                font_spec.lang,
                hanstat_reading_core::lang::Lang::En
                    | hanstat_reading_core::lang::Lang::De
                    | hanstat_reading_core::lang::Lang::Fr
                    | hanstat_reading_core::lang::Lang::Es
                    | hanstat_reading_core::lang::Lang::Id
            ) {
                has_latin
            } else {
                vis_langs.contains(&font_spec.lang)
            };
            if !cached && !font_vis {
                continue;
            }
            3
        } else if hanstat::models::is_ocr(m) {
            let ocr_vis = match m.id {
                "pp-ocr-manga" => vis_langs.contains(&hanstat_reading_core::lang::Lang::Ja),
                "pp-ocr-korean" => vis_langs.contains(&hanstat_reading_core::lang::Lang::Ko),
                _ => true,
            };
            if !cached && !ocr_vis {
                continue;
            }
            4
        } else if m.id.contains("tts") || m.title.contains("TTS") {
            2
        } else if matches!(m.id, "ltp" | "kiwi" | "sudachi")
            || m.title.contains("LTP")
            || m.title.contains("Kiwi")
            || m.title.contains("Sudachi")
        {
            let seg_lang = if m.id == "ltp" || m.title.contains("LTP") {
                Some(hanstat_reading_core::lang::Lang::Zh)
            } else if m.id == "kiwi" || m.title.contains("Kiwi") {
                Some(hanstat_reading_core::lang::Lang::Ko)
            } else if m.id == "sudachi" || m.title.contains("Sudachi") {
                Some(hanstat_reading_core::lang::Lang::Ja)
            } else {
                None
            };
            if !cached && seg_lang.is_some_and(|l| !vis_langs.contains(&l)) {
                continue;
            }
            0
        } else {
            1
        };
        grouped[g].push((i, m));
    }
    let group_titles = [
        "SEGMENTATION MODELS",
        "LOCAL AI MODELS",
        "LOCAL READ ALOUD (TTS)",
        "DOWNLOADABLE READER FONTS",
        "TEXT RECOGNITION FOR COMICS",
    ];

    let mut mc = card(th).p(px(16.0)).flex().flex_col().gap(px(10.0)).child(
        div()
            .flex()
            .items_center()
            .justify_between()
            .child(kicker("MODELS & DOWNLOADABLE FONTS", th.muted))
            .when_some(app.model_downloading.clone(), |d, name| {
                d.child(pill_badge(
                    format!("Downloading {name}…"),
                    th.blue,
                    th.blue_ink,
                    th.dark,
                ))
            }),
    );

    for (gi, items) in grouped.into_iter().enumerate() {
        // Without Comics only what can be removed again.
        let unused =
            gi == 4 && !app.store.settings.comics && !items.iter().any(|(_, m)| m.is_cached());
        if items.is_empty() || unused {
            continue;
        }
        let open = app.settings_models_open[gi];
        let downloaded_n = items.iter().filter(|(_, m)| m.is_cached()).count();
        let mut section =
            div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .pt(if gi == 0 { px(2.0) } else { px(8.0) })
                .when(gi > 0, |d| {
                    d.border_t_1().border_color(with_alpha(th.hairline, 0.5))
                })
                .child(
                    div()
                        .id(("st-mdl-grp", gi))
                        .flex()
                        .items_center()
                        .justify_between()
                        .py(px(3.0))
                        .cursor(CursorStyle::PointingHand)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.settings_models_open[gi] = !this.settings_models_open[gi];
                            cx.notify();
                        }))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .child(div().text_size(th.sz(11.5)).text_color(th.muted).child(
                                    icon(
                                        if open { Icon::Expand } else { Icon::Next },
                                        12.,
                                        false,
                                        th.muted,
                                    ),
                                ))
                                .child(kicker(
                                    format!("{} ({})", group_titles[gi], items.len()),
                                    th.subtext1,
                                )),
                        )
                        .child(
                            div()
                                .text_size(th.sz(11.0))
                                .text_color(th.muted)
                                .child(format!("{downloaded_n} downloaded")),
                        ),
                );

        if open {
            for (i, m) in items {
                let cached = m.is_cached();
                let sz = m.total_size();
                let downloading_this = app
                    .model_downloading
                    .as_deref()
                    .is_some_and(|n| n == m.title);
                section = section.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(10.0))
                        .px(px(12.0))
                        .py(px(9.0))
                        .rounded(px(8.0))
                        .bg(th.mantle)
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
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(th.text)
                                        .child(m.title),
                                )
                                .child(
                                    div()
                                        .text_size(th.sz(11.5))
                                        .text_color(th.subtext1)
                                        .child(m.description),
                                )
                                .child(
                                    div()
                                        .text_size(th.sz(11.0))
                                        .text_color(th.muted)
                                        .child(format!("{} · {}", fmt_mb(sz), m.licence)),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .child(if cached {
                                    pill_badge("Downloaded", th.green, th.green_ink, th.dark)
                                } else if downloading_this {
                                    pill_badge("Downloading…", th.blue, th.blue_ink, th.dark)
                                } else {
                                    pill_badge("Not downloaded", th.surface2, th.muted, th.dark)
                                })
                                .when(!cached && !downloading_this, |row| {
                                    row.child(
                                        button(
                                            ("mdl-dl", i),
                                            "Download",
                                            Some(Icon::Download),
                                            ButtonVariant::Secondary,
                                            app.model_downloading.is_some(),
                                            th,
                                        )
                                        .h(th.sz(26.0))
                                        .px(px(9.0))
                                        .text_size(th.sz(11.5))
                                        .on_click(
                                            cx.listener(move |this, _, _, cx| {
                                                this.download_model_bg(m, cx);
                                            }),
                                        ),
                                    )
                                })
                                .when(cached, |row| {
                                    row.child(
                                        button(
                                            ("mdl-del", i),
                                            "Delete",
                                            Some(Icon::Delete),
                                            ButtonVariant::Ghost,
                                            false,
                                            th,
                                        )
                                        .h(th.sz(26.0))
                                        .px(px(8.0))
                                        .text_size(th.sz(11.5))
                                        .on_click(
                                            cx.listener(move |this, _, _, cx| {
                                                this.delete_model_now(m, cx);
                                            }),
                                        ),
                                    )
                                }),
                        ),
                );
            }
        }
        mc = mc.child(section);
    }

    let mut data_dir_card = card(th)
        .p(px(16.0))
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(kicker("DATA FOLDER & CACHES", th.muted))
                .child(if is_moving_dir {
                    pill_badge("Moving…", th.blue, th.blue_ink, th.dark)
                } else if is_custom_dir {
                    pill_badge("Custom", th.mauve, th.mauve_ink, th.dark)
                } else {
                    pill_badge("Default", th.surface2, th.muted, th.dark)
                }),
        )
        .child(
            div()
                .text_size(th.sz(12.0))
                .text_color(th.subtext1)
                .child("Where 夜读 stores books, reading stats, dictionaries, models, and caches. Choosing a new folder moves all existing data there."),
        )
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .px(px(12.0))
                .py(px(8.0))
                .rounded(px(8.0))
                .bg(th.mantle)
                .border_1()
                .border_color(with_alpha(th.hairline, 0.7))
                .child(
                    div()
                        .id("st-data-dir-path")
                        .flex_1()
                        .min_w_0()
                        .text_size(th.sz(12.0))
                        .text_color(th.text)
                        .truncate()
                        .tooltip(tip(app_dir_disp.clone(), th.dark))
                        .child(app_dir_disp),
                )
                .child(
                    button(
                        "open-app-dir",
                        "Open folder",
                        Some(Icon::Folder),
                        ButtonVariant::Secondary,
                        is_moving_dir,
                        th,
                    )
                    .h(th.sz(26.0))
                    .px(px(9.0))
                    .text_size(th.sz(11.5))
                    .on_click(cx.listener(move |_, _, _, _| {
                        YeduApp::open_folder_in_os(&app_dir);
                    })),
                ),
        );

    if let Some(moving) = &app.data_dir_moving {
        use hanstat::data_dir::MovePhase;
        let p = &moving.progress;
        let frac = if p.bytes_total > 0 {
            (p.bytes_done as f32 / p.bytes_total as f32).clamp(0.0, 1.0)
        } else if p.files_total > 0 {
            (p.files_done as f32 / p.files_total as f32).clamp(0.0, 1.0)
        } else {
            match p.phase {
                MovePhase::Preparing => 0.05,
                MovePhase::Moving => 0.25,
                MovePhase::UpdatingPaths => 0.85,
                MovePhase::CleaningUp => 0.95,
                MovePhase::Done => 1.0,
            }
        };
        let status_text = match p.phase {
            MovePhase::Preparing => format!("Preparing move to {}…", moving.target.display()),
            MovePhase::Moving => {
                if p.files_total > 0 {
                    format!(
                        "Moving data… {} / {} files ({} / {})",
                        fmt_int(p.files_done),
                        fmt_int(p.files_total),
                        fmt_mb(p.bytes_done),
                        fmt_mb(p.bytes_total),
                    )
                } else {
                    format!("Moving data to {}…", moving.target.display())
                }
            }
            MovePhase::UpdatingPaths => "Updating saved library paths…".to_owned(),
            MovePhase::CleaningUp => "Cleaning up previous data folder…".to_owned(),
            MovePhase::Done => "Reloading workspace…".to_owned(),
        };
        data_dir_card = data_dir_card.child(
            div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .px(px(12.0))
                .py(px(9.0))
                .rounded(px(8.0))
                .bg(with_alpha(th.blue, if th.dark { 0.12 } else { 0.08 }))
                .border_1()
                .border_color(with_alpha(th.blue, 0.30))
                .child(
                    div()
                        .text_size(th.sz(11.5))
                        .text_color(th.text)
                        .child(status_text),
                )
                .child(
                    div()
                        .w_full()
                        .h(px(5.0))
                        .rounded_full()
                        .bg(with_alpha(th.surface2, 0.8))
                        .overflow_hidden()
                        .child(
                            div()
                                .h_full()
                                .w(gpui::relative(frac))
                                .rounded_full()
                                .bg(th.blue),
                        ),
                ),
        );
    }

    if let Some(err) = &app.data_dir_error {
        data_dir_card = data_dir_card.child(
            div()
                .px(px(12.0))
                .py(px(8.0))
                .rounded(px(8.0))
                .bg(with_alpha(th.red, if th.dark { 0.14 } else { 0.09 }))
                .border_1()
                .border_color(with_alpha(th.red, 0.35))
                .text_size(th.sz(11.5))
                .text_color(th.red_ink)
                .child(err.clone()),
        );
    }

    data_dir_card = data_dir_card
        .child(
            div()
                .flex()
                .items_center()
                .flex_wrap()
                .gap(px(8.0))
                .child(
                    button(
                        "sys-choose-data-dir",
                        if is_moving_dir {
                            "Moving data…"
                        } else {
                            "Choose folder…"
                        },
                        Some(Icon::Folder),
                        ButtonVariant::Secondary,
                        is_moving_dir,
                        th,
                    )
                    .h(th.sz(28.0))
                    .px(px(10.0))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.choose_custom_data_dir(cx);
                    })),
                )
                .when(is_custom_dir, |row| {
                    row.child(
                        button(
                            "sys-reset-data-dir",
                            "Reset to default",
                            Some(Icon::Undo),
                            ButtonVariant::Ghost,
                            is_moving_dir,
                            th,
                        )
                        .h(th.sz(28.0))
                        .px(px(10.0))
                        .tooltip(tip(default_dir_tip, th.dark))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.reset_custom_data_dir(cx);
                        })),
                    )
                }),
        )
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .pt(px(6.0))
                .border_t_1()
                .border_color(with_alpha(th.hairline, 0.5))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(th.sz(12.0))
                        .text_color(th.subtext1)
                        .truncate()
                        .child(format!("Cache: {}", cache_dir.display())),
                )
                .child(
                    button(
                        "open-cache-dir",
                        "Open cache",
                        Some(Icon::Folder),
                        ButtonVariant::Secondary,
                        false,
                        th,
                    )
                    .h(th.sz(26.0))
                    .px(px(9.0))
                    .text_size(th.sz(11.5))
                    .on_click(cx.listener(move |_, _, _, _| {
                        YeduApp::open_folder_in_os(&cache_dir);
                    })),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .pt(px(4.0))
                .border_t_1()
                .border_color(with_alpha(th.hairline, 0.5))
                .child(
                    div()
                        .text_size(th.sz(12.0))
                        .text_color(th.subtext1)
                        .child(format!(
                            "Audio clips cache: {} ({} files)",
                            fmt_mb(audio_bytes),
                            fmt_int(audio_files as u64)
                        )),
                )
                .when(audio_files > 0, |row| {
                    row.child(
                        button(
                            "st-clear-audio",
                            "Clear audio cache",
                            Some(Icon::Delete),
                            ButtonVariant::Ghost,
                            false,
                            th,
                        )
                        .h(th.sz(26.0))
                        .px(px(9.0))
                        .text_size(th.sz(11.5))
                        .on_click(cx.listener(|this, _, _, cx| {
                            let n = clear_audio_cache();
                            this.measure_storage(false, cx);
                            this.push_toast(format!("Cleared {n} audio clips"), cx);
                        })),
                    )
                }),
        );

    div()
        .flex()
        .flex_col()
        .gap(px(14.0))
        .child(
            card(th)
                .p(px(16.))
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(kicker("DISK USAGE", th.mauve_ink))
                .when_some(app.storage_usage.as_ref(), |mut d, usage| {
                    for (category, bytes) in &usage.categories {
                        d = d.child(
                            div()
                                .flex()
                                .justify_between()
                                .text_size(th.sz(13.))
                                .text_color(th.text)
                                .child(*category)
                                .child(fmt_mb(*bytes)),
                        );
                    }
                    d.child(div().text_color(th.subtext1).child(format!(
                        "{} total{}",
                        fmt_mb(usage.categories.values().sum()),
                        if usage.incomplete {
                            " · Some folders couldn’t be read"
                        } else {
                            ""
                        }
                    )))
                })
                .child(
                    div()
                        .flex()
                        .gap(px(8.))
                        .child(
                            button(
                                "storage-refresh",
                                if app.storage_busy {
                                    "Measuring…"
                                } else {
                                    "Refresh"
                                },
                                Some(Icon::Refresh),
                                ButtonVariant::Secondary,
                                app.storage_busy || is_moving_dir,
                                th,
                            )
                            .on_click(cx.listener(|app, _, _, cx| app.measure_storage(false, cx))),
                        )
                        .child(
                            button(
                                "clear-analysis-cache",
                                "Clear analysis cache",
                                Some(Icon::Delete),
                                ButtonVariant::Secondary,
                                app.storage_busy
                                    || is_moving_dir
                                    || app.book_analyzing
                                    || app.batch_cancel.is_some(),
                                th,
                            )
                            .on_click(cx.listener(|app, _, _, cx| app.measure_storage(true, cx))),
                        ),
                ),
        )
        .children(render_review_storage_card(app, th, window, cx))
        .child(crate::backup::render(app, th, cx))
        .child(data_dir_card)
        .child(mc)
}

fn render_review_storage_card(
    app: &YeduApp,
    th: &YeduTheme,
    window: &gpui::Window,
    cx: &mut Context<YeduApp>,
) -> Option<Div> {
    let summary = app.review_storage.summary.as_ref();
    let exists = summary.is_some_and(|s| s.exists);
    if !app.store.settings.review && !exists {
        return None;
    }
    let busy = app.review_storage.busy;
    let mut c = card(th)
        .p(px(16.0))
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(kicker("REVIEW STORAGE", th.mauve_ink));

    if let Some(s) = summary {
        c = c
            .child(
                div()
                    .flex()
                    .justify_between()
                    .text_size(th.sz(12.5))
                    .text_color(th.text)
                    .child(format!(
                        "Cards database ({} notes, {} cards, {} reviews)",
                        fmt_int(s.notes as u64),
                        fmt_int(s.cards as u64),
                        fmt_int(s.reviews as u64),
                    ))
                    .child(fmt_mb(s.cards_db_bytes)),
            )
            .child(
                div()
                    .flex()
                    .justify_between()
                    .text_size(th.sz(12.5))
                    .text_color(th.text)
                    .child(format!(
                        "Card pictures and audio ({} {})",
                        fmt_int(s.media_files as u64),
                        if s.media_files == 1 { "file" } else { "files" },
                    ))
                    .child(fmt_mb(s.media_bytes)),
            )
            .child(
                div()
                    .flex()
                    .justify_between()
                    .text_size(th.sz(12.5))
                    .text_color(th.text)
                    .child(format!(
                        "Automatic backups ({} {}, up to 7 daily + 7 pre-import)",
                        fmt_int(s.backup_files as u64),
                        if s.backup_files == 1 {
                            "copy"
                        } else {
                            "copies"
                        },
                    ))
                    .child(fmt_mb(s.backup_bytes)),
            );
    } else {
        c = c.child(
            div()
                .text_size(th.sz(12.0))
                .text_color(th.muted)
                .child("Measuring review storage…"),
        );
    }

    let unused_n = app.review_storage.unused.map_or(0, |u| u.files);
    let mut actions = div().flex().flex_wrap().gap(px(8.0)).child(
        button(
            "review-find-unused",
            if busy {
                "Working…"
            } else {
                "Find unused media"
            },
            Some(Icon::Find),
            ButtonVariant::Secondary,
            busy,
            th,
        )
        .on_click(cx.listener(|this, _, _, cx| this.find_unused_review_media(cx))),
    );
    if unused_n > 0 {
        actions = actions.child(
            button(
                "review-remove-unused",
                format!("Remove {unused_n} unused"),
                Some(Icon::Delete),
                ButtonVariant::Secondary,
                busy,
                th,
            )
            .on_click(cx.listener(|this, _, _, cx| this.remove_unused_review_media(cx))),
        );
    }
    let backup_n = summary.map_or(0, |s| s.backup_files);
    if backup_n > 0 {
        actions = actions.child(
            button(
                "review-backups-toggle",
                if app.review_storage.backups_open {
                    "Hide backups"
                } else {
                    "Restore backup…"
                },
                Some(Icon::Restore),
                ButtonVariant::Secondary,
                busy,
                th,
            )
            .on_click(cx.listener(|this, _, _, cx| this.toggle_review_backups(cx))),
        );
    }
    if exists {
        actions = actions.child(
            button(
                "review-delete-open",
                if app.review_storage.delete_open {
                    "Cancel deletion"
                } else {
                    "Delete all review data…"
                },
                Some(Icon::Delete),
                ButtonVariant::Danger,
                busy,
                th,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.review_storage.delete_open = !this.review_storage.delete_open;
                if this.review_storage.delete_open && this.review_storage.delete_input.is_none() {
                    let inp = cx.new(|cx| {
                        crate::text_input::TextInput::new("Type DELETE to confirm", None, cx)
                    });
                    this.review_storage.delete_input = Some(inp);
                }
                cx.notify();
            })),
        );
    }
    c = c.child(actions);

    if app.review_storage.backups_open {
        let mut blist = div()
            .p(px(10.0))
            .rounded(px(8.0))
            .bg(th.mantle)
            .border_1()
            .border_color(th.card_border)
            .flex()
            .flex_col()
            .gap(px(6.0));
        if app.review_storage.backups.is_empty() {
            blist = blist.child(
                div()
                    .text_size(th.sz(12.0))
                    .text_color(th.muted)
                    .child("No automatic backups found."),
            );
        } else {
            for (i, copy) in app.review_storage.backups.iter().enumerate() {
                let p = copy.path.clone();
                let armed = app.review_storage.restore_confirm.as_ref() == Some(&copy.path);
                let dt = jiff::Timestamp::from_millisecond(copy.at)
                    .map(|ts| {
                        ts.to_zoned(jiff::tz::TimeZone::system())
                            .strftime("%Y-%m-%d %H:%M")
                            .to_string()
                    })
                    .unwrap_or_else(|_| "Unknown date".into());
                let kind_lbl = match copy.why.as_str() {
                    "daily" => "Daily copy",
                    "import" => "Before import",
                    "restore" => "Before restore",
                    other => other,
                };
                blist = blist.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(
                            div()
                                .text_size(th.sz(12.0))
                                .text_color(th.text)
                                .child(format!("{dt} · {kind_lbl} ({})", fmt_mb(copy.size))),
                        )
                        .child(
                            button(
                                ("review-restore-copy", i),
                                if armed { "Confirm restore" } else { "Restore" },
                                Some(Icon::Restore),
                                if armed {
                                    ButtonVariant::Primary
                                } else {
                                    ButtonVariant::Secondary
                                },
                                busy,
                                th,
                            )
                            .h(th.sz(26.0))
                            .px(px(10.0))
                            .text_size(th.sz(11.5))
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    if armed {
                                        this.restore_review_backup(p.clone(), cx);
                                    } else {
                                        this.review_storage.restore_confirm = Some(p.clone());
                                        cx.notify();
                                    }
                                },
                            )),
                        ),
                );
            }
        }
        c = c.child(blist);
    }

    if app.review_storage.delete_open {
        let ready = app
            .review_storage
            .delete_input
            .as_ref()
            .is_some_and(|i| i.read(cx).value.trim() == "DELETE");
        let mut confirm_box = div()
            .p(px(12.0))
            .rounded(px(8.0))
            .bg(with_alpha(th.red, if th.dark { 0.14 } else { 0.08 }))
            .border_1()
            .border_color(with_alpha(th.red, 0.40))
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(
                div()
                    .text_size(th.sz(12.0))
                    .text_color(th.red_ink)
                    .child("This permanently removes all flashcards, review history, card media, and automatic review backups from this device. Type DELETE to confirm."),
            );
        if let Some(inp) = &app.review_storage.delete_input {
            confirm_box = confirm_box.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .w(th.sz(220.0))
                            .max_w_full()
                            .child(crate::components::text_input(inp, th, window, cx)),
                    )
                    .child(
                        button(
                            "review-delete-confirm",
                            "Delete everything",
                            Some(Icon::Delete),
                            ButtonVariant::Danger,
                            !ready || busy,
                            th,
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.delete_all_review_data(cx))),
                    ),
            );
        }
        c = c.child(confirm_box);
    }

    if let Some(msg) = &app.review_storage.message {
        c = c.child(
            div()
                .text_size(th.sz(12.0))
                .text_color(th.subtext1)
                .child(msg.clone()),
        );
    }
    Some(c)
}

pub(super) fn render_settings_system(
    app: &YeduApp,
    th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> Div {
    let db_conn = is_dropbox_connected();
    let lan_peers = app
        .lan_server
        .as_ref()
        .map(|s| s.paired_peers().len())
        .unwrap_or(0);

    let mut studied_pills = div().flex().flex_wrap().gap(px(6.0));
    for &l in &Lang::ALL {
        let on = app.store.settings.studied_languages.contains(&l);
        studied_pills = studied_pills.child(
            button(
                ("sys-studied-lang", l as usize),
                format!("{} {}", l.spec().native, l.name()),
                if on { Some(Icon::Confirm) } else { None },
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
                if let Some(pos) = this
                    .store
                    .settings
                    .studied_languages
                    .iter()
                    .position(|&x| x == l)
                {
                    this.store.settings.studied_languages.remove(pos);
                } else {
                    this.store.settings.add_studied_language(l);
                }
                let lang_changed = this.clamp_language_selections();
                let _ = this.store.settings.save();
                crate::sync_backend::touch_sync_settings(&["studied_languages"]);
                if lang_changed {
                    this.trigger_library_recompute(cx);
                }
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
                .p(px(16.0))
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(kicker("STUDIED LANGUAGES & SETUP", th.muted))
                .child(
                    div()
                        .text_size(th.sz(12.0))
                        .text_color(th.muted)
                        .child("Controls which languages appear across the app (synced across devices)."),
                )
                .child(studied_pills)
                .child(divider_h(th))
                .child(setting_row(
                    "Setup wizard",
                    "Choose languages, download models, starter dictionaries, and fonts, or configure Anki & Sync",
                    button(
                        "sys-run-wizard",
                        "Run setup wizard…",
                        Some(Icon::Setup),
                        ButtonVariant::Secondary,
                        false,
                        th,
                    )
                    .h(th.sz(28.0))
                    .px(px(10.0))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.open_setup_wizard(crate::views::wizard::WizardMode::Rerun, cx);
                    })),
                    th,
                )),
        )
        .child(
            card(th)
                .flex()
                .flex_col()
                .child(setting_row(
                    "Phones on Wi-Fi",
                    format!(
                        "{} paired {} · Syncs with 夜读 on Android over Wi-Fi",
                        lan_peers,
                        if lan_peers == 1 { "phone" } else { "phones" }
                    ),
                    button(
                        "sys-open-lan",
                        "Sync with a phone…",
                        Some(Icon::LocalLink),
                        ButtonVariant::Secondary,
                        false,
                        th,
                    )
                    .h(th.sz(28.0))
                    .px(px(10.0))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.open_sync_modal(SyncTab::AndroidLan, cx);
                    })),
                    th,
                ))
                .child(setting_row(
                    "Dropbox",
                    if db_conn {
                        "Connected"
                    } else {
                        "Syncs all your devices, also when this computer is off"
                    },
                    button(
                        "sys-open-db",
                        if db_conn {
                            "Manage Dropbox…"
                        } else {
                            "Connect Dropbox…"
                        },
                        Some(Icon::Cloud),
                        ButtonVariant::Secondary,
                        false,
                        th,
                    )
                    .h(th.sz(28.0))
                    .px(px(10.0))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.open_sync_modal(SyncTab::Dropbox, cx);
                    })),
                    th,
                ))
                .when(
                    app.has_visible_lang(hanstat_reading_core::lang::Lang::Zh)
                        || app.store.settings.duchinese.enabled,
                    |d| {
                        d.child(setting_row(
                            "Enable DuChinese integration",
                            "Browse the DuChinese graded catalogue and import stories offline",
                            toggle_switch("set-du-on", app.store.settings.duchinese.enabled, th)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    let next = !this.store.settings.duchinese.enabled;
                                    this.set_duchinese_enabled(next, cx);
                                })),
                            th,
                        ))
                    },
                ),
        )
        .child(
            card(th).flex().flex_col().child(setting_row(
                "Diagnostics",
                "Copy OS, version, and workspace summary for bug reports",
                button(
                    "sys-copy-diag",
                    "Copy system info",
                    Some(Icon::Copy),
                    ButtonVariant::Secondary,
                    false,
                    th,
                )
                .h(th.sz(28.0))
                .px(px(10.0))
                .on_click(cx.listener(|this, _, _, cx| {
                    let info = format!(
                        "夜读 v{}\nOS: {} {}\nBooks: {}\nKnown words: {}\nApp dir: {}",
                        hanstat::update::version_string(),
                        std::env::consts::OS,
                        std::env::consts::ARCH,
                        this.store.books.len(),
                        this.store.known_words_total,
                        hanstat::models::app_dir().display()
                    );
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(info));
                    this.push_toast("Copied diagnostics to clipboard", cx);
                })),
                th,
            )),
        )
        .child(card(th).p(px(16.)).flex().flex_col().gap(px(10.))
            .child(kicker("LAST CRASH", th.mauve_ink))
            .when(app.crash_report.is_none(), |d| d.child(div().text_color(th.muted).child("No crash report saved.")))
            .when_some(app.crash_report.as_ref(), |d, report| {
                d.child(div().flex().gap(px(8.))
                    .child(button("view-crash", if app.show_crash {"Hide report"} else {"View report"}, Some(if app.show_crash { Icon::Conceal } else { Icon::Reveal }), ButtonVariant::Secondary, false, th)
                        .on_click(cx.listener(|app,_,_,cx| {app.show_crash = !app.show_crash; cx.notify();})))
                    .child(button("copy-crash","Copy report",Some(Icon::Copy),ButtonVariant::Secondary,false,th)
                        .on_click(cx.listener(|app,_,_,cx| {
                            if let Some(text) = app.crash_report.clone() {
                                cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
                                app.push_toast("Crash report copied",cx);
                            }
                        })))
                    .child(button("clear-crash","Clear",Some(Icon::Delete),ButtonVariant::Ghost,false,th)
                        .on_click(cx.listener(|app,_,_,cx| {
                            match crate::diagnostics::clear_crash() {
                                Ok(()) => { app.crash_report = None; app.show_crash = false; cx.notify(); },
                                Err(e) => app.push_toast(e.to_string(),cx),
                            }
                        }))))
                    .when(app.show_crash, |d| d.child(div().text_color(th.subtext1).text_size(th.sz(12.)).child(report.clone())))
            }))
}

pub(super) fn render_settings_about(
    app: &YeduApp,
    th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> Div {
    let tab = app.settings_about_tab;
    let tabs = segmented_track(th)
        .child(
            segmented_item(
                "about-tab-upd",
                "About & updates",
                tab == AboutTab::Updates,
                th,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.settings_about_tab = AboutTab::Updates;
                cx.notify();
            })),
        )
        .child(
            segmented_item(
                "about-tab-how",
                "How analysis works",
                tab == AboutTab::HowItWorks,
                th,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.settings_about_tab = AboutTab::HowItWorks;
                cx.notify();
            })),
        );

    if tab == AboutTab::HowItWorks {
        return div()
            .flex()
            .flex_col()
            .gap(px(14.0))
            .child(div().flex().child(tabs))
            .child(render_settings_method(th));
    }

    let ver = hanstat::update::version_string();
    div()
        .flex()
        .flex_col()
        .gap(px(14.0))
        .child(div().flex().child(tabs))
        .child(
            card(th)
                .p(px(20.0))
                .flex()
                .flex_col()
                .gap(px(12.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .flex_wrap()
                        .gap(px(8.0))
                        .child(
                            div()
                                .text_size(th.sz(16.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(th.text)
                                .child(format!("夜读 (Yedu) · v{ver}")),
                        )
                        .when_some(app.installed_update.clone(), |row, (_, tag)| {
                            row.child(
                                div()
                                    .px(px(8.0))
                                    .py(px(2.0))
                                    .rounded_full()
                                    .bg(with_alpha(th.green, 0.18))
                                    .border_1()
                                    .border_color(with_alpha(th.green, 0.42))
                                    .text_size(th.sz(11.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(th.green_ink)
                                    .child(format!(
                                        "{} ready — restart to apply",
                                        crate::app::format_update_tag(&tag)
                                    )),
                            )
                        })
                        .when(app.installed_update.is_none(), |row| {
                            row.when_some(app.pending_update.clone(), |row, rel| {
                                row.child(
                                    div()
                                        .px(px(8.0))
                                        .py(px(2.0))
                                        .rounded_full()
                                        .bg(with_alpha(th.blue, 0.16))
                                        .border_1()
                                        .border_color(with_alpha(th.blue, 0.40))
                                        .text_size(th.sz(11.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(th.blue_ink)
                                        .child(format!(
                                            "{} available",
                                            crate::app::format_update_tag(&rel.tag)
                                        )),
                                )
                            })
                        }),
                )
                .child(
                    div()
                        .w_full()
                        .text_size(th.sz(13.0))
                        .line_height(th.sz(20.0))
                        .text_color(th.subtext1)
                        .child("Reading and vocabulary analysis for Chinese, Korean, Japanese, English, German, French, Spanish, and Indonesian EPUB and TXT books, with Anki integration, popup dictionaries, Read aloud, and Android companion sync."),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(8.0))
                        .pt(px(4.0))
                        .child(
                            button(
                                "about-check-upd",
                                if app.update_checking {
                                    "Checking…"
                                } else {
                                    "Check for updates"
                                },
                                Some(Icon::Refresh),
                                if app.pending_update.is_some() || app.installed_update.is_some() {
                                    ButtonVariant::Secondary
                                } else {
                                    ButtonVariant::Primary
                                },
                                app.update_checking || app.update_installing,
                                th,
                            )
                            .h(th.sz(30.0))
                            .px(px(12.0))
                            .when(!app.update_checking && !app.update_installing, |b| {
                                b.on_click(cx.listener(|this, _, _, cx| {
                                    this.check_for_updates_bg(cx);
                                }))
                            }),
                        )
                        .when_some(app.installed_update.clone(), |row, (_, tag)| {
                            row.child(
                                button(
                                    "about-restart-upd",
                                    format!(
                                        "Restart to {}",
                                        crate::app::format_update_tag(&tag)
                                    ),
                                    Some(Icon::Refresh),
                                    ButtonVariant::Primary,
                                    false,
                                    th,
                                )
                                .h(th.sz(30.0))
                                .px(px(12.0))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.restart_app(window, cx);
                                })),
                            )
                        })
                        .when_some(app.pending_update.clone(), |row, rel| {
                            let can_install = hanstat::update::disabled_reason().is_none();
                            let vtag = crate::app::format_update_tag(&rel.tag);
                            if can_install {
                                let primary_label = if app.update_installing {
                                    if app.update_restart_after {
                                        format!("Installing {vtag}…")
                                    } else {
                                        "Restart when ready".to_owned()
                                    }
                                } else if app.update_ready {
                                    format!("Restart to update ({vtag})")
                                } else {
                                    format!("Install & restart ({vtag})")
                                };
                                row.child(
                                    button(
                                        "about-install-restart-upd",
                                        primary_label,
                                        Some(if app.update_installing {
                                            Icon::Refresh
                                        } else {
                                            Icon::Download
                                        }),
                                        ButtonVariant::Primary,
                                        app.update_installing && app.update_restart_after,
                                        th,
                                    )
                                    .h(th.sz(30.0))
                                    .px(px(12.0))
                                    .when(!(app.update_installing && app.update_restart_after), |b| {
                                        b.on_click(cx.listener(|this, _, _, cx| {
                                            this.install_pending_update_bg(true, cx);
                                        }))
                                    }),
                                )
                                .when(!app.update_installing, |row| {
                                    row.child(
                                        button(
                                            "about-install-upd",
                                            "Install without restarting",
                                            Some(Icon::Download),
                                            ButtonVariant::Secondary,
                                            false,
                                            th,
                                        )
                                        .h(th.sz(30.0))
                                        .px(px(12.0))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.install_pending_update_bg(false, cx);
                                        })),
                                    )
                                })
                            } else {
                                row.child(
                                    button(
                                        "about-open-rel",
                                        "Open Releases page",
                                        Some(Icon::GoToSource),
                                        ButtonVariant::Primary,
                                        false,
                                        th,
                                    )
                                    .h(th.sz(30.0))
                                    .px(px(12.0))
                                    .on_click(cx.listener(|_, _, _, cx| {
                                        cx.open_url(hanstat::update::RELEASES_PAGE);
                                    })),
                                )
                            }
                        })
                        .child(
                            button(
                                "about-whats-new",
                                "What's new / Changelog",
                                Some(Icon::WhatsNew),
                                ButtonVariant::Secondary,
                                false,
                                th,
                            )
                            .h(th.sz(30.0))
                            .px(px(12.0))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.open_whats_new(cx);
                            })),
                        )
                        .child(
                            button(
                                "about-website",
                                "Website",
                                Some(Icon::Website),
                                ButtonVariant::Secondary,
                                false,
                                th,
                            )
                            .h(th.sz(30.0))
                            .px(px(12.0))
                            .on_click(cx.listener(|_, _, _, cx| {
                                cx.open_url(hanstat::update::WEBSITE);
                            })),
                        ),
                )
                .when_some(app.update_status.clone(), |d, st| {
                    d.child(
                        div()
                            .w_full()
                            .p(px(10.0))
                            .rounded(px(8.0))
                            .bg(th.mantle)
                            .text_size(th.sz(12.5))
                            .text_color(th.subtext1)
                            .child(st),
                    )
                }),
        )
        .child({
            let auto_upd = hanstat::update::Settings::load().auto_update;
            card(th).flex().flex_col().child(setting_row(
                "Check for updates automatically on launch",
                "Look for new releases when 夜读 starts. Small updates are downloaded by themselves, except on a metered connection",
                toggle_switch("about-auto-upd", auto_upd, th).on_click(cx.listener(
                    |this, _, _, cx| {
                        let mut s = hanstat::update::Settings::load();
                        s.auto_update = !s.auto_update;
                        let on = s.auto_update;
                        let _ = s.save();
                        this.push_toast(
                            if on {
                                "Automatic update checks enabled"
                            } else {
                                "Automatic update checks disabled"
                            },
                            cx,
                        );
                        cx.notify();
                    },
                )),
                th,
            ))
        })
        .child(card(th).p(px(16.)).flex().flex_col().gap(px(10.))
            .child(kicker("OPEN-SOURCE LICENCES & ACKNOWLEDGEMENTS", th.mauve_ink))
            .child(div().text_color(th.text).text_size(th.sz(13.)).child(
                "夜读 is available under MIT or Apache 2.0, with separate terms for artwork and bundled data. Thanks to the GPUI, Kiwi, Sudachi, OpenCC, EDRDG, CC-CEDICT and Yomitan communities, and the creators of our fonts, icons and reading materials."))
            .child(div().flex().flex_wrap().gap(px(6.)).children([
                ("MIT","LICENSE-MIT"), ("Apache 2.0","LICENSE-APACHE"), ("Data notices","data"),
                ("Fonts and icons","assets/fonts"), ("GPUI","third_party/gpui/LICENSE-APACHE"), ("Credits","README.md#licence")
            ].into_iter().enumerate().map(|(i,(label,path))| {
                let kind = if path.contains('.') || path.contains("LICENSE") {"blob"} else {"tree"};
                let url = format!("https://github.com/caocaochan/hanstat/{kind}/HEAD/{path}");
                button(("licence",i),label,None,ButtonVariant::Secondary,false,th)
                    .child(icon(Icon::GoToSource, 11.5, false, th.text))
                    .on_click(cx.listener(move |_,_,_,cx|cx.open_url(&url)))
            }))))
}

pub(super) fn render_settings_method(th: &YeduTheme) -> Div {
    let sections: &[(&str, &str)] = &[
        (
            "1. Chinese Segmentation (LTP & Jieba)",
            "Chinese EPUB and TXT books are segmented with LTP (Simplified and Traditional alike) plus curated modern word lists so idioms stay intact and glued words split cleanly. You can also switch any book to Jieba in Book Analysis.",
        ),
        (
            "2. Automatic Character Name Discovery",
            "Repeated novel-specific character names and terms are detected automatically (and optionally verified by local Qwen3.5-4B) so unknown protagonist names do not artificially inflate a book's difficulty score.",
        ),
        (
            "3. Korean, Japanese & European Analysis",
            "Korean uses Kiwi CoNg (matched against NIKL 1–6), Japanese uses Sudachi (matched against JLPT N5–N1 and kanji grades), and English, German, French, Spanish, and Indonesian use language-aware deinflection matched against CEFR A1–C2.",
        ),
        (
            "4. Five Known-Vocabulary Sources",
            "Known words combine your Anki collection (Mature, Young, Learning, or FSRS stability), curriculum levels (HSK / TOCFL / NIKL / JLPT / CEFR), imported word lists, manually marked words, and frequent words learned from books you've marked read.",
        ),
        (
            "5. Difficulty Bands & Prose Style",
            "Difficulty bands (Very Easy through Very Hard) reflect your running-word coverage on non-name vocabulary, optionally blended with local Qwen3.5-4B writing-style ratings on a 1–9 plain-to-classical scale.",
        ),
        (
            "6. Reading Path Optimisation",
            "Beam search orders your unread Library so words learned in earlier books lower the step up to later ones — respecting multi-volume series order and letting you optimise for the smallest hardest jump or fewest total words.",
        ),
        (
            "7. Reading Speed, Goals & Privacy",
            "All analysis, dictionaries, local Qwen3-TTS voices, and reading statistics stay locally in your 夜读 data folder. Reading speed is measured from real Reader pages (with backtracking protection) and synced only when you enable Android LAN or Dropbox.",
        ),
    ];

    let mut root = div().flex().flex_col().gap(px(10.0));
    for &(title, body) in sections {
        root = root.child(
            card(th)
                .w_full()
                .min_w_0()
                .p(px(16.0))
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(
                    div()
                        .w_full()
                        .text_size(th.sz(13.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(th.mauve_ink)
                        .child(title),
                )
                .child(
                    div()
                        .w_full()
                        .text_size(th.sz(12.5))
                        .line_height(th.sz(19.0))
                        .text_color(th.subtext1)
                        .child(body),
                ),
        );
    }
    root
}

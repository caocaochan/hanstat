//! Settings: Analysis and Reading path, and the options of a book.

use super::*;

pub(super) static STYLE_STORE_CACHE: std::sync::Mutex<
    Option<(std::time::Instant, std::sync::Arc<hanstat::style::Store>)>,
> = std::sync::Mutex::new(None);

pub fn invalidate_style_store_cache() {
    if let Ok(mut g) = STYLE_STORE_CACHE.lock() {
        *g = None;
    }
}

pub(super) fn cached_style_store() -> std::sync::Arc<hanstat::style::Store> {
    if let Ok(g) = STYLE_STORE_CACHE.lock()
        && let Some((ts, store)) = g.as_ref()
        && ts.elapsed() < std::time::Duration::from_secs(5)
    {
        return std::sync::Arc::clone(store);
    }
    let (loaded, _) = hanstat::style::Store::load();
    let arc = std::sync::Arc::new(loaded);
    if let Ok(mut g) = STYLE_STORE_CACHE.lock() {
        *g = Some((std::time::Instant::now(), std::sync::Arc::clone(&arc)));
    }
    arc
}

pub(super) fn render_settings_analysis(
    app: &YeduApp,
    th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> Div {
    let style_store = cached_style_store();
    let rated = app
        .store
        .books
        .iter()
        .filter(|b| style_store.get_for(&b.id, b.lang).is_some())
        .count();
    let total_books = app.store.books.len();
    let weight = app.store.settings.style_weight;

    let unrated = total_books.saturating_sub(rated);
    let rating_active = app.style_rater.is_some();
    let seg_cur = app.default_segmenter;

    let has_zh = app.has_visible_lang(hanstat_reading_core::lang::Lang::Zh);
    let analysis_langs: Vec<hanstat_reading_core::lang::Lang> = [
        hanstat_reading_core::lang::Lang::Zh,
        hanstat_reading_core::lang::Lang::Ko,
        hanstat_reading_core::lang::Lang::Ja,
    ]
    .into_iter()
    .filter(|&l| {
        app.has_visible_lang(l)
            || hanstat::models::analysis_model_for(l).is_some_and(|m| m.is_cached())
    })
    .collect();

    div()
        .flex()
        .flex_col()
        .gap(px(16.0))
        .child(
            card(th)
                .flex()
                .flex_col()
                .when(has_zh, |d| {
                    d.child(setting_row(
                        "Chinese segmenter",
                        "Auto uses LTP when downloaded, else built-in Jieba",
                        segmented_track(th)
                            .child(
                                segmented_item(
                                    "set-seg-auto",
                                    "Auto",
                                    seg_cur == hanstat::segment::SegmenterKind::Auto,
                                    th,
                                )
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.default_segmenter =
                                        hanstat::segment::SegmenterKind::Auto;
                                    this.store
                                        .settings
                                        .set_segmenter_kind(this.default_segmenter);
                                    let _ = this.store.settings.save();
                                    cx.notify();
                                })),
                            )
                            .child(
                                segmented_item(
                                    "set-seg-ltp",
                                    "LTP",
                                    seg_cur == hanstat::segment::SegmenterKind::Ltp,
                                    th,
                                )
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.default_segmenter =
                                        hanstat::segment::SegmenterKind::Ltp;
                                    this.store
                                        .settings
                                        .set_segmenter_kind(this.default_segmenter);
                                    let _ = this.store.settings.save();
                                    cx.notify();
                                })),
                            )
                            .child(
                                segmented_item(
                                    "set-seg-jieba",
                                    "Jieba",
                                    seg_cur == hanstat::segment::SegmenterKind::Jieba,
                                    th,
                                )
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.default_segmenter =
                                        hanstat::segment::SegmenterKind::Jieba;
                                    this.store
                                        .settings
                                        .set_segmenter_kind(this.default_segmenter);
                                    let _ = this.store.settings.save();
                                    cx.notify();
                                })),
                            ),
                        th,
                    ))
                })
            .child(setting_row(
                "Leave out single-occurrence words",
                "Exclude words that appear only once in a book from known-word coverage and reading path",
                toggle_switch("set-hapax", app.store.settings.skip_hapax, th).on_click(
                    cx.listener(|this, _, _, cx| {
                        this.store.settings.skip_hapax = !this.store.settings.skip_hapax;
                        let _ = this.store.settings.save();
                        crate::sync_backend::touch_sync_settings(&["skip_hapax"]);
                        if let Some(a) = &mut this.full_analysis {
                            let entry = crate::stats_engine::rebuild_book_report(
                                a,
                                this.default_segmenter,
                                &this.store.settings,
                                &this.store.known,
                            );
                            let _ = this.store.refresh_analysed(entry);
                            this.store.rebuild_books_from_history();
                        }
                        this.auto_refresh_done_key = None;
                        this.trigger_library_recompute(cx);
                    }),
                ),
                th,
            ))
            .child(setting_row(
                "Rate writing style with local AI",
                format!(
                    "Use Qwen3.5-4B via llama.cpp to score prose difficulty ({rated} / {total_books} books rated)"
                ),
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .when(rating_active, |r| {
                        r.child(
                            button(
                                "style-stop-btn",
                                "Stop rating",
                                Some(Icon::Stop),
                                ButtonVariant::Danger,
                                false,
                                th,
                            )
                            .h(th.sz(26.0))
                            .px(px(9.0))
                            .text_size(th.sz(11.5))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.stop_style_rating(cx);
                            })),
                        )
                    })
                    .when(!rating_active && unrated > 0, |r| {
                        r.child(
                            button(
                                "style-rate-now",
                                format!("Rate {unrated} book(s)"),
                                Some(Icon::Rating),
                                ButtonVariant::Secondary,
                                false,
                                th,
                            )
                            .h(th.sz(26.0))
                            .px(px(9.0))
                            .text_size(th.sz(11.5))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.start_style_rating_bg(cx);
                            })),
                        )
                    })
                    .child(
                        toggle_switch("set-style", app.store.settings.writing_style, th).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.store.settings.writing_style =
                                    !this.store.settings.writing_style;
                                let _ = this.store.settings.save();
                                if this.store.settings.writing_style {
                                    this.start_style_rating_bg(cx);
                                } else {
                                    this.stop_style_rating(cx);
                                }
                                this.trigger_library_recompute(cx);
                            }),
                        ),
                    ),
                th,
            ))
            .when_some(app.style_rater_status.clone(), |d, st| {
                d.child(
                    div()
                        .px(px(16.0))
                        .py(px(8.0))
                        .bg(with_alpha(th.blue, if th.dark { 0.14 } else { 0.10 }))
                        .border_b_1()
                        .border_color(with_alpha(th.hairline, 0.5))
                        .text_size(th.sz(12.0))
                        .text_color(th.blue_ink)
                        .child(st),
                )
            })
            .when(app.store.settings.writing_style, |c| {
                c.child(setting_row(
                "Writing-style weight in difficulty",
                "How strongly prose style shifts difficulty bands alongside vocabulary coverage",
                segmented_track(th)
                    .child(
                        segmented_item("sw-0", "0%", weight < 0.1, th).on_click(cx.listener(
                            |this, _, _, cx| {
                                this.store.settings.style_weight = 0.0;
                                let _ = this.store.settings.save();
                                this.trigger_library_recompute(cx);
                            },
                        )),
                    )
                    .child(
                        segmented_item("sw-1", "0.5×", (weight - 0.5).abs() < 0.25, th).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.store.settings.style_weight = 0.5;
                                let _ = this.store.settings.save();
                                this.trigger_library_recompute(cx);
                            }),
                        ),
                    )
                    .child(
                        segmented_item("sw-2", "1.0×", (weight - 1.0).abs() < 0.25, th).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.store.settings.style_weight = 1.0;
                                let _ = this.store.settings.save();
                                this.trigger_library_recompute(cx);
                            }),
                        ),
                    )
                    .child(
                        segmented_item("sw-3", "1.5×", weight >= 1.25, th).on_click(cx.listener(
                            |this, _, _, cx| {
                                this.store.settings.style_weight = 1.5;
                                let _ = this.store.settings.save();
                                this.trigger_library_recompute(cx);
                            },
                        )),
                    ),
                th,
                ))
            })
            .child(setting_row(
                "Review names with local LLM",
                "Confirm discovered book-specific character names with Qwen3.5-4B",
                toggle_switch("set-seg-llm", app.store.settings.llm_segmentation, th).on_click(
                    cx.listener(|this, _, _, cx| {
                        this.store.settings.llm_segmentation =
                            !this.store.settings.llm_segmentation;
                        let _ = this.store.settings.save();
                        this.auto_refresh_done_key = None;
                        if this.store.open_book.is_some() {
                            this.trigger_book_analysis(cx);
                        }
                        this.trigger_library_recompute(cx);
                    }),
                ),
                th,
            )),
    )
    .when(!analysis_langs.is_empty(), |d| {
        let mut models_card = card(th)
            .p(px(16.0))
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(kicker("LANGUAGE ANALYSIS MODELS", th.muted))
            .child(
                div()
                    .text_size(th.sz(12.0))
                    .text_color(th.muted)
                    .child("Models are never downloaded automatically. Without a model, fast built-in analysis is used."),
            );
        for (mi, lang) in analysis_langs.into_iter().enumerate() {
            if let Some(model) = hanstat::models::analysis_model_for(lang) {
                let cached = model.is_cached();
                let mb = model.total_bytes() as f64 / 1_000_000.0;
                let downloading = app.model_downloading.as_deref() == Some(model.title);
                let act: gpui::AnyElement = if cached {
                    pill_badge("Downloaded", th.green, th.green_ink, th.dark).into_any_element()
                } else {
                    button(
                        ("an-dl-model", mi),
                        if downloading {
                            "Downloading…".to_owned()
                        } else {
                            format!("Download ({mb:.0} MB)")
                        },
                        Some(Icon::Download),
                        ButtonVariant::Secondary,
                        downloading || app.model_downloading.is_some(),
                        th,
                    )
                    .h(th.sz(26.0))
                    .px(px(10.0))
                    .text_size(th.sz(11.5))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.download_model_bg(model, cx);
                    }))
                    .into_any_element()
                };
                models_card = models_card.child(setting_row(
                    format!("{} · {}", lang.name(), model.title),
                    model.description,
                    act,
                    th,
                ));
            }
        }
        d.child(models_card)
    })
}

pub(super) fn render_settings_path(
    app: &YeduApp,
    th: &YeduTheme,
    window: &Window,
    cx: &mut Context<YeduApp>,
) -> Div {
    let rp_pct_el = app.rp_percent_input.update(cx, |inp, cx| {
        inp.render_compact_numeric(th, window, cx)
            .into_any_element()
    });
    let rp_min_el = app.rp_min_count_input.update(cx, |inp, cx| {
        inp.render_compact_numeric(th, window, cx)
            .into_any_element()
    });
    let ps = &app.plan_settings;
    div().flex().flex_col().gap(px(16.0)).child(
        card(th)
            .flex()
            .flex_col()
            .child(setting_row(
                "Default planning mode",
                "Learn frequent words while reading, or pre-study before each book",
                segmented_track(th)
                    .child(
                        segmented_item(
                            "sp-read",
                            "Learn while reading",
                            matches!(ps.mode, PlanMode::Read),
                            th,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.plan_settings.mode = PlanMode::Read;
                            let _ = this.plan_settings.save();
                            crate::sync_backend::touch_sync_settings(&["reading_plan"]);
                            this.trigger_library_recompute(cx);
                        })),
                    )
                    .child(
                        segmented_item(
                            "sp-study",
                            "Study before each",
                            matches!(ps.mode, PlanMode::Study),
                            th,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.plan_settings.mode = PlanMode::Study;
                            let _ = this.plan_settings.save();
                            crate::sync_backend::touch_sync_settings(&["reading_plan"]);
                            this.trigger_library_recompute(cx);
                        })),
                    ),
                th,
            ))
            .child(setting_row(
                "Optimise order for",
                "Smooth out the single hardest jump (Peak) or minimise total words studied (Total)",
                segmented_track(th)
                    .child(
                        segmented_item(
                            "sp-peak",
                            "Smallest hardest step",
                            ps.objective == PlanObjective::Peak,
                            th,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.plan_settings.objective = PlanObjective::Peak;
                            let _ = this.plan_settings.save();
                            crate::sync_backend::touch_sync_settings(&["reading_plan"]);
                            this.trigger_library_recompute(cx);
                        })),
                    )
                    .child(
                        segmented_item(
                            "sp-total",
                            "Fewest total words",
                            ps.objective == PlanObjective::Total,
                            th,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.plan_settings.objective = PlanObjective::Total;
                            let _ = this.plan_settings.save();
                            crate::sync_backend::touch_sync_settings(&["reading_plan"]);
                            this.trigger_library_recompute(cx);
                        })),
                    ),
                th,
            ))
            .child(setting_row(
                "Keep series together",
                "Place multi-volume series consecutively in volume order",
                toggle_switch("sp-series", ps.keep_series, th).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.plan_settings.keep_series = !this.plan_settings.keep_series;
                        let _ = this.plan_settings.save();
                        crate::sync_backend::touch_sync_settings(&["reading_plan"]);
                        this.trigger_library_recompute(cx);
                    },
                )),
                th,
            ))
            .child(setting_row(
                "Marking a book read: share learned",
                format!(
                    "Top {}% of words ≥{}× per book, plus words ≥{}× across read books (updates already-read books)",
                    ps.read_percent, ps.read_min_count, ps.read_min_count
                ),
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        button("rp-dec", "", Some(Icon::Remove), ButtonVariant::Secondary, false, th)
                            .h(th.sz(26.0))
                            .px(px(7.0))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.plan_settings.read_percent =
                                    this.plan_settings.read_percent.saturating_sub(5).max(1);
                                this.sync_numeric_inputs(cx);
                                this.on_read_rule_changed(0, cx);
                            })),
                    )
                    .child(div().w(th.sz(54.0)).child(rp_pct_el))
                    .child(
                        button("rp-inc", "", Some(Icon::Add), ButtonVariant::Secondary, false, th)
                            .h(th.sz(26.0))
                            .px(px(7.0))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.plan_settings.read_percent =
                                    (this.plan_settings.read_percent + 5).min(100);
                                this.sync_numeric_inputs(cx);
                                this.on_read_rule_changed(0, cx);
                            })),
                    )
                    .child(div().text_size(th.sz(11.5)).text_color(th.muted).child("%"))
                    .child(
                        div()
                            .pl(px(6.0))
                            .text_size(th.sz(11.5))
                            .text_color(th.muted)
                            .child("≥"),
                    )
                    .child(
                        button("rm-dec", "", Some(Icon::Remove), ButtonVariant::Secondary, false, th)
                            .h(th.sz(26.0))
                            .px(px(7.0))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.plan_settings.read_min_count =
                                    this.plan_settings.read_min_count.saturating_sub(1).max(1);
                                this.sync_numeric_inputs(cx);
                                this.on_read_rule_changed(0, cx);
                            })),
                    )
                    .child(div().w(th.sz(52.0)).child(rp_min_el))
                    .child(
                        button("rm-inc", "", Some(Icon::Add), ButtonVariant::Secondary, false, th)
                            .h(th.sz(26.0))
                            .px(px(7.0))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.plan_settings.read_min_count =
                                    (this.plan_settings.read_min_count + 1).min(999);
                                this.sync_numeric_inputs(cx);
                                this.on_read_rule_changed(0, cx);
                            })),
                    )
                    .child(div().text_size(th.sz(11.5)).text_color(th.muted).child("×")),
                th,
            ))
            .child(setting_row(
                "Learned from reading list",
                "Inspect all words learned by marking books finished in Vocabulary",
                button(
                    "sp-open-learned",
                    "View learned words…",
                    Some(Icon::Vocabulary),
                    ButtonVariant::Secondary,
                    false,
                    th,
                )
                .h(th.sz(28.0))
                .px(px(10.0))
                .text_size(th.sz(12.0))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.open_vocab(crate::app::VocabPage::Learned, cx);
                })),
                th,
            ))
            .when(
                app.store.settings.duchinese.enabled
                    && app.has_visible_lang(hanstat_reading_core::lang::Lang::Zh),
                |d| {
                d.child(setting_row(
                    "DuChinese imports on Reading Path",
                    "Choose whether imported DuChinese lessons appear on your reading path",
                    segmented_track(th)
                        .child(
                            segmented_item(
                                "sp-du-none",
                                "Include all",
                                ps.duchinese_out == DuChineseOut::Nothing,
                                th,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.plan_settings.duchinese_out = DuChineseOut::Nothing;
                                let _ = this.plan_settings.save();
                                crate::sync_backend::touch_sync_settings(&["reading_plan"]);
                                this.trigger_library_recompute(cx);
                            })),
                        )
                        .child(
                            segmented_item(
                                "sp-du-art",
                                "Skip articles",
                                ps.duchinese_out == DuChineseOut::Articles,
                                th,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.plan_settings.duchinese_out = DuChineseOut::Articles;
                                let _ = this.plan_settings.save();
                                crate::sync_backend::touch_sync_settings(&["reading_plan"]);
                                this.trigger_library_recompute(cx);
                            })),
                        )
                        .child(
                            segmented_item(
                                "sp-du-all",
                                "Leave out all",
                                ps.duchinese_out == DuChineseOut::All,
                                th,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.plan_settings.duchinese_out = DuChineseOut::All;
                                let _ = this.plan_settings.save();
                                crate::sync_backend::touch_sync_settings(&["reading_plan"]);
                                this.trigger_library_recompute(cx);
                            })),
                        ),
                    th,
                ))
            }),
    )
}

pub(super) fn render_book_analysis_options_modal(
    app: &YeduApp,
    th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> Div {
    let close_btn = icon_button("bao-close", Icon::Close, false, None, th)
        .on_click(cx.listener(|this, _, w, cx| this.close_active_modal(Some(w), cx)))
        .into_any_element();

    let vis_langs = app.visible_languages(&[]);
    let choice_lang =
        |c: hanstat::extract::LanguageChoice| -> Option<hanstat_reading_core::lang::Lang> {
            use hanstat::extract::LanguageChoice as LC;
            use hanstat_reading_core::lang::Lang;
            match c {
                LC::Auto => None,
                LC::Chinese => Some(Lang::Zh),
                LC::Korean => Some(Lang::Ko),
                LC::Japanese => Some(Lang::Ja),
                LC::English => Some(Lang::En),
                LC::German => Some(Lang::De),
                LC::French => Some(Lang::Fr),
                LC::Spanish => Some(Lang::Es),
                LC::Indonesian => Some(Lang::Id),
            }
        };
    let mut lang_row = div().flex().flex_wrap().gap(px(6.0));
    for (i, &choice) in hanstat::extract::LanguageChoice::ALL.iter().enumerate() {
        let active = app.book_opts_lang == choice;
        if !active
            && let Some(l) = choice_lang(choice)
            && !vis_langs.contains(&l)
        {
            continue;
        }
        lang_row = lang_row.child(
            button(
                ("bao-lang", i),
                choice.label(),
                if active { Some(Icon::Confirm) } else { None },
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
            .text_size(th.sz(12.0))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.book_opts_lang = choice;
                cx.notify();
            })),
        );
    }

    let mut seg_row = div().flex().flex_wrap().gap(px(6.0));
    for (i, (lbl, seg)) in [
        ("Default", None),
        (
            "Jieba (built-in)",
            Some(hanstat::segment::SegmenterKind::Jieba),
        ),
        ("LTP neural", Some(hanstat::segment::SegmenterKind::Ltp)),
    ]
    .into_iter()
    .enumerate()
    {
        let active = app.book_opts_seg == seg;
        seg_row = seg_row.child(
            button(
                ("bao-seg", i),
                lbl,
                if active { Some(Icon::Confirm) } else { None },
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
            .text_size(th.sz(12.0))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.book_opts_seg = seg;
                cx.notify();
            })),
        );
    }

    let mut enc_row = div().flex().flex_wrap().gap(px(6.0));
    for (i, &enc) in hanstat::extract::EncodingChoice::ALL.iter().enumerate() {
        let active = app.book_opts_enc == enc;
        enc_row = enc_row.child(
            button(
                ("bao-enc", i),
                enc.label(),
                if active { Some(Icon::Confirm) } else { None },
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
            .text_size(th.sz(12.0))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.book_opts_enc = enc;
                cx.notify();
            })),
        );
    }

    let show_zh_seg = match app.book_opts_lang {
        hanstat::extract::LanguageChoice::Chinese => true,
        hanstat::extract::LanguageChoice::Auto => {
            app.has_visible_lang(hanstat_reading_core::lang::Lang::Zh)
        }
        _ => false,
    };
    let body = div()
        .p(px(20.0))
        .flex()
        .flex_col()
        .gap(px(16.0))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(kicker("BOOK LANGUAGE OVERRIDE", th.subtext1))
                .child(lang_row),
        )
        .when(show_zh_seg, |d| {
            d.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(kicker("CHINESE SEGMENTER", th.subtext1))
                    .child(seg_row),
            )
        })
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(kicker("TXT ENCODING", th.subtext1))
                .child(enc_row),
        );

    let footer = div()
        .flex()
        .flex_wrap()
        .items_center()
        .justify_end()
        .gap(px(8.0))
        .child(
            button(
                "bao-cancel",
                "Cancel",
                None,
                ButtonVariant::Ghost,
                false,
                th,
            )
            .on_click(cx.listener(|this, _, w, cx| this.close_active_modal(Some(w), cx))),
        )
        .child(
            button(
                "bao-save",
                "Save & Reanalyse",
                Some(Icon::Refresh),
                ButtonVariant::Primary,
                false,
                th,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.save_book_analysis_options(cx);
            })),
        );

    modal_frame(
        560.0,
        None,
        "Per-book analysis options",
        None,
        close_btn,
        body.into_any_element(),
        Some(footer.into_any_element()),
        th,
    )
}

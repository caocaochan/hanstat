//! The Reading path tab.

use super::*;

pub(super) fn render_path_tab(
    app: &YeduApp,
    books: &[BookRow],
    th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> Div {
    let plan = app
        .computed_plan
        .as_ref()
        .filter(|p| p.lang == app.library_lang);
    let learn_mode = matches!(app.plan_settings.mode, PlanMode::Read);
    let left_out_books: Vec<&BookRow> = books
        .iter()
        .filter(|b| app.store.left_out.contains(&b.id))
        .collect();

    let summary_headline = if app.lib_stats_loading {
        "Optimising reading path from saved word profiles…".to_owned()
    } else if let Some(p) = plan {
        format!(
            "{} {} · you know {} of {} distinct words on this path",
            p.steps.len(),
            if p.steps.len() == 1 { "book" } else { "books" },
            fmt_int(p.path_vocab_known as u64),
            fmt_int(p.path_vocab_total as u64),
        )
    } else {
        "No unread analysed books yet".to_owned()
    };

    let mut header = card(th).p(px(20.0)).flex().flex_col().gap(px(14.0)).child(
        div()
            .flex()
            .items_center()
            .justify_between()
            .flex_wrap()
            .gap(px(12.0))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(kicker("READING PATH", th.mauve_ink))
                            .when(app.store.settings.skip_hapax, |d| {
                                d.child(pill_badge(
                                    "1× words excluded",
                                    th.surface2,
                                    th.muted,
                                    th.dark,
                                ))
                            }),
                    )
                    .child(
                        div()
                            .text_size(gpui::rems(1.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(th.text)
                            .child(summary_headline),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(th.sz(10.0))
                    .child(
                        segmented_track(th)
                            .child(
                                segmented_item(
                                    "path-mode-learn",
                                    "Learn while reading",
                                    learn_mode,
                                    th,
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.plan_settings.mode = PlanMode::Read;
                                        let _ = this.plan_settings.save();
                                        this.trigger_library_recompute(cx);
                                    },
                                )),
                            )
                            .child(
                                segmented_item(
                                    "path-mode-study",
                                    "Study before each book",
                                    !learn_mode,
                                    th,
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.plan_settings.mode = PlanMode::Study;
                                        let _ = this.plan_settings.save();
                                        this.trigger_library_recompute(cx);
                                    },
                                )),
                            ),
                    )
                    .child(
                        button(
                            "path-opts-toggle",
                            "Options",
                            Some(Icon::Settings),
                            if app.plan_options_open {
                                ButtonVariant::Primary
                            } else {
                                ButtonVariant::Secondary
                            },
                            false,
                            th,
                        )
                        .h(th.sz(30.0))
                        .px(th.sz(10.0))
                        .text_size(gpui::rems(12.0 / 16.0))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.plan_options_open = !this.plan_options_open;
                            cx.notify();
                        })),
                    ),
            ),
    );

    if let Some(p) = plan
        && !p.steps.is_empty()
    {
        let pill = |label: &'static str, val: String, col: gpui::Hsla| {
            div()
                .px(px(12.0))
                .py(px(8.0))
                .rounded(px(9.0))
                .bg(with_alpha(th.mantle, 0.78))
                .border_1()
                .border_color(th.hairline)
                .flex()
                .items_baseline()
                .gap(px(7.0))
                .child(
                    div()
                        .text_size(gpui::rems(14.0 / 16.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(col)
                        .child(val),
                )
                .child(
                    div()
                        .text_size(gpui::rems(12.0 / 16.0))
                        .text_color(th.muted)
                        .child(label),
                )
        };
        let stats_strip = if learn_mode {
            div()
                .flex()
                .flex_wrap()
                .gap(px(10.0))
                .child(pill(
                    "hardest beginning",
                    format!("{:.1}%", p.lowest_start),
                    th.mauve_ink,
                ))
                .child(pill(
                    "words learned",
                    fmt_int(p.total_learned as u64),
                    th.green_ink,
                ))
                .child(pill(
                    "unknown encounters",
                    fmt_int(p.total_lookups),
                    th.subtext1,
                ))
        } else {
            div()
                .flex()
                .flex_wrap()
                .gap(px(10.0))
                .child(pill(
                    "words to study total",
                    fmt_int(p.total_study as u64),
                    th.mauve_ink,
                ))
                .child(pill(
                    "largest single-book study",
                    fmt_int(p.peak_study as u64),
                    th.peach_ink,
                ))
                .child(pill(
                    "target coverage",
                    format!("{:.0}%", app.plan_settings.target),
                    th.green_ink,
                ))
        };
        header = header.child(stats_strip);
    }

    if app.plan_options_open {
        let targets = [90.0_f64, 92.0, 95.0, 98.0, 99.0];
        let mut target_row = div().flex().flex_wrap().items_center().gap(px(6.0));
        for t in targets {
            let active = !app.plan_settings.fixed && (app.plan_settings.target - t).abs() < 0.2;
            target_row = target_row.child(
                button(
                    ("plan-tgt", t as usize),
                    format!("{t:.0}%"),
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
                .px(th.sz(9.0))
                .text_size(gpui::rems(12.0 / 16.0))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.plan_settings.fixed = false;
                    this.plan_settings.target = t;
                    let _ = this.plan_settings.save();
                    this.trigger_library_recompute(cx);
                })),
            );
        }

        let ps = &app.plan_settings;
        let has_manual = ps.manual_order(app.library_lang).is_some();
        let reinforced = ps.reinforced(app.library_lang).map(|m| m.days);
        header = header.child(
            div()
                .pt(px(10.0))
                .border_t_1()
                .border_color(th.hairline)
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(14.0))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .text_size(gpui::rems(12.0 / 16.0))
                                        .text_color(th.muted)
                                        .child("Optimise for:"),
                                )
                                .child(
                                    segmented_track(th)
                                        .child(
                                            segmented_item(
                                                "po-peak",
                                                "Smallest jump",
                                                ps.objective == PlanObjective::Peak,
                                                th,
                                            )
                                            .on_click(
                                                cx.listener(|this, _, _, cx| {
                                                    this.plan_settings.objective =
                                                        PlanObjective::Peak;
                                                    let _ = this.plan_settings.save();
                                                    this.trigger_library_recompute(cx);
                                                }),
                                            ),
                                        )
                                        .child(
                                            segmented_item(
                                                "po-tot",
                                                "Fewest total",
                                                ps.objective == PlanObjective::Total,
                                                th,
                                            )
                                            .on_click(
                                                cx.listener(|this, _, _, cx| {
                                                    this.plan_settings.objective =
                                                        PlanObjective::Total;
                                                    let _ = this.plan_settings.save();
                                                    this.trigger_library_recompute(cx);
                                                }),
                                            ),
                                        ),
                                ),
                        )
                        .child(
                            button(
                                "po-series",
                                "Keep series together",
                                if ps.keep_series {
                                    Some(Icon::Confirm)
                                } else {
                                    None
                                },
                                if ps.keep_series {
                                    ButtonVariant::Primary
                                } else {
                                    ButtonVariant::Secondary
                                },
                                false,
                                th,
                            )
                            .h(th.sz(26.0))
                            .px(th.sz(9.0))
                            .text_size(gpui::rems(11.5 / 16.0))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.plan_settings.keep_series = !this.plan_settings.keep_series;
                                let _ = this.plan_settings.save();
                                this.trigger_library_recompute(cx);
                            })),
                        )
                        .child(
                            button(
                                "po-reinforce",
                                match reinforced {
                                    Some(d) => format!("Repeats words from the last {d} days"),
                                    None => "Repeat recently learned words…".to_owned(),
                                },
                                reinforced.map(|_| Icon::Confirm),
                                if reinforced.is_some() {
                                    ButtonVariant::Primary
                                } else {
                                    ButtonVariant::Secondary
                                },
                                false,
                                th,
                            )
                            .h(th.sz(26.0))
                            .px(th.sz(9.0))
                            .text_size(gpui::rems(11.5 / 16.0))
                            .on_click(cx.listener(|this, _, _, cx| {
                                let lang = this.library_lang;
                                crate::views::progress::vocabulary::show(
                                    this,
                                    lang,
                                    serde_json::json!({"tab":"Reinforce"}),
                                    cx,
                                )
                            })),
                        )
                        .when(has_manual, |row| {
                            row.child(
                                button(
                                    "po-reset-order",
                                    if reinforced.is_some() {
                                        "Automatic order"
                                    } else {
                                        "Reset manual order"
                                    },
                                    Some(Icon::Undo),
                                    ButtonVariant::Secondary,
                                    false,
                                    th,
                                )
                                .h(th.sz(26.0))
                                .px(th.sz(9.0))
                                .text_size(gpui::rems(11.5 / 16.0))
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.plan_settings.clear_manual_order(this.library_lang);
                                        let _ = this.plan_settings.save();
                                        this.trigger_library_recompute(cx);
                                    },
                                )),
                            )
                        }),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(12.0))
                        .when(!learn_mode, |row| {
                            let tgt_val = ps.target;
                            let fixed_val = ps.learn;
                            row.child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .text_size(gpui::rems(12.0 / 16.0))
                                            .text_color(th.muted)
                                            .child("Target:"),
                                    )
                                    .child(
                                        button(
                                            "plan-tgt-dec",
                                            "",
                                            Some(Icon::Remove),
                                            ButtonVariant::Secondary,
                                            tgt_val <= 80.0,
                                            th,
                                        )
                                        .h(th.sz(26.0))
                                        .px(px(6.0))
                                        .on_click(
                                            cx.listener(move |this, _, _, cx| {
                                                this.plan_settings.fixed = false;
                                                this.plan_settings.target =
                                                    (tgt_val - 1.0).clamp(80.0, 99.0);
                                                let _ = this.plan_settings.save();
                                                this.trigger_library_recompute(cx);
                                            }),
                                        ),
                                    )
                                    .child(
                                        div()
                                            .text_size(th.sz(12.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(th.text)
                                            .child(format!("{tgt_val:.0}%")),
                                    )
                                    .child(
                                        button(
                                            "plan-tgt-inc",
                                            "",
                                            Some(Icon::Add),
                                            ButtonVariant::Secondary,
                                            tgt_val >= 99.0,
                                            th,
                                        )
                                        .h(th.sz(26.0))
                                        .px(px(6.0))
                                        .on_click(
                                            cx.listener(move |this, _, _, cx| {
                                                this.plan_settings.fixed = false;
                                                this.plan_settings.target =
                                                    (tgt_val + 1.0).clamp(80.0, 99.0);
                                                let _ = this.plan_settings.save();
                                                this.trigger_library_recompute(cx);
                                            }),
                                        ),
                                    )
                                    .child(target_row),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(4.0))
                                    .child(
                                        button(
                                            "po-fixed",
                                            format!("Fixed {fixed_val} words"),
                                            if ps.fixed { Some(Icon::Confirm) } else { None },
                                            if ps.fixed {
                                                ButtonVariant::Primary
                                            } else {
                                                ButtonVariant::Secondary
                                            },
                                            false,
                                            th,
                                        )
                                        .h(th.sz(26.0))
                                        .px(th.sz(9.0))
                                        .text_size(gpui::rems(11.5 / 16.0))
                                        .on_click(
                                            cx.listener(|this, _, _, cx| {
                                                this.plan_settings.fixed =
                                                    !this.plan_settings.fixed;
                                                let _ = this.plan_settings.save();
                                                this.trigger_library_recompute(cx);
                                            }),
                                        ),
                                    )
                                    .when(ps.fixed, |r| {
                                        r.child(
                                            button(
                                                "po-fix-dec",
                                                "−50",
                                                None,
                                                ButtonVariant::Secondary,
                                                fixed_val <= 50,
                                                th,
                                            )
                                            .h(th.sz(26.0))
                                            .px(px(6.0))
                                            .on_click(
                                                cx.listener(move |this, _, _, cx| {
                                                    this.plan_settings.learn =
                                                        fixed_val.saturating_sub(50).max(25);
                                                    let _ = this.plan_settings.save();
                                                    this.trigger_library_recompute(cx);
                                                }),
                                            ),
                                        )
                                        .child(
                                            button(
                                                "po-fix-inc",
                                                "+50",
                                                None,
                                                ButtonVariant::Secondary,
                                                fixed_val >= 5000,
                                                th,
                                            )
                                            .h(th.sz(26.0))
                                            .px(px(6.0))
                                            .on_click(
                                                cx.listener(move |this, _, _, cx| {
                                                    this.plan_settings.learn =
                                                        (fixed_val + 50).min(5000);
                                                    let _ = this.plan_settings.save();
                                                    this.trigger_library_recompute(cx);
                                                }),
                                            ),
                                        )
                                    }),
                            )
                        })
                        .child({
                            let inc_v = ps.incidental;
                            div()
                                .flex()
                                .items_center()
                                .gap(px(4.0))
                                .child(
                                    button(
                                        "po-incid",
                                        format!("Incidental ≥{inc_v}×"),
                                        if ps.incidental_on {
                                            Some(Icon::Confirm)
                                        } else {
                                            None
                                        },
                                        if ps.incidental_on {
                                            ButtonVariant::Primary
                                        } else {
                                            ButtonVariant::Secondary
                                        },
                                        false,
                                        th,
                                    )
                                    .h(th.sz(26.0))
                                    .px(th.sz(9.0))
                                    .text_size(gpui::rems(11.5 / 16.0))
                                    .on_click(cx.listener(
                                        |this, _, _, cx| {
                                            this.plan_settings.incidental_on =
                                                !this.plan_settings.incidental_on;
                                            let _ = this.plan_settings.save();
                                            this.trigger_library_recompute(cx);
                                        },
                                    )),
                                )
                                .when(ps.incidental_on, |r| {
                                    r.child(
                                        button(
                                            "po-inc-dec",
                                            "",
                                            Some(Icon::Remove),
                                            ButtonVariant::Secondary,
                                            inc_v <= 2,
                                            th,
                                        )
                                        .h(th.sz(26.0))
                                        .px(px(6.0))
                                        .on_click(
                                            cx.listener(move |this, _, _, cx| {
                                                this.plan_settings.incidental =
                                                    inc_v.saturating_sub(1).max(2);
                                                let _ = this.plan_settings.save();
                                                this.trigger_library_recompute(cx);
                                            }),
                                        ),
                                    )
                                    .child(
                                        button(
                                            "po-inc-inc",
                                            "",
                                            Some(Icon::Add),
                                            ButtonVariant::Secondary,
                                            inc_v >= 30,
                                            th,
                                        )
                                        .h(th.sz(26.0))
                                        .px(px(6.0))
                                        .on_click(
                                            cx.listener(move |this, _, _, cx| {
                                                this.plan_settings.incidental = (inc_v + 1).min(30);
                                                let _ = this.plan_settings.save();
                                                this.trigger_library_recompute(cx);
                                            }),
                                        ),
                                    )
                                })
                        })
                        .child({
                            let la = ps.lookahead;
                            div()
                                .flex()
                                .items_center()
                                .gap(px(4.0))
                                .child(
                                    button(
                                        "po-la-dec",
                                        "",
                                        Some(Icon::Remove),
                                        ButtonVariant::Secondary,
                                        la <= 0.0,
                                        th,
                                    )
                                    .h(th.sz(26.0))
                                    .px(px(6.0))
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            this.plan_settings.lookahead =
                                                (la - 0.5).clamp(0.0, 5.0);
                                            let _ = this.plan_settings.save();
                                            this.trigger_library_recompute(cx);
                                        },
                                    )),
                                )
                                .child(
                                    div()
                                        .px(px(4.0))
                                        .text_size(th.sz(11.5))
                                        .text_color(th.text)
                                        .child(format!("Lookahead {la:.1}×")),
                                )
                                .child(
                                    button(
                                        "po-la-inc",
                                        "",
                                        Some(Icon::Add),
                                        ButtonVariant::Secondary,
                                        la >= 5.0,
                                        th,
                                    )
                                    .h(th.sz(26.0))
                                    .px(px(6.0))
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            this.plan_settings.lookahead =
                                                (la + 0.5).clamp(0.0, 5.0);
                                            let _ = this.plan_settings.save();
                                            this.trigger_library_recompute(cx);
                                        },
                                    )),
                                )
                        }),
                ),
        );
    }

    let mut list = div().flex().flex_col().gap(px(10.0));
    if let Some(p) = plan
        && !p.steps.is_empty()
    {
        let total_steps = p.steps.len();
        for (i, step) in p.steps.iter().enumerate() {
            let id_read = step.book_id.clone();
            let id_open = step.book_id.clone();
            let id_out = step.book_id.clone();
            let id_mark = step.book_id.clone();
            let has_study_words = !step.study_words.is_empty();
            let cover_img = app.store.cover_for(&step.book_id).map(|c| c.image.clone());
            let accent = book_fallback_accent(&step.book_id, th);
            let diff = Difficulty::from_percent(step.reading - step.offset);

            let detail = if learn_mode {
                format!(
                    "Start {:.1}% · Whole book {:.1}% · +{} learned · {} lookups",
                    step.start,
                    step.reading,
                    fmt_int(step.learned_count as u64),
                    fmt_int(step.lookups)
                )
            } else {
                format!(
                    "Now {:.1}% → Reached {:.1}% → Reading {:.1}% · Study {} words",
                    step.now,
                    step.reached,
                    step.reading,
                    fmt_int(step.study_count as u64),
                )
            };

            list = list.child(
                card(th)
                    .flex_shrink_0()
                    .px(px(14.0))
                    .py(px(11.0))
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(th.sz(8.0))
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                button(
                                    ("path-up", i),
                                    "",
                                    Some(Icon::ArrowUp),
                                    ButtonVariant::Ghost,
                                    i == 0,
                                    th,
                                )
                                    .h(th.sz(22.0))
                                    .px(th.sz(5.0))
                                    .text_size(gpui::rems(9.5 / 16.0))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if i > 0
                                            && let Some(plan) = &this.computed_plan
                                            && i < plan.steps.len()
                                        {
                                            let mut ord: Vec<String> = plan
                                                .steps
                                                .iter()
                                                .map(|s| s.book_id.clone())
                                                .collect();
                                            ord.swap(i, i - 1);
                                            this.plan_settings
                                                .set_manual_order(this.library_lang, ord);
                                            let _ = this.plan_settings.save();
                                            this.trigger_library_recompute(cx);
                                        }
                                    })),
                            )
                            .child(
                                button(
                                    ("path-dn", i),
                                    "",
                                    Some(Icon::ArrowDown),
                                    ButtonVariant::Ghost,
                                    i + 1 >= total_steps,
                                    th,
                                )
                                .h(th.sz(22.0))
                                .px(th.sz(5.0))
                                .text_size(gpui::rems(9.5 / 16.0))
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        if let Some(plan) = &this.computed_plan
                                            && i + 1 < plan.steps.len()
                                        {
                                            let mut ord: Vec<String> = plan
                                                .steps
                                                .iter()
                                                .map(|s| s.book_id.clone())
                                                .collect();
                                            ord.swap(i, i + 1);
                                            this.plan_settings
                                                .set_manual_order(this.library_lang, ord);
                                            let _ = this.plan_settings.save();
                                            this.trigger_library_recompute(cx);
                                        }
                                    },
                                )),
                            ),
                    )
                    .child(
                        div()
                            .min_w(th.sz(26.0))
                            .h(th.sz(26.0))
                            .px(th.sz(4.0))
                            .flex_none()
                            .rounded_full()
                            .bg(with_alpha(th.mauve, 0.16))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(gpui::rems(12.0 / 16.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(th.mauve_ink)
                            .child(format!("{}", i + 1)),
                    )
                    .child(
                        div()
                            .id(("path-open", i))
                            .flex_1()
                            .min_w(th.sz(220.0))
                            .flex()
                            .items_center()
                            .gap(th.sz(12.0))
                            .cursor(CursorStyle::PointingHand)
                            .tooltip(tip(
                                "Click to view book details & vocabulary analysis",
                                th.dark,
                            ))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.open_book_in_analysis(&id_open, cx);
                            }))
                            .child(book_cover(
                                &step.title,
                                cover_img,
                                accent,
                                (34.0 * th.ui_scale).round(),
                                (48.0 * th.ui_scale).round(),
                                false,
                                th,
                            ))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(px(3.0))
                                    .child(
                                        div()
                                            .when_some(
                                                (app.library_lang.is_zh())
                                                    .then(|| app.chinese_ui_font_family())
                                                    .flatten(),
                                                |d, f| d.font_family(f),
                                            )
                                            .text_size(gpui::rems(14.0 / 16.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(th.text)
                                            .truncate()
                                            .child(step.title.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_size(gpui::rems(12.0 / 16.0))
                                            .text_color(th.subtext1)
                                            .truncate()
                                            .child(detail),
                                    )
                                    .when(!learn_mode && has_study_words, |col| {
                                        let lang = app.library_lang;
                                        col.child(
                                            div()
                                                .pt(px(4.0))
                                                .flex()
                                                .flex_wrap()
                                                .items_center()
                                                .gap(px(4.0))
                                                .children(step.study_words.iter().take(15).enumerate().map(|(wi, (w, _))| {
                                                    let wm = w.clone();
                                                    div()
                                                        .id(("path-sw", i * 100 + wi))
                                                        .px(px(7.0))
                                                        .py(px(2.0))
                                                        .rounded(px(6.0))
                                                        .bg(th.mantle)
                                                        .border_1()
                                                        .border_color(th.hairline)
                                                        .flex()
                                                        .items_center()
                                                        .gap(px(3.0))
                                                        .cursor(CursorStyle::PointingHand)
                                                        .text_size(th.sz(11.0))
                                                        .text_color(th.subtext1)
                                                        .tooltip(tip("Click to mark known", th.dark))
                                                        .on_click(cx.listener(move |this, _, _, cx| {
                                                            this.mark_word_known_for(&wm, lang, cx);
                                                        }))
                                                        .child(icon(Icon::Add, 11.0, false, th.muted))
                                                        .child(w.clone())
                                                })),
                                        )
                                    }),
                            ),
                    )
                    // Wrap only at the card level. Fractional scale rounding can
                    // otherwise push the last action below the measured row height.
                    .when_some(step.from, |row, from_frac| {
                        let pct = (from_frac * 100.0).round().clamp(1.0, 99.0);
                        row.child(
                            div()
                                .id(("path-reading-badge", i))
                                .flex_none()
                                .tooltip(tip(
                                    if step.learned_so_far > 0 {
                                        format!(
                                            "Currently reading ({pct:.0}%) — pinned at the top of your reading path (~{} words already met in this book)",
                                            fmt_int(step.learned_so_far as u64)
                                        )
                                    } else {
                                        format!(
                                            "Currently reading ({pct:.0}%) — pinned at the top of your reading path from your saved place"
                                        )
                                    },
                                    th.dark,
                                ))
                                .child(pill_badge(
                                    format!("Reading · {pct:.0}%"),
                                    th.mauve,
                                    th.mauve_ink,
                                    th.dark,
                                )),
                        )
                    })
                    .child(difficulty_pill(diff, th))
                    .when(!learn_mode && has_study_words, |row| {
                        row.child(
                            button(
                                ("path-save-study", i),
                                "TXT",
                                Some(Icon::SaveFile),
                                ButtonVariant::Secondary,
                                false,
                                th,
                            )
                            .h(th.sz(28.0))
                            .px(th.sz(8.0))
                            .text_size(gpui::rems(11.5 / 16.0))
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    if let Some(step) = this
                                        .computed_plan
                                        .as_ref()
                                        .and_then(|p| p.steps.get(i))
                                    {
                                        let title = step.title.clone();
                                        let words: Vec<String> = step
                                            .study_words
                                            .iter()
                                            .map(|(w, _)| w.clone())
                                            .collect();
                                        this.export_study_list_txt(&title, &words, cx);
                                    }
                                },
                            )),
                        )
                        .child(
                            button(
                                ("path-save-tsv", i),
                                "TSV",
                                Some(Icon::Export),
                                ButtonVariant::Secondary,
                                false,
                                th,
                            )
                            .h(th.sz(28.0))
                            .px(th.sz(8.0))
                            .text_size(gpui::rems(11.5 / 16.0))
                            .tooltip(tip("Export study words as TSV for Anki: counts, level, frequency ranks and first paragraph", th.dark))
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    let step = this
                                        .computed_plan
                                        .as_ref()
                                        .and_then(|p| p.steps.get(i))
                                        .cloned();
                                    if let Some(step) = step {
                                        this.export_path_study_list_tsv(step, cx);
                                    }
                                },
                            )),
                        )
                    })
                    .child({
                        let id = id_mark.clone();
                        button(
                            ("path-prepare", i),
                            "Prepare",
                            Some(Icon::Library),
                            ButtonVariant::Ghost,
                            false,
                            th,
                        )
                        .h(th.sz(28.0))
                        .px(th.sz(9.0))
                        .text_size(gpui::rems(11.5 / 16.0))
                        .tooltip(tip("Plan the words this book needs", th.dark))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let lang = this.library_lang;
                            crate::views::progress::vocabulary::book(this, lang, "Prepare", &id, cx);
                        }))
                    })
                    .child(
                        button(
                            ("path-mark", i),
                            "Mark read",
                            Some(Icon::Confirm),
                            ButtonVariant::Ghost,
                            false,
                            th,
                        )
                        .h(th.sz(28.0))
                        .px(th.sz(9.0))
                        .text_size(gpui::rems(11.5 / 16.0))
                        .tooltip(tip(
                            "Mark as read — adds this book's frequent words to known vocabulary",
                            th.dark,
                        ))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.edit_reading_dates(&id_mark, cx);
                        })),
                    )
                    .child(
                        button(
                            ("path-read", i),
                            "Read",
                            Some(Icon::Reader),
                            if i == 0 {
                                ButtonVariant::Primary
                            } else {
                                ButtonVariant::Secondary
                            },
                            false,
                            th,
                        )
                        .h(th.sz(28.0))
                        .px(th.sz(11.0))
                        .text_size(gpui::rems(12.0 / 16.0))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.open_book_in_reader(&id_read, cx);
                        })),
                    )
                    .child(
                        button(
                            ("path-leave-out", i),
                            "Leave out",
                            Some(Icon::Hidden),
                            ButtonVariant::Ghost,
                            false,
                            th,
                        )
                        .h(th.sz(28.0))
                        .px(th.sz(8.0))
                        .text_size(gpui::rems(11.5 / 16.0))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.store.left_out.insert(id_out.clone());
                            this.save_left_out();
                            this.trigger_library_recompute(cx);
                        })),
                    ),
            );
        }
    } else if !app.lib_stats_loading {
        list = list.child(placeholder_message(
            Icon::ReadingPath,
            "No unread analysed books on the path",
            "Restore left-out books below, or add and analyse books to build your reading order.",
            None,
            th,
        ));
    }

    let mut root = div()
        .flex()
        .flex_col()
        .gap(px(18.0))
        .child(header)
        .child(list);

    // Always-visible "Left out" restore bar (fixes ui-ux-improvements-plan §1.1!)
    if !left_out_books.is_empty() {
        let mut chips = div().flex().flex_wrap().gap(px(8.0));
        for (i, b) in left_out_books.iter().enumerate() {
            let restore_id = b.id.clone();
            chips = chips.child(
                button(
                    ("restore-left-out", i),
                    format!("Restore “{}”", b.title),
                    Some(Icon::Undo),
                    ButtonVariant::Secondary,
                    false,
                    th,
                )
                .h(th.sz(28.0))
                .px(th.sz(10.0))
                .text_size(gpui::rems(12.0 / 16.0))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.store.left_out.remove(&restore_id);
                    this.save_left_out();
                    this.trigger_library_recompute(cx);
                })),
            );
        }
        root = root.child(
            card(th)
                .p(px(16.0))
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(kicker(
                    format!("LEFT OUT ({})", left_out_books.len()),
                    th.muted,
                ))
                .child(chips),
        );
    }

    root
}

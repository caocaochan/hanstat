//! The Aa popover.

use super::*;

#[allow(clippy::too_many_arguments)]
pub(super) fn render_aa_popover(
    app: &YeduApp,
    window: &Window,
    viewport: gpui::Size<Pixels>,
    linux_csd: bool,
    rth: &ReaderTheme,
    app_th: &YeduTheme,
    reduce: bool,
    cx: &mut Context<YeduApp>,
) -> impl IntoElement {
    let aa_fs_el = app.aa_font_size_input.update(cx, |inp, cx| {
        inp.render_compact_numeric(app_th, window, cx)
            .into_any_element()
    });
    let aa_lh_el = app.aa_line_height_input.update(cx, |inp, cx| {
        inp.render_compact_numeric(app_th, window, cx)
            .into_any_element()
    });
    let aa_para_el = app.aa_paragraph_spacing_input.update(cx, |inp, cx| {
        inp.render_compact_numeric(app_th, window, cx)
            .into_any_element()
    });
    let aa_m_el = app.aa_margins_input.update(cx, |inp, cx| {
        inp.render_compact_numeric(app_th, window, cx)
            .into_any_element()
    });
    let r_track = || {
        div()
            .p(px(3.0))
            .rounded(px(9.0))
            .bg(rth.desk())
            .border_1()
            .border_color(rth.border())
            .flex()
            .items_center()
            .gap(px(2.0))
    };
    let r_seg = |id: &'static str, label: &'static str, active: bool| {
        div()
            .id(id)
            .flex_1()
            .h(app_th.sz(26.0))
            .px(app_th.sz(6.0))
            .rounded(px(6.5))
            .flex()
            .items_center()
            .justify_center()
            .cursor(CursorStyle::PointingHand)
            .bg(if active {
                rth.page()
            } else {
                gpui::transparent_black()
            })
            .border_1()
            .border_color(if active {
                rth.border()
            } else {
                gpui::transparent_black()
            })
            .text_size(gpui::rems(11.5 / 16.0))
            .whitespace_nowrap()
            .font_weight(if active {
                FontWeight::SEMIBOLD
            } else {
                FontWeight::MEDIUM
            })
            .text_color(if active { rth.accent() } else { rth.subtle() })
            .child(label)
    };
    let r_step = |id: &'static str, label: &'static str| {
        div()
            .id(id)
            .h(app_th.sz(26.0))
            .px(app_th.sz(10.0))
            .rounded(px(7.0))
            .bg(rth.page())
            .border_1()
            .border_color(rth.border())
            .flex()
            .items_center()
            .justify_center()
            .cursor(CursorStyle::PointingHand)
            .hover(|s| s.border_color(rth.accent()))
            .text_size(gpui::rems(12.0 / 16.0))
            .whitespace_nowrap()
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(rth.text())
            .child(label)
    };
    let r_step_icon = |id: &'static str, ic: Icon| {
        div()
            .id(id)
            .h(app_th.sz(26.0))
            .px(app_th.sz(10.0))
            .rounded(px(7.0))
            .bg(rth.page())
            .border_1()
            .border_color(rth.border())
            .flex()
            .items_center()
            .justify_center()
            .cursor(CursorStyle::PointingHand)
            .hover(|s| s.border_color(rth.accent()))
            .child(icon(ic, 12.0, false, rth.text()))
    };
    let r_step_with_icon = |id: &'static str, ic: Icon, label: &'static str| {
        div()
            .id(id)
            .h(app_th.sz(26.0))
            .px(app_th.sz(10.0))
            .rounded(px(7.0))
            .bg(rth.page())
            .border_1()
            .border_color(rth.border())
            .flex()
            .items_center()
            .justify_center()
            .gap(px(4.0))
            .cursor(CursorStyle::PointingHand)
            .hover(|s| s.border_color(rth.accent()))
            .text_size(gpui::rems(12.0 / 16.0))
            .whitespace_nowrap()
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(rth.text())
            .child(icon(ic, 12.0, false, rth.text()))
            .child(label)
    };

    let mut swatches = div()
        .id("aa-theme-swatches")
        .flex()
        .flex_wrap()
        .gap(px(7.0));
    for (i, t) in READER_THEMES.iter().enumerate() {
        let active = app.reader_theme_id == t.id;
        let id_str = t.id;
        swatches = swatches.child(
            div()
                .id(("rtheme-swatch", i))
                .w(app_th.sz(88.0))
                .p(px(7.0))
                .rounded(px(8.0))
                .bg(t.page())
                .border_2()
                .border_color(if active { t.accent() } else { t.border() })
                .cursor(CursorStyle::PointingHand)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.reader_theme_id = id_str.to_owned();
                    this.save_reader_prefs();
                    this.notify_dict_popup(cx);
                    cx.notify();
                }))
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(
                    div()
                        .text_size(gpui::rems(12.0 / 16.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.ink())
                        .child("夜读 Aa"),
                )
                .child(
                    div()
                        .text_size(gpui::rems(9.5 / 16.0))
                        .text_color(t.muted())
                        .truncate()
                        .child(t.name),
                ),
        );
    }

    for (ci, ct) in app.custom_themes.iter().enumerate() {
        let t = ct.to_reader_theme();
        let active = app.reader_theme_id == ct.id;
        let id_str = ct.id.clone();
        let name_str = ct.name.clone();
        swatches = swatches.child(
            div()
                .id(("rtheme-custom", ci))
                .w(app_th.sz(88.0))
                .p(px(7.0))
                .rounded(px(8.0))
                .bg(t.page())
                .border_2()
                .border_color(if active { t.accent() } else { t.border() })
                .cursor(CursorStyle::PointingHand)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.reader_theme_id = id_str.clone();
                    this.save_reader_prefs();
                    this.notify_dict_popup(cx);
                    cx.notify();
                }))
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .text_size(gpui::rems(12.0 / 16.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.ink())
                        .child("夜读")
                        .child(icon(Icon::Rating, 11.0, true, t.ink())),
                )
                .child(
                    div()
                        .text_size(gpui::rems(9.5 / 16.0))
                        .text_color(t.muted())
                        .truncate()
                        .child(name_str),
                ),
        );
    }

    let book_lang = app.store.open_book.as_ref().map_or(Lang::Zh, |b| b.lang);
    // 简/繁 switch: the conversion that shows the book in the other script, if it is Chinese.
    let script = app
        .store
        .open_book
        .as_ref()
        .filter(|b| b.lang.is_zh())
        .and_then(|b| {
            let dir = match &b.script.conversion {
                Some(c) => hanconv::Direction::parse(&c.direction).ok(),
                None => {
                    crate::script_view::book_direction_probing_epub(&b.chapters, b.epub.as_ref())
                }
            }?;
            Some((dir, b.script.shown, b.script.busy))
        });
    let is_custom_active = app
        .custom_themes
        .iter()
        .any(|c| c.id == app.reader_theme_id);
    let active_custom_id = app.reader_theme_id.clone();

    let is_vn = app.reader_layout == ReaderLayoutMode::VisualNovel;
    let active_tab = if app.reader_aa_tab == AaTab::Vn && !is_vn {
        AaTab::Layout
    } else {
        app.reader_aa_tab
    };
    let close_hover = with_alpha(rth.muted(), 0.18);

    let mut tab_strip = r_track()
        .child(
            r_seg("aa-tab-presets", "Presets", active_tab == AaTab::Presets).on_click(cx.listener(
                |this, _, _, cx| {
                    this.reader_aa_tab = AaTab::Presets;
                    cx.notify();
                },
            )),
        )
        .child(
            r_seg("aa-tab-layout", "Layout", active_tab == AaTab::Layout).on_click(cx.listener(
                |this, _, _, cx| {
                    this.reader_aa_tab = AaTab::Layout;
                    cx.notify();
                },
            )),
        )
        .child(
            r_seg("aa-tab-text", "Text", active_tab == AaTab::Text).on_click(cx.listener(
                |this, _, _, cx| {
                    this.reader_aa_tab = AaTab::Text;
                    cx.notify();
                },
            )),
        )
        .child(
            r_seg("aa-tab-theme", "Theme", active_tab == AaTab::Theme).on_click(cx.listener(
                |this, _, _, cx| {
                    this.reader_aa_tab = AaTab::Theme;
                    cx.notify();
                },
            )),
        );
    if is_vn {
        tab_strip = tab_strip.child(r_seg("aa-tab-vn", "VN", active_tab == AaTab::Vn).on_click(
            cx.listener(|this, _, _, cx| {
                this.reader_aa_tab = AaTab::Vn;
                cx.notify();
            }),
        ));
    }

    let vp_w = f32::from(viewport.width);
    let pop_w = (356.0 * app_th.ui_scale).min((vp_w - 28.0).max(280.0));
    let mut panel = div()
        .id("reader-aa-popover")
        .occlude()
        .absolute()
        .top(app_th.sz(52.0))
        .right(super::bars::reader_popover_right_clamped(
            linux_csd, app_th, 28.0, pop_w, vp_w,
        ))
        .w(px(pop_w))
        .max_w(px((vp_w - 28.0).max(280.0)))
        .max_h(px(
            (f32::from(viewport.height) - 72.0 * app_th.ui_scale).max(240.0)
        ))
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
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(gpui::rems(11.5 / 16.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rth.muted())
                        .child("READER APPEARANCE"),
                )
                .child(
                    div()
                        .id("aa-close-x")
                        .w(app_th.sz(24.0))
                        .h(app_th.sz(24.0))
                        .rounded(px(6.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor(CursorStyle::PointingHand)
                        .hover(move |s| s.bg(close_hover))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.reader_aa_open = false;
                            this.reader_font_dropdown = None;
                            cx.notify();
                        }))
                        .child(icon(Icon::Close, 13.0, false, rth.muted())),
                ),
        )
        .child(render_active_preset_bar(app, rth, app_th, cx))
        .child(tab_strip);

    match active_tab {
        AaTab::Presets => {
            panel = panel.child(render_presets_tab(app, window, rth, app_th, cx));
        }
        AaTab::Layout => {
            let bb = app.bottom_bar;
            let bb_chip = |id: &'static str, lbl: &'static str, on: bool| {
                div()
                    .id(id)
                    .px(px(8.0))
                    .py(px(3.5))
                    .rounded(px(6.0))
                    .bg(if on {
                        with_alpha(rth.accent(), 0.20)
                    } else {
                        with_alpha(rth.page(), 0.5)
                    })
                    .border_1()
                    .border_color(if on { rth.accent() } else { rth.border() })
                    .cursor(CursorStyle::PointingHand)
                    .text_size(gpui::rems(11.0 / 16.0))
                    .font_weight(if on {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::NORMAL
                    })
                    .text_color(if on { rth.accent() } else { rth.muted() })
                    .child(lbl)
            };
            panel = panel
                .child(
                    div()
                        .text_size(gpui::rems(11.0 / 16.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rth.muted())
                        .child("PAGE MODE"),
                )
                .child(
                    r_track()
                        .child(
                            r_seg(
                                "rlay-1",
                                "1 Pg",
                                app.reader_layout == ReaderLayoutMode::SinglePage,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.set_reader_layout(ReaderLayoutMode::SinglePage, cx);
                            })),
                        )
                        .child(
                            r_seg(
                                "rlay-2",
                                "2 Pg",
                                app.reader_layout == ReaderLayoutMode::TwoPageSpread,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.set_reader_layout(ReaderLayoutMode::TwoPageSpread, cx);
                            })),
                        )
                        .child(
                            r_seg(
                                "rlay-sc",
                                "Scroll",
                                app.reader_layout == ReaderLayoutMode::ContinuousScroll,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.set_reader_layout(ReaderLayoutMode::ContinuousScroll, cx);
                            })),
                        )
                        .when(
                            matches!(book_lang, Lang::Zh | Lang::Ja)
                                || app.reader_layout == ReaderLayoutMode::Vertical,
                            |d| {
                                d.child(
                                    r_seg(
                                        "rlay-v",
                                        "Vert",
                                        app.reader_layout == ReaderLayoutMode::Vertical,
                                    )
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.set_reader_layout(ReaderLayoutMode::Vertical, cx);
                                    })),
                                )
                            },
                        )
                        .child(
                            r_seg(
                                "rlay-vn",
                                "VN",
                                app.reader_layout == ReaderLayoutMode::VisualNovel,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.set_reader_layout(ReaderLayoutMode::VisualNovel, cx);
                            })),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(gpui::rems(12.5 / 16.0))
                                .text_color(rth.text())
                                .child("Line spacing (×)"),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(5.0))
                                .child(r_step_icon("rline-dec", Icon::Remove).on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.reader_line_height =
                                            ((this.reader_line_height - 0.1).max(1.2) * 10.0)
                                                .round()
                                                / 10.0;
                                        this.save_reader_prefs();
                                        this.close_all_popups();
                                        this.sync_numeric_inputs(cx);
                                        cx.notify();
                                    },
                                )))
                                .child(div().w(app_th.sz(52.0)).child(aa_lh_el))
                                .child(r_step_icon("rline-inc", Icon::Add).on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.reader_line_height =
                                            ((this.reader_line_height + 0.1).min(2.6) * 10.0)
                                                .round()
                                                / 10.0;
                                        this.save_reader_prefs();
                                        this.close_all_popups();
                                        this.sync_numeric_inputs(cx);
                                        cx.notify();
                                    },
                                ))),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(6.0))
                        .child(
                            div()
                                .id("rpara-lbl")
                                .min_w_0()
                                .truncate()
                                .text_size(gpui::rems(12.5 / 16.0))
                                .text_color(rth.text())
                                .tooltip(tip(
                                    "Space between paragraphs in em (clear or click Auto for default)",
                                    app_th.dark,
                                ))
                                .child("Paragraph spacing (em)"),
                        )
                        .child(
                            div()
                                .flex_none()
                                .flex()
                                .items_center()
                                .gap(px(5.0))
                                .when(app.reader_prefs.paragraph_spacing.is_some(), |d| {
                                    d.child(
                                        r_step("rpara-reset", "Auto")
                                            .px(app_th.sz(7.0))
                                            .text_size(gpui::rems(11.0 / 16.0))
                                            .text_color(rth.subtle())
                                            .tooltip(tip("Use default paragraph spacing", app_th.dark))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.reader_prefs.paragraph_spacing = None;
                                                this.save_reader_prefs();
                                                this.close_all_popups();
                                                this.sync_numeric_inputs(cx);
                                                cx.notify();
                                            })),
                                    )
                                })
                                .child(r_step_icon("rpara-dec", Icon::Remove).on_click(cx.listener(
                                    |this, _, _, cx| {
                                        let cur = this.reader_prefs.paragraph_spacing.unwrap_or_else(
                                            || {
                                                let def_em = resolved_paragraph_gap(
                                                    this.reader_font_size,
                                                    None,
                                                ) / this.reader_font_size.max(1.0);
                                                (def_em * 20.0).round() / 20.0
                                            },
                                        );
                                        this.reader_prefs.paragraph_spacing =
                                            Some(((cur - 0.05).max(0.0) * 100.0).round() / 100.0);
                                        this.save_reader_prefs();
                                        this.close_all_popups();
                                        this.sync_numeric_inputs(cx);
                                        cx.notify();
                                    },
                                )))
                                .child(div().w(app_th.sz(52.0)).child(aa_para_el))
                                .child(r_step_icon("rpara-inc", Icon::Add).on_click(cx.listener(
                                    |this, _, _, cx| {
                                        let cur = this.reader_prefs.paragraph_spacing.unwrap_or_else(
                                            || {
                                                let def_em = resolved_paragraph_gap(
                                                    this.reader_font_size,
                                                    None,
                                                ) / this.reader_font_size.max(1.0);
                                                (def_em * 20.0).round() / 20.0
                                            },
                                        );
                                        this.reader_prefs.paragraph_spacing =
                                            Some(((cur + 0.05).min(2.5) * 100.0).round() / 100.0);
                                        this.save_reader_prefs();
                                        this.close_all_popups();
                                        this.sync_numeric_inputs(cx);
                                        cx.notify();
                                    },
                                ))),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(gpui::rems(12.5 / 16.0))
                                .text_color(rth.text())
                                .child("Use book’s paragraph spacing"),
                        )
                        .child(
                            toggle_switch(
                                "aa-book-para-sp",
                                app.reader_prefs.use_book_paragraph_spacing,
                                app_th,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.reader_prefs.use_book_paragraph_spacing =
                                    !this.reader_prefs.use_book_paragraph_spacing;
                                this.reader_pages_cache_key = None;
                                this.save_reader_prefs();
                                cx.notify();
                            })),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(gpui::rems(12.5 / 16.0))
                                .text_color(rth.text())
                                .child("Remove paragraph indent"),
                        )
                        .child(
                            toggle_switch(
                                "aa-no-para-indent",
                                app.reader_prefs.no_paragraph_indent,
                                app_th,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.reader_prefs.no_paragraph_indent =
                                    !this.reader_prefs.no_paragraph_indent;
                                this.reader_pages_cache_key = None;
                                this.save_reader_prefs();
                                cx.notify();
                            })),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(gpui::rems(12.5 / 16.0))
                                .text_color(rth.text())
                                .child("Margins (×)"),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(5.0))
                                .child(r_step_icon("rmarg-dec", Icon::Remove).on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.reader_prefs.margins =
                                            ((this.reader_prefs.margins - 0.1).max(0.6) * 10.0)
                                                .round()
                                                / 10.0;
                                        this.reader_prefs.margins_h = None;
                                        this.reader_prefs.margins_v = None;
                                        this.save_reader_prefs();
                                        this.close_all_popups();
                                        this.sync_numeric_inputs(cx);
                                        cx.notify();
                                    },
                                )))
                                .child(div().w(app_th.sz(52.0)).child(aa_m_el))
                                .child(r_step_icon("rmarg-inc", Icon::Add).on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.reader_prefs.margins =
                                            ((this.reader_prefs.margins + 0.1).min(1.6) * 10.0)
                                                .round()
                                                / 10.0;
                                        this.reader_prefs.margins_h = None;
                                        this.reader_prefs.margins_v = None;
                                        this.save_reader_prefs();
                                        this.close_all_popups();
                                        this.sync_numeric_inputs(cx);
                                        cx.notify();
                                    },
                                ))),
                        ),
                )
                .child({
                    let (mh, mv) = app.effective_reader_margins_hv();
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(4.0))
                                .child(
                                    div()
                                        .text_size(gpui::rems(11.5 / 16.0))
                                        .text_color(rth.subtle())
                                        .child(format!("H {mh:.1}×")),
                                )
                                .child(r_step_icon("rmh-dec", Icon::Remove).px(px(6.0)).on_click(
                                    cx.listener(|this, _, _, cx| {
                                        let cur = this
                                            .reader_prefs
                                            .margins_h
                                            .unwrap_or(this.reader_prefs.margins);
                                        this.reader_prefs.margins_h =
                                            Some(((cur - 0.1).max(0.5) * 10.0).round() / 10.0);
                                        this.reader_pages_cache_key = None;
                                        this.save_reader_prefs();
                                        cx.notify();
                                    }),
                                ))
                                .child(r_step_icon("rmh-inc", Icon::Add).px(px(6.0)).on_click(
                                    cx.listener(|this, _, _, cx| {
                                        let cur = this
                                            .reader_prefs
                                            .margins_h
                                            .unwrap_or(this.reader_prefs.margins);
                                        this.reader_prefs.margins_h =
                                            Some(((cur + 0.1).min(2.0) * 10.0).round() / 10.0);
                                        this.reader_pages_cache_key = None;
                                        this.save_reader_prefs();
                                        cx.notify();
                                    }),
                                )),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(4.0))
                                .child(
                                    div()
                                        .text_size(gpui::rems(11.5 / 16.0))
                                        .text_color(rth.subtle())
                                        .child(format!("V {mv:.1}×")),
                                )
                                .child(r_step_icon("rmv-dec", Icon::Remove).px(px(6.0)).on_click(
                                    cx.listener(|this, _, _, cx| {
                                        let cur = this
                                            .reader_prefs
                                            .margins_v
                                            .unwrap_or(this.reader_prefs.margins);
                                        this.reader_prefs.margins_v =
                                            Some(((cur - 0.1).max(0.5) * 10.0).round() / 10.0);
                                        this.reader_pages_cache_key = None;
                                        this.save_reader_prefs();
                                        cx.notify();
                                    }),
                                ))
                                .child(r_step_icon("rmv-inc", Icon::Add).px(px(6.0)).on_click(
                                    cx.listener(|this, _, _, cx| {
                                        let cur = this
                                            .reader_prefs
                                            .margins_v
                                            .unwrap_or(this.reader_prefs.margins);
                                        this.reader_prefs.margins_v =
                                            Some(((cur + 0.1).min(2.0) * 10.0).round() / 10.0);
                                        this.reader_pages_cache_key = None;
                                        this.save_reader_prefs();
                                        cx.notify();
                                    }),
                                )),
                        )
                })
                .child({
                    let pw = app.reader_prefs.page_width.unwrap_or(780.0).round() as i32;
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(gpui::rems(12.5 / 16.0))
                                .text_color(rth.text())
                                .child(format!("Max line width ({pw} px)")),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(5.0))
                                .child(r_step_icon("rpw-dec", Icon::Remove).on_click(cx.listener(
                                    |this, _, _, cx| {
                                        let w = this.reader_prefs.page_width.unwrap_or(780.0);
                                        this.reader_prefs.page_width =
                                            Some((w - 40.0).max(480.0));
                                        this.reader_pages_cache_key = None;
                                        this.save_reader_prefs();
                                        cx.notify();
                                    },
                                )))
                                .child(r_step_icon("rpw-inc", Icon::Add).on_click(cx.listener(
                                    |this, _, _, cx| {
                                        let w = this.reader_prefs.page_width.unwrap_or(780.0);
                                        this.reader_prefs.page_width =
                                            Some((w + 40.0).min(1120.0));
                                        this.reader_pages_cache_key = None;
                                        this.save_reader_prefs();
                                        cx.notify();
                                    },
                                ))),
                        )
                })
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(
                            div()
                                .text_size(gpui::rems(12.5 / 16.0))
                                .text_color(rth.text())
                                .child("Auto-hide toolbar (Focus mode)"),
                        )
                        .child(
                            toggle_switch("aa-focus-mode", app.reader_prefs.autohide_bar, app_th)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.reader_prefs.autohide_bar =
                                        !this.reader_prefs.autohide_bar;
                                    this.reader_bar_hovered = false;
                                    this.save_reader_prefs();
                                    cx.notify();
                                })),
                        ),
                )
                .when_some(script, |d, (dir, shown, busy)| {
                    let target = crate::script_view::target_label(dir);
                    let script_name = crate::script_view::target_name(dir);
                    let caption = if busy {
                        "Converting the whole book…".to_owned()
                    } else if shown {
                        format!("Showing {script_name}. Click again for the original.")
                    } else {
                        format!("Show this book in {script_name}.")
                    };
                    let official = app.reader_prefs.official_forms;
                    d.child(
                        div()
                            .pt(px(6.0))
                            .border_t_1()
                            .border_color(rth.border())
                            .text_size(gpui::rems(11.0 / 16.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rth.muted())
                            .child("SCRIPT"),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .id("aa-script-toggle")
                                    .w(app_th.sz(40.0))
                                    .h(app_th.sz(30.0))
                                    .flex_none()
                                    .rounded(px(7.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor(CursorStyle::PointingHand)
                                    .bg(if shown {
                                        with_alpha(rth.accent(), 0.22)
                                    } else {
                                        rth.page()
                                    })
                                    .border_1()
                                    .border_color(if shown { rth.accent() } else { rth.border() })
                                    .hover(|s| s.border_color(rth.accent()))
                                    .text_size(gpui::rems(15.0 / 16.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(if shown { rth.accent() } else { rth.text() })
                                    .opacity(if busy { 0.55 } else { 1.0 })
                                    .child(target)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.toggle_reader_script(cx);
                                    })),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .whitespace_normal()
                                    .text_size(px(12.0))
                                    .text_color(rth.subtle())
                                    .child(caption),
                            ),
                    )
                    .when(dir == hanconv::Direction::S2tw, |d| {
                        d.child(
                            r_track()
                                .child(r_seg("script-common", "台 秘 了解", !official).on_click(
                                    cx.listener(|this, _, _, cx| {
                                        this.set_script_official_forms(false, cx)
                                    }),
                                ))
                                .child(r_seg("script-official", "臺 祕 瞭解", official).on_click(
                                    cx.listener(|this, _, _, cx| {
                                        this.set_script_official_forms(true, cx)
                                    }),
                                )),
                        )
                    })
                })
                .when(book_lang.is_latin(), |col| {
                    col.child(
                        div()
                            .pt(px(6.0))
                            .border_t_1()
                            .border_color(rth.border())
                            .text_size(gpui::rems(11.0 / 16.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rth.muted())
                            .child("HYPHENATION"),
                    )
                    .child(
                        hanstat_reading_core::typeset::HyphenationMode::ALL
                            .into_iter()
                            .fold(r_track(), |track, mode| {
                                let id: &'static str = match mode {
                                    hanstat_reading_core::typeset::HyphenationMode::Auto => {
                                        "lat-hyph-auto"
                                    }
                                    hanstat_reading_core::typeset::HyphenationMode::Manual => {
                                        "lat-hyph-manual"
                                    }
                                    hanstat_reading_core::typeset::HyphenationMode::Off => {
                                        "lat-hyph-off"
                                    }
                                };
                                track.child(
                                    r_seg(
                                        id,
                                        mode.title(),
                                        app.reader_prefs.latin_hyphenation == mode,
                                    )
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.reader_prefs.latin_hyphenation = mode;
                                        this.reader_pages_cache_key = None;
                                        this.save_reader_prefs();
                                        cx.notify();
                                    })),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(gpui::rems(12.5 / 16.0))
                                    .text_color(rth.text())
                                    .child("Optical margins"),
                            )
                            .child(
                                toggle_switch(
                                    "lat-opt-tog",
                                    app.reader_prefs.latin_optical_margins,
                                    app_th,
                                )
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.reader_prefs.latin_optical_margins =
                                        !this.reader_prefs.latin_optical_margins;
                                    this.reader_pages_cache_key = None;
                                    this.save_reader_prefs();
                                    cx.notify();
                                })),
                            ),
                    )
                })
                .child(
                    div()
                        .pt(px(8.0))
                        .border_t_1()
                        .border_color(rth.border())
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(
                            div()
                                .text_size(gpui::rems(11.0 / 16.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rth.muted())
                                .child("BOTTOM BAR"),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap(px(5.0))
                                .child(bb_chip("bb-pg", "Page", bb.page_number).on_click(
                                    cx.listener(|this, _, _, cx| {
                                        this.bottom_bar.page_number = !this.bottom_bar.page_number;
                                        this.save_bottom_bar();
                                        cx.notify();
                                    }),
                                ))
                                .child(bb_chip("bb-ses", "Session", bb.session_time).on_click(
                                    cx.listener(|this, _, _, cx| {
                                        this.bottom_bar.session_time =
                                            !this.bottom_bar.session_time;
                                        this.save_bottom_bar();
                                        cx.notify();
                                    }),
                                ))
                                .child({
                                    let ul = reader_unit_labels(book_lang);
                                    bb_chip("bb-ses-c", ul.session_chip, bb.session_chars)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.bottom_bar.session_chars =
                                                !this.bottom_bar.session_chars;
                                            this.save_bottom_bar();
                                            cx.notify();
                                        }))
                                })
                                .child({
                                    let ul = reader_unit_labels(book_lang);
                                    bb_chip("bb-spd", ul.speed_chip, bb.session_speed).on_click(
                                        cx.listener(|this, _, _, cx| {
                                            this.bottom_bar.session_speed =
                                                !this.bottom_bar.session_speed;
                                            this.save_bottom_bar();
                                            cx.notify();
                                        }),
                                    )
                                })
                                .child(
                                    bb_chip("bb-ch", "Chapter ETA", bb.chapter_time_left)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.bottom_bar.chapter_time_left =
                                                !this.bottom_bar.chapter_time_left;
                                            this.save_bottom_bar();
                                            cx.notify();
                                        })),
                                )
                                .child(
                                    bb_chip("bb-bk", "Book ETA", bb.book_time_left).on_click(
                                        cx.listener(|this, _, _, cx| {
                                            this.bottom_bar.book_time_left =
                                                !this.bottom_bar.book_time_left;
                                            this.save_bottom_bar();
                                            cx.notify();
                                        }),
                                    ),
                                )
                                .child(bb_chip("bb-ch-pct", "Chapter %", bb.chapter_percent).on_click(
                                    cx.listener(|this, _, _, cx| {
                                        this.bottom_bar.chapter_percent =
                                            !this.bottom_bar.chapter_percent;
                                        this.save_bottom_bar();
                                        cx.notify();
                                    }),
                                ))
                                .child(bb_chip("bb-bk-pct", "Book %", bb.book_percent).on_click(
                                    cx.listener(|this, _, _, cx| {
                                        this.bottom_bar.book_percent =
                                            !this.bottom_bar.book_percent;
                                        this.save_bottom_bar();
                                        cx.notify();
                                    }),
                                ))
                                .child({
                                    let ul = reader_unit_labels(book_lang);
                                    bb_chip("bb-ch-c", ul.chapter_chip, bb.chapter_chars).on_click(
                                        cx.listener(|this, _, _, cx| {
                                            this.bottom_bar.chapter_chars =
                                                !this.bottom_bar.chapter_chars;
                                            this.save_bottom_bar();
                                            cx.notify();
                                        }),
                                    )
                                })
                                .child({
                                    let ul = reader_unit_labels(book_lang);
                                    bb_chip("bb-bk-c", ul.book_chip, bb.book_chars).on_click(
                                        cx.listener(|this, _, _, cx| {
                                            this.bottom_bar.book_chars = !this.bottom_bar.book_chars;
                                            this.save_bottom_bar();
                                            cx.notify();
                                        }),
                                    )
                                })
                                .child(bb_chip("bb-goal", "Goal bar", bb.goal_bar).on_click(
                                    cx.listener(|this, _, _, cx| {
                                        this.bottom_bar.goal_bar = !this.bottom_bar.goal_bar;
                                        this.save_bottom_bar();
                                        cx.notify();
                                    }),
                                )),
                        ),
                );
        }
        AaTab::Vn => {
            let vn = &app.reader_prefs.vn;
            let card_w = app.reader_prefs.page_width.unwrap_or(780.0).round() as i32;
            let cps = vn.reveal_cps.clamp(15.0, 120.0).round() as i32;
            let vn_toggle = |id: &'static str, on: bool| toggle_switch(id, on, app_th);
            panel = panel.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(9.0))
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(rth.subtle())
                            .child("Text style"),
                    )
                    .child(
                        r_track().children(
                            [
                                ("style-wisteria", "Wisteria", VnStyle::Wisteria),
                                ("style-afterglow", "Afterglow", VnStyle::Afterglow),
                                ("style-moon", "Moon Gate", VnStyle::MoonGate),
                            ]
                            .into_iter()
                            .map(|(id, label, style)| {
                                r_seg(id, label, vn.style == style).on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.reader_prefs.vn.style = style;
                                        this.save_reader_prefs();
                                        cx.notify();
                                    },
                                ))
                            }),
                        ),
                    )
                    .when(vn.style == VnStyle::MoonGate && app.vn_art.movable(), |d| {
                        d.child(
                            div()
                                .text_size(px(11.0))
                                .text_color(rth.subtle())
                                .child("Drag the image inside the circle to frame it."),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .text_size(px(12.0))
                            .text_color(rth.subtle())
                            .child("Background for this book")
                            .child(
                                r_step_with_icon("vn-import", Icon::Picture, "Import image…")
                                    .on_click(
                                        cx.listener(|this, _, _, cx| this.import_vn_background(cx)),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(1.0))
                                    .child(
                                        div()
                                            .text_size(px(12.0))
                                            .text_color(rth.text())
                                            .child("Use chapter illustrations"),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(10.5))
                                            .text_color(rth.subtle())
                                            .child("Shows Moonlight until the first illustration."),
                                    ),
                            )
                            .child(
                                toggle_switch(
                                    "vn-chapter",
                                    app.vn_background() == "chapter",
                                    app_th,
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        let next = if this.vn_background() == "chapter" {
                                            "moon"
                                        } else {
                                            "chapter"
                                        };
                                        this.select_vn_background(next.into(), cx);
                                    },
                                )),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(rth.text())
                            .child("Solid background · Reader theme"),
                    )
                    .child(
                        r_track().children(
                            [
                                ("page", "Paper", rth.page()),
                                ("desk", "Margins", rth.desk()),
                                ("bar", "Toolbar", rth.bar()),
                            ]
                            .into_iter()
                            .map(|(id, label, color)| {
                                r_seg(id, label, app.vn_background() == id)
                                    .gap(px(5.0))
                                    .child(
                                        div()
                                            .size(px(14.0))
                                            .flex_none()
                                            .rounded_full()
                                            .bg(color)
                                            .border_1()
                                            .border_color(rth.muted()),
                                    )
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.select_vn_background(id.into(), cx);
                                    }))
                            }),
                        ),
                    )
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(rth.text())
                            .child("Background images"),
                    )
                    .child(
                        div().flex().flex_wrap().gap(px(7.0)).children(
                            app.vn_art
                                .previews
                                .iter()
                                .enumerate()
                                .map(|(i, (key, label, art))| {
                                    let active = key == app.vn_background();
                                    let key = key.clone();
                                    let own =
                                        (YeduApp::is_own_background(&key)).then(|| key.clone());
                                    div()
                                        .id(("vn-preview", i))
                                        .relative()
                                        .w(gpui::relative(0.30))
                                        .rounded(px(8.0))
                                        .bg(rth.desk())
                                        .border_2()
                                        .border_color(if active {
                                            rth.accent()
                                        } else {
                                            rth.border()
                                        })
                                        .overflow_hidden()
                                        .cursor(CursorStyle::PointingHand)
                                        .child(
                                            img(art.clone())
                                                .h(px(47.0))
                                                .w_full()
                                                .rounded_t(px(6.0))
                                                .object_fit(ObjectFit::Cover),
                                        )
                                        .child(
                                            div()
                                                .py(px(3.0))
                                                .text_center()
                                                .text_color(if active {
                                                    rth.accent()
                                                } else {
                                                    rth.subtle()
                                                })
                                                .text_size(px(11.0))
                                                .child(label.clone()),
                                        )
                                        .when_some(own, |d, id| {
                                            d.child(
                                                div()
                                                    .id(("vn-preview-del", i))
                                                    .absolute()
                                                    .top(px(3.0))
                                                    .right(px(3.0))
                                                    .p(px(3.0))
                                                    .rounded(px(4.0))
                                                    .bg(rth.desk())
                                                    .tooltip(tip(
                                                        "Delete imported background",
                                                        app_th.dark,
                                                    ))
                                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                                        cx.stop_propagation()
                                                    })
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        cx.stop_propagation();
                                                        this.ask_delete_file(
                                                            "vn_bg",
                                                            id.clone(),
                                                            String::new(),
                                                            cx,
                                                        );
                                                    }))
                                                    .child(icon(
                                                        Icon::Delete,
                                                        11.0,
                                                        false,
                                                        rth.muted(),
                                                    )),
                                            )
                                        })
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.select_vn_background(key.clone(), cx);
                                        }))
                                }),
                        ),
                    )
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(rth.text())
                            .child("Text per slide"),
                    )
                    .children(
                        [
                            [
                                ("vn-g1", "1 sentence", VnGrouping::OneSentence),
                                ("vn-g2", "2 sentences", VnGrouping::TwoSentences),
                            ],
                            [
                                ("vn-g3", "3 sentences", VnGrouping::ThreeSentences),
                                ("vn-gp", "Whole paragraph", VnGrouping::Paragraph),
                            ],
                        ]
                        .into_iter()
                        .map(|row| {
                            r_track().children(row.into_iter().map(|(id, label, grouping)| {
                                r_seg(id, label, vn.grouping == grouping).on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.reader_prefs.vn.grouping = grouping;
                                        this.update_vn_slicing(cx);
                                    },
                                ))
                            }))
                        }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(gpui::rems(12.0 / 16.0))
                                    .text_color(rth.text())
                                    .child("Keep quoted dialogue together"),
                            )
                            .child(vn_toggle("vn-keep-dlg", vn.keep_dialogue).on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.reader_prefs.vn.keep_dialogue =
                                        !this.reader_prefs.vn.keep_dialogue;
                                    this.update_vn_slicing(cx);
                                }),
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .text_size(gpui::rems(12.0 / 16.0))
                                    .text_color(rth.text())
                                    .child("Card position"),
                            )
                            .child(
                                r_track()
                                    .w(app_th.sz(150.0))
                                    .child(
                                        r_seg(
                                            "vn-pos-c",
                                            "Centre",
                                            vn.placement == VnPlacement::Center,
                                        )
                                        .on_click(
                                            cx.listener(|this, _, _, cx| {
                                                this.reader_prefs.vn.placement =
                                                    VnPlacement::Center;
                                                this.save_reader_prefs();
                                                cx.notify();
                                            }),
                                        ),
                                    )
                                    .child(
                                        r_seg(
                                            "vn-pos-b",
                                            "Bottom",
                                            vn.placement == VnPlacement::Bottom,
                                        )
                                        .on_click(
                                            cx.listener(|this, _, _, cx| {
                                                this.reader_prefs.vn.placement =
                                                    VnPlacement::Bottom;
                                                this.save_reader_prefs();
                                                cx.notify();
                                            }),
                                        ),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .text_size(gpui::rems(12.0 / 16.0))
                                    .text_color(rth.text())
                                    .child("Context lines"),
                            )
                            .child(
                                r_track()
                                    .w(app_th.sz(150.0))
                                    .child(
                                        r_seg("vn-ctx-0", "Off", vn.context_lines == 0).on_click(
                                            cx.listener(|this, _, _, cx| {
                                                this.reader_prefs.vn.context_lines = 0;
                                                this.save_reader_prefs();
                                                cx.notify();
                                            }),
                                        ),
                                    )
                                    .child(r_seg("vn-ctx-1", "1", vn.context_lines == 1).on_click(
                                        cx.listener(|this, _, _, cx| {
                                            this.reader_prefs.vn.context_lines = 1;
                                            this.save_reader_prefs();
                                            cx.notify();
                                        }),
                                    ))
                                    .child(r_seg("vn-ctx-2", "2", vn.context_lines >= 2).on_click(
                                        cx.listener(|this, _, _, cx| {
                                            this.reader_prefs.vn.context_lines = 2;
                                            this.save_reader_prefs();
                                            cx.notify();
                                        }),
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .text_size(gpui::rems(12.0 / 16.0))
                                    .text_color(rth.text())
                                    .child(if vn.typewriter {
                                        format!("Typewriter · {cps}/s")
                                    } else {
                                        "Typewriter reveal".to_owned()
                                    }),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(5.0))
                                    .when(vn.typewriter, |r| {
                                        r.child(r_step_icon("vn-cps-dec", Icon::Remove).on_click(
                                            cx.listener(|this, _, _, cx| {
                                                this.reader_prefs.vn.reveal_cps =
                                                    (this.reader_prefs.vn.reveal_cps - 5.0)
                                                        .max(15.0);
                                                this.save_reader_prefs();
                                                cx.notify();
                                            }),
                                        ))
                                        .child(
                                            r_step_icon("vn-cps-inc", Icon::Add).on_click(
                                                cx.listener(|this, _, _, cx| {
                                                    this.reader_prefs.vn.reveal_cps =
                                                        (this.reader_prefs.vn.reveal_cps + 5.0)
                                                            .min(120.0);
                                                    this.save_reader_prefs();
                                                    cx.notify();
                                                }),
                                            ),
                                        )
                                    })
                                    .child(vn_toggle("vn-tw-tog", vn.typewriter).on_click(
                                        cx.listener(|this, _, _, cx| {
                                            this.reader_prefs.vn.typewriter =
                                                !this.reader_prefs.vn.typewriter;
                                            this.vn_reveal_start = None;
                                            this.save_reader_prefs();
                                            cx.notify();
                                        }),
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(gpui::rems(12.0 / 16.0))
                                    .text_color(rth.text())
                                    .child("Click card or stage to advance"),
                            )
                            .child(vn_toggle("vn-click-adv", vn.click_to_advance).on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.reader_prefs.vn.click_to_advance =
                                        !this.reader_prefs.vn.click_to_advance;
                                    this.save_reader_prefs();
                                    cx.notify();
                                }),
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .items_center()
                            .text_color(rth.text())
                            .text_size(px(12.0))
                            .child("Speaker nameplates")
                            .child(vn_toggle("vn-names", vn.nameplates).on_click(cx.listener(
                                |this, _, _, cx| {
                                    this.reader_prefs.vn.nameplates =
                                        !this.reader_prefs.vn.nameplates;
                                    this.save_reader_prefs();
                                    cx.notify();
                                },
                            ))),
                    )
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .items_center()
                            .text_color(rth.text())
                            .text_size(px(12.0))
                            .child("Scene transitions")
                            .child(vn_toggle("vn-fade", vn.transitions).on_click(cx.listener(
                                |this, _, _, cx| {
                                    this.reader_prefs.vn.transitions =
                                        !this.reader_prefs.vn.transitions;
                                    this.save_reader_prefs();
                                    cx.notify();
                                },
                            ))),
                    )
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .items_center()
                            .text_color(rth.text())
                            .text_size(px(12.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(5.0))
                                    .child(icon(Icon::AutoAdvance, 15., false, rth.subtle()))
                                    .child("Auto-advance"),
                            )
                            .child(
                                vn_toggle("vn-run", app.vn_auto.running).on_click(cx.listener(
                                    |this, _, _, cx| {
                                        if this.vn_auto.running {
                                            this.stop_vn_auto();
                                        } else {
                                            this.vn_auto.running = true;
                                        }
                                        cx.notify();
                                    },
                                )),
                            ),
                    )
                    .child(
                        r_track().children(
                            [
                                ("vn-delay", "Reading delay", false),
                                ("vn-speech", "After speech", true),
                            ]
                            .into_iter()
                            .map(|(id, label, voice)| {
                                r_seg(id, label, vn.auto_voice == voice).on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        let running = this.vn_auto.running;
                                        this.stop_vn_auto();
                                        this.vn_auto.running = running;
                                        this.reader_prefs.vn.auto_voice = voice;
                                        this.save_reader_prefs();
                                        cx.notify();
                                    },
                                ))
                            }),
                        ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .text_color(rth.text())
                            .text_size(px(12.0))
                            .child(format!(
                                "{} · {} s",
                                if vn.auto_voice {
                                    "Image delay"
                                } else {
                                    "Reading delay"
                                },
                                vn.auto_seconds.clamp(1, 30)
                            ))
                            .child(
                                div().flex().gap(px(5.0)).children(
                                    [
                                        ("vn-slower", Icon::Remove, -1i16),
                                        ("vn-faster", Icon::Add, 1),
                                    ]
                                    .into_iter()
                                    .map(|(id, ic, delta)| {
                                        r_step_icon(id, ic).on_click(cx.listener(
                                            move |this, _, _, cx| {
                                                this.reader_prefs.vn.auto_seconds =
                                                    (i16::from(this.reader_prefs.vn.auto_seconds)
                                                        + delta)
                                                        .clamp(1, 30)
                                                        as u8;
                                                this.save_reader_prefs();
                                                cx.notify();
                                            },
                                        ))
                                    }),
                                ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(gpui::rems(12.0 / 16.0))
                                    .text_color(rth.text())
                                    .child("Speak each line and pause"),
                            )
                            .child(vn_toggle("vn-voice-step", vn.voice_on_step).on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.tts.stop();
                                    this.reader_tts_playing = false;
                                    this.reader_prefs.vn.voice_on_step =
                                        !this.reader_prefs.vn.voice_on_step;
                                    this.save_reader_prefs();
                                    cx.notify();
                                }),
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .text_color(rth.text())
                            .text_size(px(12.0))
                            .child("Vertical text inside VN card")
                            .child(
                                vn_toggle("vn-vert-tog", app.reader_prefs.vn_vertical).on_click(
                                    cx.listener(|this, _, _, cx| {
                                        this.reader_prefs.vn_vertical =
                                            !this.reader_prefs.vn_vertical;
                                        this.save_reader_prefs();
                                        cx.notify();
                                    }),
                                ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(gpui::rems(12.0 / 16.0))
                                    .text_color(rth.text())
                                    .child(format!("Card width · {card_w} px")),
                            )
                            .child(
                                div()
                                    .flex()
                                    .gap(px(6.0))
                                    .child(r_step_icon("vn-cw-dec", Icon::Remove).on_click(
                                        cx.listener(|this, _, _, cx| {
                                            let w = this.reader_prefs.page_width.unwrap_or(780.0);
                                            this.reader_prefs.page_width =
                                                Some((w - 40.0).max(480.0));
                                            this.save_reader_prefs();
                                            cx.notify();
                                        }),
                                    ))
                                    .child(r_step_icon("vn-cw-inc", Icon::Add).on_click(
                                        cx.listener(|this, _, _, cx| {
                                            let w = this.reader_prefs.page_width.unwrap_or(780.0);
                                            this.reader_prefs.page_width =
                                                Some((w + 40.0).min(1100.0));
                                            this.save_reader_prefs();
                                            cx.notify();
                                        }),
                                    )),
                            ),
                    ),
            );
        }
        AaTab::Text => {
            panel = panel
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(gpui::rems(12.5 / 16.0))
                                .text_color(rth.text())
                                .child("Text size (px)"),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(5.0))
                                .child(r_step_icon("rfont-dec", Icon::Remove).on_click(
                                    cx.listener(|this, _, _, cx| {
                                        this.reader_font_size = hanstat_sync::lan::clamp_text_size(
                                            this.reader_font_size - 2.0,
                                        );
                                        this.save_reader_prefs();
                                        this.close_all_popups();
                                        this.sync_numeric_inputs(cx);
                                        cx.notify();
                                    }),
                                ))
                                .child(div().w(app_th.sz(52.0)).child(aa_fs_el))
                                .child(r_step_icon("rfont-inc", Icon::Add).on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.reader_font_size = hanstat_sync::lan::clamp_text_size(
                                            this.reader_font_size + 2.0,
                                        );
                                        this.save_reader_prefs();
                                        this.close_all_popups();
                                        this.sync_numeric_inputs(cx);
                                        cx.notify();
                                    },
                                ))),
                        ),
                )
                .child(
                    div()
                        .text_size(gpui::rems(11.0 / 16.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rth.muted())
                        .child("WORD HIGHLIGHTING"),
                )
                .child(
                    r_track()
                        .child(
                            r_seg(
                                "wh-off",
                                WordHighlightMode::Off.label(),
                                app.reader_word_highlights == WordHighlightMode::Off,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.reader_word_highlights = WordHighlightMode::Off;
                                this.save_reader_prefs();
                                cx.notify();
                            })),
                        )
                        .child(
                            r_seg(
                                "wh-unk",
                                WordHighlightMode::UnknownOnly.label(),
                                app.reader_word_highlights == WordHighlightMode::UnknownOnly,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.reader_word_highlights = WordHighlightMode::UnknownOnly;
                                this.save_reader_prefs();
                                cx.notify();
                            })),
                        )
                        .child(
                            r_seg(
                                "wh-anki",
                                WordHighlightMode::ByAnkiStatus.label(),
                                app.reader_word_highlights == WordHighlightMode::ByAnkiStatus,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.reader_word_highlights = WordHighlightMode::ByAnkiStatus;
                                this.save_reader_prefs();
                                cx.notify();
                            })),
                        ),
                )
                .when(
                    app.reader_word_highlights != WordHighlightMode::Off,
                    |col| {
                        let ul = app.reader_prefs.highlight_underline;
                        let mask = app.reader_prefs.highlight_statuses;
                        col.child(
                            r_track()
                                .child(r_seg("wh-style-bg", "Background", !ul).on_click(
                                    cx.listener(|this, _, _, cx| {
                                        this.reader_prefs.highlight_underline = false;
                                        this.save_reader_prefs();
                                        cx.notify();
                                    }),
                                ))
                                .child(r_seg("wh-style-ul", "Underline", ul).on_click(
                                    cx.listener(|this, _, _, cx| {
                                        this.reader_prefs.highlight_underline = true;
                                        this.save_reader_prefs();
                                        cx.notify();
                                    }),
                                )),
                        )
                        .when(
                            app.reader_word_highlights == WordHighlightMode::ByAnkiStatus,
                            |c| {
                                use crate::reader_state::{
                                    HL_STATUS_LEARNING, HL_STATUS_MATURE, HL_STATUS_NEW,
                                    HL_STATUS_NOT_IN_ANKI, HL_STATUS_YOUNG,
                                };
                                let chips: [(&str, &str, u8); 5] = [
                                    ("wh-st-not", "Not in Anki", HL_STATUS_NOT_IN_ANKI),
                                    ("wh-st-new", "New", HL_STATUS_NEW),
                                    ("wh-st-lrn", "Learning", HL_STATUS_LEARNING),
                                    ("wh-st-yng", "Young", HL_STATUS_YOUNG),
                                    ("wh-st-mat", "Mature", HL_STATUS_MATURE),
                                ];
                                let mut row = div().flex().flex_wrap().gap(px(4.0));
                                for (cid, lbl, bit) in chips {
                                    let on = (mask & bit) != 0;
                                    row = row.child(
                                        div()
                                            .id(cid)
                                            .px(px(7.0))
                                            .py(px(3.0))
                                            .rounded(px(5.0))
                                            .text_size(gpui::rems(11.0 / 16.0))
                                            .cursor(CursorStyle::PointingHand)
                                            .bg(if on {
                                                with_alpha(rth.accent(), 0.22)
                                            } else {
                                                rth.desk()
                                            })
                                            .border_1()
                                            .border_color(if on {
                                                with_alpha(rth.accent(), 0.55)
                                            } else {
                                                rth.border()
                                            })
                                            .text_color(if on { rth.text() } else { rth.muted() })
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.reader_prefs.highlight_statuses ^= bit;
                                                this.save_reader_prefs();
                                                cx.notify();
                                            }))
                                            .child(lbl),
                                    );
                                }
                                c.child(row)
                            },
                        )
                    },
                )
                .when(
                    app.store.open_book.as_ref().is_some_and(|b| b.lang.is_ja()),
                    |col| {
                        col.child(
                            div()
                                .text_size(gpui::rems(11.0 / 16.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rth.muted())
                                .child("FURIGANA"),
                        )
                        .child(
                            r_track()
                                .child(
                                    r_seg(
                                        "ja-furi-unk",
                                        FuriganaMode::UnknownOnly.label(),
                                        app.reader_furigana == FuriganaMode::UnknownOnly,
                                    )
                                    .on_click(cx.listener(
                                        |this, _, _, cx| {
                                            this.reader_furigana = FuriganaMode::UnknownOnly;
                                            this.save_reader_prefs();
                                            cx.notify();
                                        },
                                    )),
                                )
                                .child(
                                    r_seg(
                                        "ja-furi-all",
                                        FuriganaMode::AllKanji.label(),
                                        app.reader_furigana == FuriganaMode::AllKanji,
                                    )
                                    .on_click(cx.listener(
                                        |this, _, _, cx| {
                                            this.reader_furigana = FuriganaMode::AllKanji;
                                            this.save_reader_prefs();
                                            cx.notify();
                                        },
                                    )),
                                )
                                .child(
                                    r_seg(
                                        "ja-furi-off",
                                        FuriganaMode::Off.label(),
                                        app.reader_furigana == FuriganaMode::Off,
                                    )
                                    .on_click(cx.listener(
                                        |this, _, _, cx| {
                                            this.reader_furigana = FuriganaMode::Off;
                                            this.save_reader_prefs();
                                            cx.notify();
                                        },
                                    )),
                                ),
                        )
                    },
                )
                .when(matches!(book_lang, Lang::Zh | Lang::Ja), |d| {
                    d.child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(gpui::rems(12.5 / 16.0))
                                    .text_color(rth.text())
                                    .child("Show pronunciation guides (<ruby>)"),
                            )
                            .child(
                                toggle_switch("aa-show-ruby", app.reader_prefs.show_ruby, app_th)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.reader_prefs.show_ruby = !this.reader_prefs.show_ruby;
                                        this.save_reader_prefs();
                                        cx.notify();
                                    })),
                            ),
                    )
                })
                .child({
                    let default_trad = app.store.open_book.as_ref().is_some_and(|b| {
                        b.script_lang() == hanstat_reading_core::typeset::ScriptLang::ZhHant
                    });
                    let font_trad = match app.reader_font_script_override {
                        Some(hanstat_reading_core::typeset::ScriptLang::ZhHant) => true,
                        Some(hanstat_reading_core::typeset::ScriptLang::ZhHans) => false,
                        _ => default_trad,
                    };
                    let slots: &[ReaderFontSlot] = if book_lang.is_latin() {
                        &[ReaderFontSlot::Serif, ReaderFontSlot::Sans]
                    } else {
                        &[
                            ReaderFontSlot::Serif,
                            ReaderFontSlot::Sans,
                            ReaderFontSlot::Kai,
                        ]
                    };
                    let mut font_section = div()
                        .flex()
                        .flex_col()
                        .gap(px(7.0))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .text_size(gpui::rems(11.0 / 16.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rth.muted())
                                        .child("FONTS"),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(5.0))
                                        .child(
                                            r_step_with_icon("rfont-add-file", Icon::Add, "Add…")
                                                .h(app_th.sz(22.0))
                                                .px(app_th.sz(7.0))
                                                .text_size(gpui::rems(10.5 / 16.0))
                                                .tooltip(tip(
                                                    "Import a .ttf, .otf, or .ttc font file",
                                                    app_th.dark,
                                                ))
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.import_user_font_dialog(cx);
                                                })),
                                        )
                                        .child(
                                            r_track()
                                                .child(
                                                    r_seg(
                                                        "rfont-body-serif",
                                                        "Serif",
                                                        !app.reader_prefs.sans_default,
                                                    )
                                                    .px(app_th.sz(8.0))
                                                    .h(app_th.sz(22.0))
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        if this.reader_prefs.sans_default {
                                                            this.reader_prefs.sans_default = false;
                                                            this.save_reader_prefs();
                                                            this.reader_pages_cache_key = None;
                                                            cx.notify();
                                                        }
                                                    })),
                                                )
                                                .child(
                                                    r_seg(
                                                        "rfont-body-sans",
                                                        "Sans",
                                                        app.reader_prefs.sans_default,
                                                    )
                                                    .px(app_th.sz(8.0))
                                                    .h(app_th.sz(22.0))
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        if !this.reader_prefs.sans_default {
                                                            this.reader_prefs.sans_default = true;
                                                            this.save_reader_prefs();
                                                            this.reader_pages_cache_key = None;
                                                            cx.notify();
                                                        }
                                                    })),
                                                ),
                                        ),
                                ),
                        )
                        .when(book_lang.is_zh(), |d| {
                            d.child(
                                r_track()
                                    .child(
                                        r_seg("rfont-zh-hans", "简体 (zh-Hans)", !font_trad)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.reader_font_script_override = Some(
                                                hanstat_reading_core::typeset::ScriptLang::ZhHans,
                                            );
                                                cx.notify();
                                            })),
                                    )
                                    .child(
                                        r_seg("rfont-zh-hant", "繁體 (zh-Hant)", font_trad)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.reader_font_script_override = Some(
                                                hanstat_reading_core::typeset::ScriptLang::ZhHant,
                                            );
                                                cx.notify();
                                            })),
                                    ),
                            )
                        });

                    for &slot in slots {
                        let is_open = app.reader_font_dropdown == Some(slot);
                        // Korean books take Chinese fonts in the Kai slot.
                        let want = if book_lang.is_ko() && slot == ReaderFontSlot::Kai {
                            Lang::Zh
                        } else {
                            book_lang
                        };
                        let explicit =
                            slot_pref_for_script(&app.reader_prefs, slot, book_lang, font_trad);
                        let active_name = crate::fonts::chosen_slot_font_name_for_script(
                            &app.reader_prefs,
                            &app.reader_fonts,
                            slot,
                            book_lang,
                            font_trad,
                        );
                        let default_name =
                            default_font_for_slot(&app.reader_fonts, slot, book_lang);
                        let preview_sample = font_preview_sample(want, font_trad);
                        let shown_label = app
                            .reader_fonts
                            .iter()
                            .find(|f| f.name.eq_ignore_ascii_case(&active_name))
                            .map(|f| f.label())
                            .unwrap_or_else(|| {
                                if app.reader_fonts_scanned && explicit.is_some() {
                                    format!("{active_name} (not installed)")
                                } else {
                                    active_name.clone()
                                }
                            });
                        let btn_hover = with_alpha(rth.muted(), 0.16);
                        let item_hover = with_alpha(rth.muted(), 0.16);
                        let item_active_bg = with_alpha(rth.accent(), 0.16);

                        let mut row_wrap = div().flex().flex_col().gap(px(4.0)).child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .id(("rfont-lbl", slot as usize))
                                        .w(app_th.sz(68.0))
                                        .flex_none()
                                        .text_size(gpui::rems(12.0 / 16.0))
                                        .text_color(rth.subtle())
                                        .when(slot == ReaderFontSlot::Kai, |d| {
                                            d.tooltip(tip(
                                        if book_lang.is_ja() {
                                            "For textbook-style text (教科書体)"
                                        } else {
                                            "For Kai (楷), Fangsong (仿宋), and Chinese emphasis"
                                        },
                                        app_th.dark,
                                    ))
                                        })
                                        .child(
                                            if book_lang.is_ja() && slot == ReaderFontSlot::Kai {
                                                "Textbook"
                                            } else {
                                                slot.label()
                                            },
                                        ),
                                )
                                .child(
                                    div()
                                        .id(SharedString::from(format!(
                                            "rfont-dd-{}",
                                            slot.id_suffix()
                                        )))
                                        .flex_1()
                                        .min_w_0()
                                        .h(app_th.sz(28.0))
                                        .px(app_th.sz(9.0))
                                        .rounded(px(7.0))
                                        .bg(rth.desk())
                                        .border_1()
                                        .border_color(if is_open {
                                            rth.accent()
                                        } else {
                                            rth.border()
                                        })
                                        .cursor(CursorStyle::PointingHand)
                                        .hover(move |s| s.bg(btn_hover))
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap(px(6.0))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.reader_font_dropdown =
                                                if this.reader_font_dropdown == Some(slot) {
                                                    None
                                                } else {
                                                    crate::fonts::load_listed_fonts(
                                                        &mut this.reader_fonts,
                                                        &[want],
                                                        cx,
                                                    );
                                                    Some(slot)
                                                };
                                            cx.notify();
                                        }))
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .truncate()
                                                .text_size(gpui::rems(12.0 / 16.0))
                                                .text_color(rth.text())
                                                .child(shown_label),
                                        )
                                        .child(icon(
                                            if is_open {
                                                Icon::Collapse
                                            } else {
                                                Icon::Expand
                                            },
                                            11.0,
                                            false,
                                            rth.muted(),
                                        )),
                                ),
                        );

                        if is_open {
                            let matching: Vec<_> =
                                app.reader_fonts.iter().filter(|f| f.fits(want)).collect();
                            let is_default_sel = explicit.is_none();
                            let mut menu = div()
                                .id(SharedString::from(format!(
                                    "rfont-menu-{}",
                                    slot.id_suffix()
                                )))
                                .max_h(px(210.0))
                                .overflow_y_scroll()
                                .p(px(4.0))
                                .rounded(px(8.0))
                                .bg(rth.desk())
                                .border_1()
                                .border_color(rth.border())
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
                                .child(
                                    div()
                                        .id(SharedString::from(format!(
                                            "rfont-opt-default-{}",
                                            slot.id_suffix()
                                        )))
                                        .px(px(8.0))
                                        .py(px(5.0))
                                        .rounded(px(6.0))
                                        .bg(if is_default_sel {
                                            item_active_bg
                                        } else {
                                            with_alpha(rth.desk(), 0.0)
                                        })
                                        .cursor(CursorStyle::PointingHand)
                                        .hover(move |s| s.bg(item_hover))
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap(px(6.0))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.set_reader_font(slot, None, cx);
                                        }))
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .truncate()
                                                .text_size(gpui::rems(12.0 / 16.0))
                                                .font_weight(if is_default_sel {
                                                    FontWeight::SEMIBOLD
                                                } else {
                                                    FontWeight::NORMAL
                                                })
                                                .text_color(if is_default_sel {
                                                    rth.accent()
                                                } else {
                                                    rth.subtle()
                                                })
                                                .child(format!("Default ({default_name})")),
                                        )
                                        .when(is_default_sel, |d| {
                                            d.child(icon(Icon::Confirm, 11.0, false, rth.accent()))
                                        }),
                                );

                            for (fi, fam) in matching.iter().enumerate() {
                                let fam_name = fam.name.clone();
                                let fam_name_del = fam.name.clone();
                                let fam_label = fam.label();
                                let fam_render = SharedString::from(fam.render_family().to_owned());
                                let user_imported = fam.is_user_imported();
                                let selected =
                                    explicit.is_some_and(|e| e.eq_ignore_ascii_case(&fam_name));
                                menu = menu.child(
                                    div()
                                        .id((
                                            SharedString::from(format!(
                                                "rfont-opt-{}",
                                                slot.id_suffix()
                                            )),
                                            fi,
                                        ))
                                        .px(px(8.0))
                                        .py(px(5.0))
                                        .rounded(px(6.0))
                                        .bg(if selected {
                                            item_active_bg
                                        } else {
                                            with_alpha(rth.desk(), 0.0)
                                        })
                                        .cursor(CursorStyle::PointingHand)
                                        .hover(move |s| s.bg(item_hover))
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap(px(6.0))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.set_reader_font(slot, Some(fam_name.clone()), cx);
                                        }))
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .flex()
                                                .flex_col()
                                                .gap(px(1.0))
                                                .child(
                                                    div()
                                                        .truncate()
                                                        .text_size(gpui::rems(12.0 / 16.0))
                                                        .font_weight(if selected {
                                                            FontWeight::SEMIBOLD
                                                        } else {
                                                            FontWeight::NORMAL
                                                        })
                                                        .text_color(if selected {
                                                            rth.accent()
                                                        } else {
                                                            rth.text()
                                                        })
                                                        .child(fam_label),
                                                )
                                                .child(
                                                    div()
                                                        .font_family(fam_render)
                                                        .truncate()
                                                        .text_size(gpui::rems(11.0 / 16.0))
                                                        .text_color(rth.muted())
                                                        .child(preview_sample),
                                                ),
                                        )
                                        .when(user_imported, |d| {
                                            d.child(
                                                div()
                                                    .id((
                                                        SharedString::from(format!(
                                                            "rfont-del-{}",
                                                            slot.id_suffix()
                                                        )),
                                                        fi,
                                                    ))
                                                    .p(px(3.0))
                                                    .rounded(px(4.0))
                                                    .cursor(CursorStyle::PointingHand)
                                                    .tooltip(tip(
                                                        "Remove imported font",
                                                        app_th.dark,
                                                    ))
                                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                                        cx.stop_propagation()
                                                    })
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.ask_delete_file(
                                                            "font",
                                                            fam_name_del.clone(),
                                                            fam_name_del.clone(),
                                                            cx,
                                                        );
                                                    }))
                                                    .child(icon(
                                                        Icon::Delete,
                                                        11.0,
                                                        false,
                                                        rth.muted(),
                                                    )),
                                            )
                                        })
                                        .when(selected, |d| {
                                            d.child(icon(Icon::Confirm, 11.0, false, rth.accent()))
                                        }),
                                );
                            }
                            // Curated downloadable fonts for this language not yet installed
                            let dl_offers: Vec<&'static hanstat::models::Model> =
                                hanstat::models::all()
                                    .into_iter()
                                    .filter(|m| {
                                        hanstat::models::FONT_DOWNLOADS.iter().any(|spec| {
                                            spec.model.id == m.id
                                                && (spec.lang == want
                                                    || (spec.lang.is_latin() && want.is_latin()))
                                                && !matching.iter().any(|f| {
                                                    f.name.eq_ignore_ascii_case(spec.family)
                                                })
                                        })
                                    })
                                    .collect();
                            if !dl_offers.is_empty() {
                                menu = menu.child(
                                    div()
                                        .px(px(9.0))
                                        .pt(px(6.0))
                                        .pb(px(2.0))
                                        .text_size(gpui::rems(10.0 / 16.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rth.muted())
                                        .child("DOWNLOADABLE FONTS"),
                                );
                                for (di, dl_model) in dl_offers.into_iter().enumerate() {
                                    let spec = hanstat::models::FONT_DOWNLOADS
                                        .iter()
                                        .find(|s| s.model.id == dl_model.id);
                                    let label = spec.map(|s| s.label).unwrap_or(dl_model.title);
                                    let mb = dl_model.total_bytes() as f64 / 1_000_000.0;
                                    let is_dl =
                                        app.model_downloading.as_deref() == Some(dl_model.title);
                                    let item_hover = with_alpha(rth.accent(), 0.10);
                                    menu = menu.child(
                                        div()
                                            .id((
                                                SharedString::from(format!(
                                                    "rfont-dl-{}",
                                                    slot.id_suffix()
                                                )),
                                                di,
                                            ))
                                            .px(px(9.0))
                                            .py(px(5.0))
                                            .rounded(px(5.0))
                                            .cursor(CursorStyle::PointingHand)
                                            .hover(move |s| s.bg(item_hover))
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .gap(px(6.0))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.download_model_bg(dl_model, cx);
                                            }))
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .truncate()
                                                    .text_size(gpui::rems(11.5 / 16.0))
                                                    .text_color(rth.text())
                                                    .child(label),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(3.0))
                                                    .text_size(gpui::rems(10.0 / 16.0))
                                                    .text_color(rth.accent())
                                                    .when(!is_dl, |d| {
                                                        d.child(icon(
                                                            Icon::Download,
                                                            11.0,
                                                            false,
                                                            rth.accent(),
                                                        ))
                                                    })
                                                    .child(if is_dl {
                                                        "Downloading…".to_owned()
                                                    } else {
                                                        format!("{mb:.1} MB")
                                                    }),
                                            ),
                                    );
                                }
                            }
                            row_wrap = row_wrap.child(menu);
                        }

                        font_section = font_section.child(row_wrap);
                    }

                    // Body weight selector — strictly exposes only real upright weights
                    // present in the currently selected body font.
                    let body_slot = active_body_slot(&app.reader_prefs);
                    let body_font_name = chosen_slot_font_name(
                        &app.reader_prefs,
                        &app.reader_fonts,
                        body_slot,
                        book_lang,
                    );
                    let body_fam = app
                        .reader_fonts
                        .iter()
                        .find(|f| f.name.eq_ignore_ascii_case(&body_font_name));
                    let real_weights: Vec<u16> = body_fam
                        .map(|f| f.available_weights().to_vec())
                        .unwrap_or_default();
                    let saved_weight = app.reader_prefs.body_weight_for(&body_font_name);
                    let default_weight = body_fam.map_or(400, |f| f.default_weight());
                    let effective_weight = body_fam
                        .map(|f| f.resolve_weight(saved_weight))
                        .unwrap_or_else(|| saved_weight.unwrap_or(400));

                    let weight_row = match real_weights.as_slice() {
                        [] => div()
                            .pt(px(2.0))
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .w(app_th.sz(68.0))
                                    .flex_none()
                                    .text_size(gpui::rems(12.0 / 16.0))
                                    .text_color(rth.subtle())
                                    .child("Weight"),
                            )
                            .child(
                                div()
                                    .text_size(gpui::rems(11.5 / 16.0))
                                    .text_color(rth.muted())
                                    .child(if !app.reader_fonts_scanned {
                                        "Scanning fonts…"
                                    } else {
                                        "Default"
                                    }),
                            ),
                        [only] => {
                            let only = *only;
                            let tip_msg =
                                format!("{body_font_name} only has one upright weight ({only})");
                            div()
                                .pt(px(2.0))
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .w(app_th.sz(68.0))
                                        .flex_none()
                                        .text_size(gpui::rems(12.0 / 16.0))
                                        .text_color(rth.subtle())
                                        .child("Weight"),
                                )
                                .child(
                                    div()
                                        .id("rfont-weight-single")
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(gpui::rems(11.5 / 16.0))
                                        .text_color(rth.muted())
                                        .tooltip(tip(tip_msg, app_th.dark))
                                        .child(format!(
                                            "{only} · {} (only weight)",
                                            weight_name(only)
                                        )),
                                )
                        }
                        weights => {
                            let mut pills = div().flex().flex_wrap().gap(px(4.0));
                            let pill_hover = with_alpha(rth.muted(), 0.16);
                            for &w in weights {
                                let active = effective_weight == w;
                                let fam_for_click = body_font_name.clone();
                                let tip_msg =
                                    format!("{w} · {} ({body_font_name})", weight_name(w));
                                pills = pills.child(
                                    div()
                                        .id(("rfont-weight-opt", w as usize))
                                        .h(app_th.sz(24.0))
                                        .px(app_th.sz(8.0))
                                        .rounded(px(6.0))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .bg(if active {
                                            with_alpha(rth.accent(), 0.22)
                                        } else {
                                            rth.desk()
                                        })
                                        .border_1()
                                        .border_color(if active {
                                            rth.accent()
                                        } else {
                                            rth.border()
                                        })
                                        .text_size(gpui::rems(11.5 / 16.0))
                                        .font_weight(if active {
                                            FontWeight::SEMIBOLD
                                        } else {
                                            FontWeight::NORMAL
                                        })
                                        .text_color(if active { rth.accent() } else { rth.text() })
                                        .cursor(CursorStyle::PointingHand)
                                        .when(!active, |d| d.hover(move |s| s.bg(pill_hover)))
                                        .tooltip(tip(tip_msg, app_th.dark))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.set_reader_body_weight(
                                                fam_for_click.clone(),
                                                Some(w),
                                                cx,
                                            );
                                        }))
                                        .child(w.to_string()),
                                );
                            }
                            let show_reset = saved_weight.is_some_and(|w| w != default_weight);
                            let fam_for_reset = body_font_name.clone();
                            div()
                                .pt(px(2.0))
                                .flex()
                                .flex_col()
                                .gap(px(5.0))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap(px(6.0))
                                        .child(
                                            div()
                                                .text_size(gpui::rems(12.0 / 16.0))
                                                .text_color(rth.subtle())
                                                .child("Weight"),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(px(6.0))
                                                .child(
                                                    div()
                                                        .text_size(gpui::rems(11.0 / 16.0))
                                                        .text_color(rth.muted())
                                                        .child(format!(
                                                            "{effective_weight} · {}",
                                                            weight_name(effective_weight)
                                                        )),
                                                )
                                                .when(show_reset, |d| {
                                                    d.child(
                                                div()
                                                    .id("rfont-weight-reset")
                                                    .px(app_th.sz(6.0))
                                                    .h(app_th.sz(20.0))
                                                    .rounded(px(5.0))
                                                    .bg(rth.desk())
                                                    .border_1()
                                                    .border_color(rth.border())
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .text_size(gpui::rems(10.5 / 16.0))
                                                    .text_color(rth.subtle())
                                                    .cursor(CursorStyle::PointingHand)
                                                    .hover(move |s| s.bg(pill_hover))
                                                    .tooltip(tip(
                                                        format!(
                                                            "Reset to default ({default_weight})"
                                                        ),
                                                        app_th.dark,
                                                    ))
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.set_reader_body_weight(
                                                            fam_for_reset.clone(),
                                                            None,
                                                            cx,
                                                        );
                                                    }))
                                                    .child("Reset"),
                                            )
                                                }),
                                        ),
                                )
                                .child(pills)
                        }
                    };

                    font_section = font_section.child(weight_row);
                    font_section
                });
        }
        AaTab::Theme => {
            let open_bid = app.store.open_book.as_ref().map(|b| b.id.clone());
            let has_override = open_bid
                .as_deref()
                .and_then(|id| app.reader_prefs.book_overrides.get(id))
                .is_some_and(|ov| !ov.is_empty());
            panel = panel
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(gpui::rems(12.5 / 16.0))
                                .text_color(rth.text())
                                .child("Follow app theme"),
                        )
                        .child(
                            toggle_switch(
                                "rtheme-follow-app",
                                app.reader_prefs.follow_app_theme,
                                app_th,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.reader_prefs.follow_app_theme =
                                    !this.reader_prefs.follow_app_theme;
                                this.save_reader_prefs();
                                this.notify_dict_popup(cx);
                                cx.notify();
                            })),
                        ),
                )
                .when_some(open_bid, |d, bid| {
                    let book_preset_name =
                        app.reader_presets.book_preset(&bid).map(|p| p.name.clone());
                    let bid_clear = bid;
                    d.child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(6.0))
                            .p(px(8.0))
                            .rounded(px(8.0))
                            .bg(rth.desk())
                            .border_1()
                            .border_color(rth.border())
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(gpui::rems(11.5 / 16.0))
                                    .text_color(rth.subtle())
                                    .truncate()
                                    .child(if let Some(pname) = &book_preset_name {
                                        format!("Book preset: {pname}")
                                    } else if has_override {
                                        "Using custom display for this book".to_owned()
                                    } else {
                                        "Per-book preset".to_owned()
                                    }),
                            )
                            .child(if book_preset_name.is_some() {
                                r_step("rbook-ov-clear-preset", "Use global")
                                    .h(app_th.sz(22.0))
                                    .px(app_th.sz(7.0))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.clear_book_preset(cx);
                                    }))
                            } else if has_override {
                                r_step("rbook-ov-clear", "Reset")
                                    .h(app_th.sz(22.0))
                                    .px(app_th.sz(7.0))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.reader_prefs.book_overrides.remove(&bid_clear);
                                        this.reader_pages_cache_key = None;
                                        this.save_reader_prefs();
                                        cx.notify();
                                    }))
                            } else {
                                r_step("rbook-ov-preset", "Assign preset…")
                                    .h(app_th.sz(22.0))
                                    .px(app_th.sz(7.0))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        if this.reader_presets.presets().is_empty() {
                                            this.open_new_preset_editor(true, window, cx);
                                        } else {
                                            this.reader_aa_tab = AaTab::Presets;
                                            cx.notify();
                                        }
                                    }))
                            }),
                    )
                })
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(gpui::rems(11.0 / 16.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rth.muted())
                                .child(format!(
                                    "READER THEME ({})",
                                    READER_THEMES.len() + app.custom_themes.len()
                                )),
                        )
                        .child(
                            div()
                                .flex()
                                .gap(px(5.0))
                                .when(is_custom_active, |d| {
                                    let id_ed = active_custom_id.clone();
                                    d.child(
                                        r_step_with_icon("rtheme-edit-custom", Icon::Edit, "Edit")
                                            .h(app_th.sz(22.0))
                                            .px(app_th.sz(7.0))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.open_custom_theme_editor(
                                                    Some(id_ed.clone()),
                                                    cx,
                                                );
                                            })),
                                    )
                                })
                                .child(
                                    r_step_with_icon("rtheme-new-custom", Icon::Add, "Custom")
                                        .h(app_th.sz(22.0))
                                        .px(app_th.sz(7.0))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.open_custom_theme_editor(None, cx);
                                        })),
                                ),
                        ),
                )
                .child(swatches);
        }
    }

    panel.with_animation("aa-pop", motion::snappy(reduce), |el, t| el.opacity(t))
}

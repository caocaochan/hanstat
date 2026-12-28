//! Settings: Appearance.

use super::*;

/// Where the chosen app icon shows (`crate::app_icon` has the details).
pub(super) const APP_ICON_WHERE: &str = if cfg!(windows) {
    "Shown on the window, taskbar and Alt+Tab. Pinned shortcuts and Explorer keep the default."
} else if cfg!(target_os = "macos") {
    "Shown in the Dock while 夜读 is open. Finder keeps the default."
} else {
    "Shown in the app grid, dock and window list. Some desktops update it only after you sign in again."
};

/// The toolbar menu, Settings and first run all save a single theme choice.
pub(crate) fn appearance_picker(
    app: &YeduApp,
    th: &YeduTheme,
    menu: bool,
    cx: &mut Context<YeduApp>,
) -> Div {
    let mut list = div().w_full().flex();
    list = if menu {
        list.flex_col()
    } else {
        list.flex_wrap()
    };
    for (i, choice) in SavedTheme::ALL.into_iter().enumerate() {
        if menu && matches!(choice, SavedTheme::Light | SavedTheme::YeduSystem) {
            list = list.child(div().py(th.sz(4.)).child(divider_h(th)));
        }
        let active = choice == app.store.settings.theme;
        let light = YeduTheme::for_app(choice, false);
        let dark = YeduTheme::for_app(choice, true);
        let dots = div().flex().gap(th.sz(3.)).children(
            [light.base, dark.mauve, dark.teal]
                .into_iter()
                .map(|color| {
                    div()
                        .size(th.sz(11.))
                        .rounded_full()
                        .bg(color)
                        .border_1()
                        .border_color(with_alpha(th.text, 0.18))
                }),
        );
        let hover = th.hover_fill;
        let row = div()
            .id(("app-theme", i))
            .w_full()
            .min_h(th.sz(32.))
            .flex()
            .items_center()
            .gap(th.sz(9.))
            .px(th.sz(8.))
            .rounded(px(7.))
            .cursor(CursorStyle::PointingHand)
            .text_size(th.sz(12.5))
            .text_color(th.text)
            .when(active, |row| {
                row.bg(th.active_fill).text_color(th.mauve_ink)
            })
            .hover(move |el| el.bg(hover))
            .child(dots)
            .child(div().flex_1().child(choice.title()))
            .when(active, |row| {
                row.child(icon(Icon::Confirm, 14., false, th.mauve_ink))
            })
            .on_click(cx.listener(move |this, _, _, cx| this.set_theme_mode(choice, cx)));
        let cell = if menu {
            div().w_full()
        } else {
            div().w(th.sz(240.)).max_w_full()
        };
        list = list.child(cell.flex_none().p(px(2.)).child(row));
    }
    list
}

pub(super) fn render_settings_appearance(
    app: &YeduApp,
    th: &YeduTheme,
    window: &Window,
    cx: &mut Context<YeduApp>,
) -> Div {
    let selected_design = app.store.settings.mascot_design;
    let active_mascot_lang = app
        .mascot_picker_lang
        .unwrap_or_else(|| selected_design.lang());
    let night_preview = mascot::is_night_now(&app.store.settings);

    let mut mascot_lang_track = segmented_track(th).flex_wrap();
    let (studied_m, other_m) = app.store.settings.partition_languages(&[]);
    let mascot_lang_order: Vec<Lang> = studied_m.into_iter().chain(other_m).collect();
    for lang in mascot_lang_order {
        let spec = lang.spec();
        mascot_lang_track = mascot_lang_track.child(
            segmented_item(
                ("mascot-lang", lang.index()),
                spec.native,
                active_mascot_lang == lang,
                th,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.mascot_picker_lang = Some(lang);
                cx.notify();
            })),
        );
    }

    let mut mascot_chips = div().flex().flex_wrap().gap(px(10.0));
    for &d in MascotDesign::for_lang(active_mascot_lang) {
        let active = selected_design == d;
        let preview = mascot::preview_image(d, night_preview);
        let bg = if active {
            with_alpha(th.mauve, if th.dark { 0.20 } else { 0.14 })
        } else {
            th.mantle
        };
        let border = if active { th.mauve } else { th.hairline };
        let hover_bg = th.hover_fill;
        mascot_chips = mascot_chips.child(
            div()
                .id(("mascot-design", d.number() as usize))
                .w(th.sz(104.0))
                .py(px(10.0))
                .px(px(8.0))
                .rounded(px(10.0))
                .bg(bg)
                .border_1()
                .border_color(border)
                .cursor(CursorStyle::PointingHand)
                .hover(move |s| if !active { s.bg(hover_bg) } else { s })
                .flex()
                .flex_col()
                .items_center()
                .gap(px(6.0))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.store.settings.mascot_design = d;
                    this.mascot_picker_lang = Some(d.lang());
                    let _ = this.store.settings.save();
                    cx.notify();
                }))
                .when_some(preview, |card_el, rimg| {
                    card_el.child(
                        img(rimg)
                            .w(px(70.0))
                            .h(px(78.0))
                            .object_fit(ObjectFit::Contain),
                    )
                })
                .child(
                    div()
                        .text_size(th.sz(11.5))
                        .font_weight(if active {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::MEDIUM
                        })
                        .text_color(if active { th.mauve_ink } else { th.subtext1 })
                        .child(d.name()),
                ),
        );
    }

    let mut app_icon_chips = div().flex().flex_wrap().gap(px(10.0));
    for (i, icon) in hanstat::settings::AppIcon::ALL.into_iter().enumerate() {
        let active = app.store.settings.app_icon == icon;
        let hover_bg = th.hover_fill;
        app_icon_chips = app_icon_chips.child(
            div()
                .id(("app-icon", i))
                .w(th.sz(96.0))
                .py(px(10.0))
                .px(px(6.0))
                .rounded(px(10.0))
                .bg(if active {
                    with_alpha(th.mauve, if th.dark { 0.20 } else { 0.14 })
                } else {
                    th.mantle
                })
                .border_1()
                .border_color(if active { th.mauve } else { th.hairline })
                .cursor(CursorStyle::PointingHand)
                .hover(move |s| if !active { s.bg(hover_bg) } else { s })
                .flex()
                .flex_col()
                .items_center()
                .gap(px(6.0))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.set_app_icon(icon, window, cx);
                }))
                .when_some(crate::app_icon::preview_image(icon), |el, tile| {
                    el.child(
                        img(tile)
                            .w(th.sz(56.0))
                            .h(th.sz(56.0))
                            .object_fit(ObjectFit::Contain),
                    )
                })
                .child(
                    div()
                        .text_size(th.sz(11.5))
                        .font_weight(if active {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::MEDIUM
                        })
                        .text_color(if active { th.mauve_ink } else { th.subtext1 })
                        .child(icon.label()),
                ),
        );
    }

    let mut emblem_chips = div().flex().flex_wrap().gap(px(10.0));
    for (i, style) in hanstat::settings::EmblemStyle::ALL.into_iter().enumerate() {
        let active = app.store.settings.emblem_style == style;
        let hover_bg = th.hover_fill;
        let mut row = div().flex().gap(px(6.0));
        for name in ["books-1", "hours-2", "authors-3"] {
            if let Some(art) = crate::emblems::emblem(style, name, 56.0) {
                row = row.child(img(art).w(th.sz(52.0)).h(th.sz(52.0)))
            }
        }
        emblem_chips = emblem_chips.child(
            div()
                .id(("emblem-style", i))
                .py(px(10.0))
                .px(px(12.0))
                .rounded(px(10.0))
                .bg(if active {
                    with_alpha(th.mauve, if th.dark { 0.20 } else { 0.14 })
                } else {
                    th.mantle
                })
                .border_1()
                .border_color(if active { th.mauve } else { th.hairline })
                .cursor(CursorStyle::PointingHand)
                .hover(move |s| if !active { s.bg(hover_bg) } else { s })
                .flex()
                .flex_col()
                .items_center()
                .gap(px(6.0))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.store.settings.emblem_style = style;
                    let _ = this.store.settings.save();
                    cx.notify();
                }))
                .child(row)
                .child(
                    div()
                        .text_size(th.sz(11.5))
                        .font_weight(if active {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::MEDIUM
                        })
                        .text_color(if active { th.mauve_ink } else { th.subtext1 })
                        .child(style.label()),
                ),
        );
    }

    let cur_scale = app.store.settings.text_scale();
    let cur_pct = (cur_scale * 100.0).round() as i32;
    let night_start = app.store.settings.night_start();
    let night_end = app.store.settings.night_end();

    div()
        .flex()
        .flex_col()
        .gap(px(16.0))
        .child(
            card(th)
                .flex()
                .flex_col()
                .child(setting_block(
                    "App theme",
                    "System follows your device using Yedu Day and Night or Catppuccin Latte and Mocha.",
                    appearance_picker(app, th, false, cx),
                    th,
                ))
                .child(setting_row(
                    "Interface scale (75%–150%)",
                    "Scale menus, controls, and interface text across the desktop window",
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            button(
                                "scale-dec",
                                "",
                                Some(Icon::Remove),
                                ButtonVariant::Secondary,
                                false,
                                th,
                            )
                            .h(th.sz(26.0))
                            .px(px(9.0))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.store.settings.ui_text =
                                    (this.store.settings.text_scale() - 0.05).clamp(0.75, 1.50);
                                let _ = this.store.settings.save();
                                cx.notify();
                            })),
                        )
                        .child(
                            div()
                                .min_w(th.sz(48.0))
                                .flex()
                                .justify_center()
                                .text_size(th.sz(12.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(th.text)
                                .child(format!("{cur_pct}%")),
                        )
                        .child(
                            button(
                                "scale-inc",
                                "",
                                Some(Icon::Add),
                                ButtonVariant::Secondary,
                                false,
                                th,
                            )
                            .h(th.sz(26.0))
                            .px(px(9.0))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.store.settings.ui_text =
                                    (this.store.settings.text_scale() + 0.05).clamp(0.75, 1.50);
                                let _ = this.store.settings.save();
                                cx.notify();
                            })),
                        )
                        .when((cur_scale - 1.0).abs() > 0.01, |row| {
                            row.child(
                                button(
                                    "scale-rst",
                                    "Reset",
                                    Some(Icon::Undo),
                                    ButtonVariant::Ghost,
                                    false,
                                    th,
                                )
                                    .h(th.sz(26.0))
                                    .px(px(8.0))
                                    .text_size(th.sz(11.5))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.store.settings.ui_text = 1.0;
                                        let _ = this.store.settings.save();
                                        cx.notify();
                                    })),
                            )
                        }),
                    th,
                ))
                .child({
                    let chosen_zh = app
                        .store
                        .settings
                        .chinese_ui_font
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty());
                    let shown_label = chosen_zh
                        .map(|name| {
                            app.reader_fonts
                                .iter()
                                .find(|f| f.chinese && f.name.eq_ignore_ascii_case(name))
                                .map(|f| f.label())
                                .unwrap_or_else(|| name.to_owned())
                        })
                        .unwrap_or_else(|| "Default".to_owned());
                    let is_open = app.chinese_ui_font_dropdown_open;
                    let item_hover = th.hover_fill;
                    let item_active_bg = with_alpha(th.blue, 0.16);
                    let trigger = div()
                        .id("set-zh-ui-font-btn")
                        .w(th.sz(240.0))
                        .h(th.sz(30.0))
                        .px(px(10.0))
                        .rounded(px(7.0))
                        .bg(th.surface0)
                        .border_1()
                        .border_color(if is_open { th.blue } else { th.hairline })
                        .cursor(CursorStyle::PointingHand)
                        .hover(move |s| s.bg(item_hover))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(6.0))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.chinese_ui_font_dropdown_open =
                                !this.chinese_ui_font_dropdown_open;
                            cx.notify();
                        }))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(th.sz(12.5))
                                .text_color(th.text)
                                .child(shown_label),
                        )
                        .child(icon(
                            if is_open {
                                Icon::Collapse
                            } else {
                                Icon::Expand
                            },
                            11.5,
                            false,
                            th.muted,
                        ));

                    let mut section = div().flex().flex_col().child(setting_row(
                        "Chinese UI font",
                        "Font used for Chinese book titles and chapter lists (other UI keeps its current font)",
                        trigger,
                        th,
                    ));

                    if is_open {
                        let zh_fonts: Vec<_> =
                            app.reader_fonts.iter().filter(|f| f.chinese).collect();
                        let is_default_sel = chosen_zh.is_none();
                        let mut menu = div()
                            .id("set-zh-ui-font-menu")
                            .mt(px(4.0))
                            .mb(px(8.0))
                            .max_h(px(220.0))
                            .overflow_y_scroll()
                            .p(px(4.0))
                            .rounded(px(8.0))
                            .bg(th.surface0)
                            .border_1()
                            .border_color(th.hairline)
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
                            .child(
                                div()
                                    .id("set-zh-ui-font-opt-default")
                                    .px(px(8.0))
                                    .py(px(6.0))
                                    .rounded(px(6.0))
                                    .bg(if is_default_sel {
                                        item_active_bg
                                    } else {
                                        with_alpha(th.surface0, 0.0)
                                    })
                                    .cursor(CursorStyle::PointingHand)
                                    .hover(move |s| s.bg(item_hover))
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(6.0))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.set_chinese_ui_font(None, cx);
                                    }))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .text_size(th.sz(12.5))
                                            .font_weight(if is_default_sel {
                                                FontWeight::SEMIBOLD
                                            } else {
                                                FontWeight::NORMAL
                                            })
                                            .text_color(if is_default_sel {
                                                th.blue_ink
                                            } else {
                                                th.subtext1
                                            })
                                            .child("Default"),
                                    )
                                    .when(is_default_sel, |d| {
                                        d.child(icon(Icon::Confirm, 11.5, false, th.blue_ink))
                                    }),
                            );

                        for (fi, fam) in zh_fonts.iter().enumerate() {
                            let fam_name = fam.name.clone();
                            let fam_label = fam.label();
                            let selected =
                                chosen_zh.is_some_and(|e| e.eq_ignore_ascii_case(&fam_name));
                            menu = menu.child(
                                div()
                                    .id(("set-zh-ui-font-opt", fi))
                                    .px(px(8.0))
                                    .py(px(6.0))
                                    .rounded(px(6.0))
                                    .bg(if selected {
                                        item_active_bg
                                    } else {
                                        with_alpha(th.surface0, 0.0)
                                    })
                                    .cursor(CursorStyle::PointingHand)
                                    .hover(move |s| s.bg(item_hover))
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(6.0))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.set_chinese_ui_font(Some(fam_name.clone()), cx);
                                    }))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .text_size(th.sz(12.5))
                                            .font_weight(if selected {
                                                FontWeight::SEMIBOLD
                                            } else {
                                                FontWeight::NORMAL
                                            })
                                            .text_color(if selected { th.blue_ink } else { th.text })
                                            .child(fam_label),
                                    )
                                    .when(selected, |d| {
                                        d.child(icon(Icon::Confirm, 11.5, false, th.blue_ink))
                                    }),
                            );
                        }

                        if !app.reader_fonts_scanned {
                            menu = menu.child(
                                div()
                                    .px(px(8.0))
                                    .py(px(4.0))
                                    .text_size(th.sz(11.0))
                                    .text_color(th.muted)
                                    .child("Scanning installed Chinese fonts…"),
                            );
                        }

                        section = section.child(menu);
                    }
                    section
                })
                .child(setting_row(
                    "Reduced motion",
                    "Replace slide & spring transitions with calm instant crossfades",
                    toggle_switch("set-reduce-motion", app.reduce_motion, th).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.reduce_motion = !this.reduce_motion;
                            this.store.settings.reduce_motion = this.reduce_motion;
                            let _ = this.store.settings.save();
                            cx.notify();
                        }),
                    ),
                    th,
                ))
                .child(setting_row(
                    "Seasonal effects",
                    "Decorations on Home and for the mascot that change through the year",
                    toggle_switch("set-seasonal-effects", app.store.settings.seasonal_effects, th)
                        .on_click(cx.listener(|this, _, _, cx| {
                            let settings = &mut this.store.settings;
                            settings.seasonal_effects = !settings.seasonal_effects;
                            let _ = settings.save();
                            cx.notify();
                        })),
                    th,
                ))
                .child(setting_row(
                    "Floating mascot",
                    "Show the animated pixel companion in the lower-right corner",
                    toggle_switch("set-mascot", app.store.settings.mascot, th).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.store.settings.mascot = !this.store.settings.mascot;
                            let _ = this.store.settings.save();
                            cx.notify();
                        }),
                    ),
                    th,
                ))
                .when(app.store.settings.mascot, |c| {
                    c.child(setting_row(
                    "Keep mascot visible in Reader",
                    "Show the mascot while reading instead of only on goal cheers",
                    toggle_switch(
                        "set-mascot-reader",
                        app.store.settings.mascot_in_reader,
                        th,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.store.settings.mascot_in_reader =
                            !this.store.settings.mascot_in_reader;
                        let _ = this.store.settings.save();
                        crate::sync_backend::touch_sync_settings(&["mascot_sound"]);
                        cx.notify();
                    })),
                    th,
                ))
                .child({
                    let cur_scale = app.store.settings.mascot_scale_clamped();
                    let min_s = hanstat::settings::MASCOT_SCALE_MIN;
                    let max_s = hanstat::settings::MASCOT_SCALE_MAX;
                    let track_w = 144.0_f32;
                    let steps = (max_s - min_s) as f32;
                    let frac = (cur_scale - min_s) as f32 / steps;
                    let fill_w = frac * track_w;

                    let mut stops = div()
                        .relative()
                        .w(px(track_w))
                        .h(th.sz(24.0))
                        .flex()
                        .items_center()
                        .child(
                            div()
                                .absolute()
                                .left_0()
                                .right_0()
                                .top(th.sz(10.0))
                                .h(px(4.0))
                                .rounded_full()
                                .bg(th.surface1),
                        )
                        .child(
                            div()
                                .absolute()
                                .left_0()
                                .top(th.sz(10.0))
                                .w(px(fill_w))
                                .h(px(4.0))
                                .rounded_full()
                                .bg(th.mauve),
                        );

                    for step in min_s..=max_s {
                        let s_frac = (step - min_s) as f32 / steps;
                        let cx_pos = s_frac * track_w;
                        let active = step == cur_scale;
                        let reached = step <= cur_scale;
                        stops = stops.child(
                            div()
                                .id(("mascot-scale-stop", step as usize))
                                .absolute()
                                .left(px((cx_pos - 14.0).clamp(-4.0, track_w - 24.0)))
                                .top_0()
                                .w(px(28.0))
                                .h(th.sz(24.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor(CursorStyle::PointingHand)
                                .tooltip(tip(format!("{step}× pixel-crisp ({}×{} px)", 70 * step as u32, 78 * step as u32), th.dark))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.store.settings.mascot_scale = step;
                                    let _ = this.store.settings.save();
                                    crate::sync_backend::touch_sync_settings(&["app_appearance", "mascot_sound"]);
                                    cx.notify();
                                }))
                                .child(if active {
                                    div()
                                        .w(px(14.0))
                                        .h(px(14.0))
                                        .rounded_full()
                                        .bg(th.mauve)
                                        .border_2()
                                        .border_color(th.base)
                                        .shadow(th.card_shadow())
                                } else {
                                    div()
                                        .w(px(6.0))
                                        .h(px(6.0))
                                        .rounded_full()
                                        .bg(if reached { th.mauve } else { th.surface2 })
                                }),
                        );
                    }

                    setting_row(
                        "Mascot size",
                        "Integer pixel-art scaling (no smooth blur) from 1× to 5×",
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                button(
                                    "mascot-scale-down",
                                    "",
                                    Some(Icon::Remove),
                                    ButtonVariant::Secondary,
                                    cur_scale <= min_s,
                                    th,
                                )
                                .w(th.sz(26.0))
                                .h(th.sz(26.0))
                                .px(px(0.0))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    let cur = this.store.settings.mascot_scale_clamped();
                                    if cur > min_s {
                                        this.store.settings.mascot_scale = cur - 1;
                                        let _ = this.store.settings.save();
                                        crate::sync_backend::touch_sync_settings(&["app_appearance", "mascot_sound"]);
                                        cx.notify();
                                    }
                                })),
                            )
                            .child(stops)
                            .child(
                                button(
                                    "mascot-scale-up",
                                    "",
                                    Some(Icon::Add),
                                    ButtonVariant::Secondary,
                                    cur_scale >= max_s,
                                    th,
                                )
                                .w(th.sz(26.0))
                                .h(th.sz(26.0))
                                .px(px(0.0))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    let cur = this.store.settings.mascot_scale_clamped();
                                    if cur < max_s {
                                        this.store.settings.mascot_scale = cur + 1;
                                        let _ = this.store.settings.save();
                                        crate::sync_backend::touch_sync_settings(&["app_appearance", "mascot_sound"]);
                                        cx.notify();
                                    }
                                })),
                            )
                            .child(
                                div()
                                    .w(th.sz(34.0))
                                    .text_right()
                                    .text_size(th.sz(12.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(th.mauve_ink)
                                    .child(format!("{cur_scale}×")),
                            ),
                        th,
                    )
                })
                .child(setting_row(
                    "Auto-shuffle mascot design",
                    format!(
                        "Rotate through all {} mascot designs automatically on launch or periodically",
                        MascotDesign::ALL.len()
                    ),
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .when(app.store.settings.mascot_shuffle, |row| {
                            const SHUFFLE_22: [u16; 22] = [
                                0, 5, 10, 15, 30, 45, 60, 120, 180, 240, 360, 480, 720, 1440,
                                2880, 4320, 5760, 7200, 8640, 10080, 20160, 40320,
                            ];
                            let every = app.store.settings.mascot_shuffle_every;
                            let cur_idx = SHUFFLE_22
                                .iter()
                                .enumerate()
                                .min_by_key(|&(_, &m)| m.abs_diff(every))
                                .map(|(i, _)| i)
                                .unwrap_or(0);
                            let label = hanstat_reading_core::mascot::shuffle_label(every as u32);
                            row.child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(4.0))
                                    .child(
                                        button(
                                            "msh-dec",
                                            "",
                                            Some(Icon::Remove),
                                            ButtonVariant::Secondary,
                                            cur_idx == 0,
                                            th,
                                        )
                                            .h(th.sz(26.0))
                                            .px(px(7.0))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                let next = SHUFFLE_22[cur_idx.saturating_sub(1)];
                                                this.store.settings.mascot_shuffle_every = next;
                                                let _ = this.store.settings.save();
                                                crate::sync_backend::touch_sync_settings(&["mascot_sound"]);
                                                cx.notify();
                                            })),
                                    )
                                    .child(
                                        div()
                                            .px(px(6.0))
                                            .text_size(th.sz(11.5))
                                            .text_color(th.text)
                                            .child(format!("{label} ({}/22)", cur_idx + 1)),
                                    )
                                    .child(
                                        button(
                                            "msh-inc",
                                            "",
                                            Some(Icon::Add),
                                            ButtonVariant::Secondary,
                                            cur_idx + 1 >= SHUFFLE_22.len(),
                                            th,
                                        )
                                            .h(th.sz(26.0))
                                            .px(px(7.0))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                let next = SHUFFLE_22[(cur_idx + 1).min(SHUFFLE_22.len() - 1)];
                                                this.store.settings.mascot_shuffle_every = next;
                                                let _ = this.store.settings.save();
                                                crate::sync_backend::touch_sync_settings(&["mascot_sound"]);
                                                cx.notify();
                                            })),
                                    ),
                            )
                        })
                        .child(
                            toggle_switch(
                                "set-mascot-shuffle",
                                app.store.settings.mascot_shuffle,
                                th,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.store.settings.mascot_shuffle =
                                    !this.store.settings.mascot_shuffle;
                                let _ = this.store.settings.save();
                                crate::sync_backend::touch_sync_settings(&["mascot_sound"]);
                                cx.notify();
                            })),
                        ),
                    th,
                ))
                .child(setting_row(
                    "Mascot night hours (囊萤夜读)",
                    if night_start == night_end {
                        "Equal dusk & dawn = always night fireflies"
                    } else {
                        "Exact-minute dusk and dawn schedule for night firefly sprite sheet"
                    },
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(2.0))
                                .child(
                                    button("dusk-m15", "−15m", None, ButtonVariant::Secondary, false, th)
                                        .h(th.sz(24.0))
                                        .px(px(5.0))
                                        .text_size(th.sz(10.5))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.store.settings.mascot_night =
                                                (this.store.settings.night_start() + 24 * 60 - 15) % (24 * 60);
                                            let _ = this.store.settings.save();
                                            crate::sync_backend::touch_sync_settings(&["mascot_sound"]);
                                            cx.notify();
                                        })),
                                )
                                .child(
                                    button("dusk-m1", "−1", None, ButtonVariant::Secondary, false, th)
                                        .h(th.sz(24.0))
                                        .px(px(5.0))
                                        .text_size(th.sz(10.5))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.store.settings.mascot_night =
                                                (this.store.settings.night_start() + 24 * 60 - 1) % (24 * 60);
                                            let _ = this.store.settings.save();
                                            crate::sync_backend::touch_sync_settings(&["mascot_sound"]);
                                            cx.notify();
                                        })),
                                )
                                .child(
                                    div()
                                        .px(px(4.0))
                                        .text_size(th.sz(11.5))
                                        .text_color(th.text)
                                        .child(format!("Dusk {}", fmt_hhmm(night_start))),
                                )
                                .child(
                                    button("dusk-p1", "+1", None, ButtonVariant::Secondary, false, th)
                                        .h(th.sz(24.0))
                                        .px(px(5.0))
                                        .text_size(th.sz(10.5))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.store.settings.mascot_night =
                                                (this.store.settings.night_start() + 1) % (24 * 60);
                                            let _ = this.store.settings.save();
                                            crate::sync_backend::touch_sync_settings(&["mascot_sound"]);
                                            cx.notify();
                                        })),
                                )
                                .child(
                                    button("dusk-p15", "+15m", None, ButtonVariant::Secondary, false, th)
                                        .h(th.sz(24.0))
                                        .px(px(5.0))
                                        .text_size(th.sz(10.5))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.store.settings.mascot_night =
                                                (this.store.settings.night_start() + 15) % (24 * 60);
                                            let _ = this.store.settings.save();
                                            crate::sync_backend::touch_sync_settings(&["mascot_sound"]);
                                            cx.notify();
                                        })),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(2.0))
                                .child(
                                    button("dawn-m15", "−15m", None, ButtonVariant::Secondary, false, th)
                                        .h(th.sz(24.0))
                                        .px(px(5.0))
                                        .text_size(th.sz(10.5))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.store.settings.mascot_night_end =
                                                (this.store.settings.night_end() + 24 * 60 - 15) % (24 * 60);
                                            let _ = this.store.settings.save();
                                            crate::sync_backend::touch_sync_settings(&["mascot_sound"]);
                                            cx.notify();
                                        })),
                                )
                                .child(
                                    button("dawn-m1", "−1", None, ButtonVariant::Secondary, false, th)
                                        .h(th.sz(24.0))
                                        .px(px(5.0))
                                        .text_size(th.sz(10.5))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.store.settings.mascot_night_end =
                                                (this.store.settings.night_end() + 24 * 60 - 1) % (24 * 60);
                                            let _ = this.store.settings.save();
                                            crate::sync_backend::touch_sync_settings(&["mascot_sound"]);
                                            cx.notify();
                                        })),
                                )
                                .child(
                                    div()
                                        .px(px(4.0))
                                        .text_size(th.sz(11.5))
                                        .text_color(th.text)
                                        .child(format!("Dawn {}", fmt_hhmm(night_end))),
                                )
                                .child(
                                    button("dawn-p1", "+1", None, ButtonVariant::Secondary, false, th)
                                        .h(th.sz(24.0))
                                        .px(px(5.0))
                                        .text_size(th.sz(10.5))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.store.settings.mascot_night_end =
                                                (this.store.settings.night_end() + 1) % (24 * 60);
                                            let _ = this.store.settings.save();
                                            crate::sync_backend::touch_sync_settings(&["mascot_sound"]);
                                            cx.notify();
                                        })),
                                )
                                .child(
                                    button("dawn-p15", "+15m", None, ButtonVariant::Secondary, false, th)
                                        .h(th.sz(24.0))
                                        .px(px(5.0))
                                        .text_size(th.sz(10.5))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.store.settings.mascot_night_end =
                                                (this.store.settings.night_end() + 15) % (24 * 60);
                                            let _ = this.store.settings.save();
                                            crate::sync_backend::touch_sync_settings(&["mascot_sound"]);
                                            cx.notify();
                                        })),
                                ),
                        ),
                    th,
                ))
                .child({
                    let d = app.store.settings.mascot_design;
                    let d_num = d.number();
                    let greeting = hanstat_reading_core::mascot::line_text(d_num, 16);
                    let cheer = hanstat_reading_core::mascot::goal_met_text(d_num);
                    let is_night_now = crate::mascot::is_night_now(&app.store.settings);
                    div()
                        .px(px(16.0))
                        .py(px(12.0))
                        .border_t_1()
                        .border_color(th.hairline)
                        .bg(th.mantle)
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(12.0))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(12.0))
                                .when_some(crate::mascot::preview_image(d, is_night_now), |r, img| {
                                    r.child(
                                        gpui::img(img)
                                            .w(px(50.0))
                                            .h(px(56.0))
                                            .object_fit(gpui::ObjectFit::Contain),
                                    )
                                })
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(3.0))
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(px(6.0))
                                                .child(
                                                    div()
                                                        .text_size(th.sz(13.0))
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .text_color(th.text)
                                                        .child(hanstat_reading_core::mascot::design_name(d_num)),
                                                )
                                                .child(pill_badge(
                                                    if is_night_now { "Night" } else { "Day" },
                                                    if is_night_now { th.blue } else { th.yellow },
                                                    if is_night_now { th.blue_ink } else { th.yellow_ink },
                                                    th.dark,
                                                )),
                                        )
                                        .child(
                                            div()
                                                .text_size(th.sz(11.5))
                                                .text_color(th.subtext1)
                                                .child(format!("“{greeting}”")),
                                        )
                                        .child(
                                            div()
                                                .text_size(th.sz(11.0))
                                                .text_color(th.muted)
                                                .child(format!("Goal cheer: “{cheer}”")),
                                        ),
                                ),
                        )
                        .child(
                            button("mascot-preview-cheer", "Preview cheer", Some(Icon::Play), ButtonVariant::Secondary, false, th)
                                .h(th.sz(28.0))
                                .px(px(10.0))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    let d = this.store.settings.mascot_design;
                                    let (txt, secs, voice) = crate::mascot::play_goal_met_voice(d, None, "", "", true);
                                    let settings = this.store.settings.clone();
                                    this.mascot_view.update(cx, |mv, cx| {
                                        mv.state.trigger_cheer(txt, secs, voice, &settings);
                                        cx.notify();
                                    });
                                })),
                        )
                })
                .child(setting_row(
                    "Mascot position",
                    "Drag the mascot anywhere in the window; saved automatically",
                    button(
                        "mascot-reset-pos",
                        if app.store.settings.mascot_pos.is_some() {
                            "Reset to lower-right"
                        } else {
                            "Lower-right (default)"
                        },
                        Some(Icon::Undo),
                        ButtonVariant::Secondary,
                        app.store.settings.mascot_pos.is_none(),
                        th,
                    )
                    .h(th.sz(26.0))
                    .px(px(9.0))
                    .text_size(th.sz(11.5))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.store.settings.mascot_pos = None;
                        let _ = this.store.settings.save();
                        this.push_toast("Reset mascot to lower-right corner", cx);
                    })),
                    th,
                ))
                }),
        )
        .child(
            card(th)
                .p(px(16.0))
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(kicker("APP ICON", th.muted))
                .child(
                    div()
                        .text_size(th.sz(12.0))
                        .text_color(th.muted)
                        .child(APP_ICON_WHERE),
                )
                .child(app_icon_chips),
        )
        .child(
            card(th)
                .p(px(16.0))
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(kicker("ACHIEVEMENT EMBLEMS", th.muted))
                .child(
                    div()
                        .text_size(th.sz(12.0))
                        .text_color(th.muted)
                        .child("How earned achievements are drawn in Progress. What you earned stays the same."),
                )
                .child(emblem_chips),
        )
        .when(app.store.settings.mascot, |root| {
            root.child(
                card(th)
                    .p(px(16.0))
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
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
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(kicker("MASCOT DESIGN", th.muted))
                                    .child(
                                        div()
                                            .text_size(th.sz(11.5))
                                            .text_color(th.subtext1)
                                            .child(format!(
                                                "{} · {}",
                                                selected_design.name(),
                                                selected_design.lang().spec().native,
                                            )),
                                    ),
                            )
                            .child(pill_badge(
                                if night_preview { "Night preview" } else { "Day preview" },
                                if night_preview { th.blue } else { th.yellow },
                                if night_preview { th.blue_ink } else { th.yellow_ink },
                                th.dark,
                            )),
                    )
                    .child(div().flex().child(mascot_lang_track))
                    .child(mascot_chips),
            )
            .child({
            let mut lines_card = card(th)
                .p(px(16.0))
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(kicker(
                            format!(
                                "CUSTOM MASCOT LINES ({})",
                                app.mascot_custom_lines.len()
                            ),
                            th.muted,
                        ))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .text_size(th.sz(11.5))
                                        .text_color(th.muted)
                                        .child("Voice TTS"),
                                )
                                .child(
                                    toggle_switch("mline-synth", app.mascot_line_synth, th)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.mascot_line_synth = !this.mascot_line_synth;
                                            cx.notify();
                                        })),
                                ),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            div().flex_1().min_w_0().child(text_input(&app.mascot_line_input, th, window, cx)),
                        )
                        .child(
                            button(
                                "mline-add",
                                if app.mascot_line_busy { "Creating…" } else { "Add line" },
                                Some(Icon::Add),
                                ButtonVariant::Primary,
                                app.mascot_line_busy,
                                th,
                            )
                            .h(th.sz(30.0))
                            .px(px(10.0))
                            .text_size(th.sz(11.5))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.add_custom_mascot_line_bg(cx);
                            })),
                        ),
                );
            if app.mascot_custom_lines.is_empty() {
                lines_card = lines_card.child(
                    div()
                        .text_size(th.sz(12.0))
                        .text_color(th.muted)
                        .child("Add your own encouraging quotes, optionally voiced with your active Read aloud voice."),
                );
            } else {
                for (li, line) in app.mascot_custom_lines.iter().enumerate() {
                    let clip = line.clip_path();
                    let has_clip = clip.exists();
                    let lid = line.id.clone();
                    lines_card = lines_card.child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .px(px(10.0))
                            .py(px(7.0))
                            .rounded(px(7.0))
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
                                            .text_color(th.text)
                                            .truncate()
                                            .child(line.text.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_size(th.sz(10.5))
                                            .text_color(th.muted)
                                            .child(line.voice_label.clone()),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .when(has_clip, |r| {
                                        r.child(
                                            button(
                                                ("mline-play", li),
                                                "Play",
                                                Some(Icon::Play),
                                                ButtonVariant::Secondary,
                                                false,
                                                th,
                                            )
                                            .h(th.sz(24.0))
                                            .px(px(8.0))
                                            .text_size(th.sz(11.0))
                                            .on_click(cx.listener(move |_, _, _, _| {
                                                if let Ok(bytes) = std::fs::read(&clip) {
                                                    mascot::play_opus_bytes_bg(bytes);
                                                }
                                            })),
                                        )
                                    })
                                    .child(
                                        button(
                                            ("mline-del", li),
                                            "Delete",
                                            Some(Icon::Delete),
                                            ButtonVariant::Ghost,
                                            false,
                                            th,
                                        )
                                        .h(th.sz(24.0))
                                        .px(px(7.0))
                                        .text_size(th.sz(11.0))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.delete_custom_mascot_line(&lid, cx);
                                        })),
                                    ),
                            ),
                    );
                }
            }
            lines_card
            })
        })
}

//! Reader Settings Presets UI inside the Desktop `Aa` popover:
//! compact active-preset bar (always visible across tabs) + `Presets` tab.

use super::*;
use hanstat_reading_core::presets::{
    PresetDevice, preset_summary_line, script_badge, script_key, script_label, script_specimen,
};

fn preset_chip_btn(
    id: impl Into<ElementId>,
    rth: &ReaderTheme,
    app_th: &YeduTheme,
    accent: bool,
) -> Stateful<Div> {
    div()
        .id(id)
        .h(app_th.sz(22.0))
        .px(app_th.sz(7.0))
        .rounded(px(6.0))
        .flex()
        .items_center()
        .justify_center()
        .gap(px(4.0))
        .cursor(CursorStyle::PointingHand)
        .bg(if accent {
            with_alpha(rth.accent(), 0.20)
        } else {
            rth.page()
        })
        .border_1()
        .border_color(if accent { rth.accent() } else { rth.border() })
        .text_size(gpui::rems(10.5 / 16.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(if accent { rth.accent() } else { rth.text() })
        .hover(|s| s.border_color(rth.accent()))
}

fn preset_icon_btn(
    id: impl Into<ElementId>,
    ic: Icon,
    active: bool,
    rth: &ReaderTheme,
    app_th: &YeduTheme,
    tooltip_text: impl Into<String>,
) -> Stateful<Div> {
    div()
        .id(id)
        .w(app_th.sz(24.0))
        .h(app_th.sz(24.0))
        .rounded(px(6.0))
        .flex()
        .items_center()
        .justify_center()
        .cursor(CursorStyle::PointingHand)
        .bg(if active {
            with_alpha(rth.accent(), 0.20)
        } else {
            gpui::transparent_black()
        })
        .border_1()
        .border_color(if active {
            rth.accent()
        } else {
            gpui::transparent_black()
        })
        .hover(|s| s.bg(with_alpha(rth.muted(), 0.16)))
        .tooltip(tip(tooltip_text.into(), app_th.dark))
        .child(icon(
            ic,
            12.0,
            active,
            if active { rth.accent() } else { rth.subtle() },
        ))
}

/// Compact bar shown at the top of the `Aa` popover across all tabs so users
/// can always see the active preset, spot `Modified`, and click `Update` or `Save`.
pub(super) fn render_active_preset_bar(
    app: &YeduApp,
    rth: &ReaderTheme,
    app_th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> Div {
    let status = app.active_preset_status();
    let has_presets = !app.reader_presets.presets().is_empty();

    let mut bar = div()
        .px(px(9.0))
        .py(px(6.0))
        .rounded(px(8.0))
        .bg(rth.desk())
        .border_1()
        .border_color(rth.border())
        .flex()
        .items_center()
        .justify_between()
        .gap(px(6.0));

    match status {
        Some((preset, is_book_bound, is_modified)) => {
            let pid_upd = preset.id.clone();
            let mut left = div()
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .gap(px(5.0))
                .child(
                    div()
                        .text_size(gpui::rems(11.5 / 16.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rth.text())
                        .truncate()
                        .child(preset.name),
                );
            if is_book_bound {
                left = left.child(
                    div()
                        .px(px(5.0))
                        .py(px(1.0))
                        .rounded(px(4.0))
                        .bg(with_alpha(rth.accent(), 0.18))
                        .text_size(gpui::rems(9.5 / 16.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rth.accent())
                        .whitespace_nowrap()
                        .child("Book"),
                );
            }
            if is_modified {
                let yellow = hex(rth.yellow);
                left = left.child(
                    div()
                        .px(px(5.0))
                        .py(px(1.0))
                        .rounded(px(4.0))
                        .bg(with_alpha(yellow, 0.22))
                        .text_size(gpui::rems(9.5 / 16.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(yellow)
                        .whitespace_nowrap()
                        .child("Modified"),
                );
            }
            let mut right = div().flex().items_center().gap(px(4.0));
            if is_modified {
                right = right.child(
                    preset_chip_btn("aa-preset-update", rth, app_th, true)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.update_preset_from_current(&pid_upd, cx);
                        }))
                        .child("Update"),
                );
            }
            if is_book_bound {
                right = right.child(
                    preset_icon_btn(
                        "aa-preset-clear-book",
                        Icon::Close,
                        false,
                        rth,
                        app_th,
                        "Return this book to global defaults",
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.clear_book_preset(cx);
                    })),
                );
            }
            right = right.child(
                preset_chip_btn("aa-preset-save-new", rth, app_th, false)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_new_preset_editor(false, window, cx);
                    }))
                    .child(icon(Icon::Add, 11.0, false, rth.text()))
                    .child("Save"),
            );
            bar = bar.child(left).child(right);
        }
        None => {
            bar = bar
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(gpui::rems(11.0 / 16.0))
                        .text_color(rth.muted())
                        .truncate()
                        .child(if has_presets {
                            "No preset active"
                        } else {
                            "No presets saved yet"
                        }),
                )
                .child(
                    preset_chip_btn("aa-preset-save-first", rth, app_th, true)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.open_new_preset_editor(false, window, cx);
                        }))
                        .child(icon(Icon::Add, 11.0, false, rth.accent()))
                        .child("Save preset"),
                );
        }
    }

    bar
}

/// Renders the `Presets` tab inside the Desktop `Aa` popover.
pub(super) fn render_presets_tab(
    app: &YeduApp,
    window: &Window,
    rth: &ReaderTheme,
    app_th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> Div {
    let mut col = div().flex().flex_col().gap(px(10.0));
    let open_book_id = app.store.open_book.as_ref().map(|b| b.id.clone());
    let book_preset_id = open_book_id
        .as_deref()
        .and_then(|bid| app.reader_presets.book_preset_id(bid))
        .map(str::to_owned);
    let active_global_id = app.reader_prefs.active_preset_id.as_deref();
    let open_script = app.open_book_script_lang();

    // --- Inline Save / Edit form ---
    if let Some(draft) = app.preset_editor.clone() {
        let is_edit = draft.editing_id.is_some();
        let name_el = app.preset_name_input.update(cx, |inp, cx| {
            inp.render_with_theme(app_th, window, cx).into_any_element()
        });
        let script_str = open_script.map(|s| script_label(script_key(s)));
        let dev_pill = |id: &'static str, lbl: &'static str, target: Option<PresetDevice>| {
            let active = draft.device == target;
            div()
                .id(id)
                .flex_1()
                .h(app_th.sz(22.0))
                .px(px(5.0))
                .rounded(px(5.0))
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
                    rth.accent()
                } else {
                    gpui::transparent_black()
                })
                .text_size(gpui::rems(10.5 / 16.0))
                .font_weight(if active {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::NORMAL
                })
                .text_color(if active { rth.accent() } else { rth.subtle() })
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(ed) = &mut this.preset_editor {
                        ed.device = target;
                    }
                    cx.notify();
                }))
                .child(lbl)
        };

        let mut form = div()
            .p(px(10.0))
            .rounded(px(9.0))
            .bg(rth.desk())
            .border_1()
            .border_color(rth.accent())
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(
                div()
                    .text_size(gpui::rems(11.0 / 16.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rth.accent())
                    .child(if is_edit {
                        "EDIT PRESET"
                    } else {
                        "SAVE CURRENT AS PRESET"
                    }),
            )
            .child(name_el)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(gpui::rems(11.5 / 16.0))
                            .text_color(rth.text())
                            .child("Include colour theme"),
                    )
                    .child(
                        toggle_switch("rpreset-inc-theme", draft.include_theme, app_th).on_click(
                            cx.listener(|this, _, _, cx| {
                                if let Some(ed) = &mut this.preset_editor {
                                    ed.include_theme = !ed.include_theme;
                                }
                                cx.notify();
                            }),
                        ),
                    ),
            );

        if let Some(sl) = script_str {
            form = form.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(gpui::rems(11.5 / 16.0))
                            .text_color(rth.text())
                            .child(format!("Include {sl} fonts")),
                    )
                    .child(
                        toggle_switch("rpreset-inc-fonts", draft.include_fonts, app_th).on_click(
                            cx.listener(|this, _, _, cx| {
                                if let Some(ed) = &mut this.preset_editor {
                                    ed.include_fonts = !ed.include_fonts;
                                }
                                cx.notify();
                            }),
                        ),
                    ),
            );
        }

        form = form.child(
            div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(
                    div()
                        .text_size(gpui::rems(10.5 / 16.0))
                        .text_color(rth.muted())
                        .child("Device label (optional)"),
                )
                .child(
                    div()
                        .p(px(2.0))
                        .rounded(px(7.0))
                        .bg(rth.bar())
                        .border_1()
                        .border_color(rth.border())
                        .flex()
                        .items_center()
                        .gap(px(2.0))
                        .child(dev_pill("rpreset-dev-all", "All", None))
                        .child(dev_pill(
                            "rpreset-dev-pc",
                            "Desktop",
                            Some(PresetDevice::Desktop),
                        ))
                        .child(dev_pill(
                            "rpreset-dev-mob",
                            "Phone",
                            Some(PresetDevice::Mobile),
                        ))
                        .child(dev_pill(
                            "rpreset-dev-er",
                            "E-Reader",
                            Some(PresetDevice::Ereader),
                        )),
                ),
        );

        if !is_edit && open_book_id.is_some() {
            form = form.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(gpui::rems(11.5 / 16.0))
                            .text_color(rth.text())
                            .child("Assign to this book only"),
                    )
                    .child(
                        toggle_switch("rpreset-assign-book", draft.assign_to_book, app_th)
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(ed) = &mut this.preset_editor {
                                    ed.assign_to_book = !ed.assign_to_book;
                                }
                                cx.notify();
                            })),
                    ),
            );
        }

        form = form.child(
            div()
                .flex()
                .items_center()
                .justify_end()
                .gap(px(6.0))
                .child(
                    preset_chip_btn("rpreset-cancel", rth, app_th, false)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.preset_editor = None;
                            cx.notify();
                        }))
                        .child("Cancel"),
                )
                .child(
                    preset_chip_btn("rpreset-commit", rth, app_th, true)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.commit_preset_editor(cx);
                        }))
                        .child(icon(Icon::Confirm, 11.0, false, rth.accent()))
                        .child(if is_edit { "Save" } else { "Save preset" }),
                ),
        );
        col = col.child(form);
    }

    let all_presets = app.reader_presets.presets();
    let has_device_tags = all_presets.iter().any(|p| p.device.is_some());

    // --- Device filter & action strip ---
    if !all_presets.is_empty() && has_device_tags {
        col = col.child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(6.0))
                .child(
                    div()
                        .text_size(gpui::rems(10.5 / 16.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rth.muted())
                        .child(format!("SAVED PRESETS ({})", all_presets.len())),
                )
                .child(
                    div()
                        .p(px(2.0))
                        .rounded(px(7.0))
                        .bg(rth.desk())
                        .border_1()
                        .border_color(rth.border())
                        .flex()
                        .items_center()
                        .gap(px(2.0))
                        .child(
                            div()
                                .id("rpreset-flt-all")
                                .px(px(7.0))
                                .py(px(2.0))
                                .rounded(px(5.0))
                                .cursor(CursorStyle::PointingHand)
                                .bg(if !app.preset_filter_desktop {
                                    rth.page()
                                } else {
                                    gpui::transparent_black()
                                })
                                .text_size(gpui::rems(10.5 / 16.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(if !app.preset_filter_desktop {
                                    rth.accent()
                                } else {
                                    rth.subtle()
                                })
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.preset_filter_desktop = false;
                                    cx.notify();
                                }))
                                .child("All"),
                        )
                        .child(
                            div()
                                .id("rpreset-flt-pc")
                                .px(px(7.0))
                                .py(px(2.0))
                                .rounded(px(5.0))
                                .cursor(CursorStyle::PointingHand)
                                .bg(if app.preset_filter_desktop {
                                    rth.page()
                                } else {
                                    gpui::transparent_black()
                                })
                                .text_size(gpui::rems(10.5 / 16.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(if app.preset_filter_desktop {
                                    rth.accent()
                                } else {
                                    rth.subtle()
                                })
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.preset_filter_desktop = true;
                                    cx.notify();
                                }))
                                .child("Desktop"),
                        ),
                ),
        );
    }

    // --- Empty state ---
    if all_presets.is_empty() && app.preset_editor.is_none() {
        col = col.child(
            div()
                .p(px(14.0))
                .rounded(px(10.0))
                .bg(rth.desk())
                .border_1()
                .border_color(rth.border())
                .flex()
                .flex_col()
                .items_center()
                .gap(px(8.0))
                .child(icon(Icon::PageLayout, 20.0, false, rth.muted()))
                .child(
                    div()
                        .text_size(gpui::rems(12.0 / 16.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rth.text())
                        .child("No reader presets yet"),
                )
                .child(
                    div()
                        .text_size(gpui::rems(11.0 / 16.0))
                        .text_color(rth.subtle())
                        .text_center()
                        .child(
                            "Save your current fonts, size, spacing, layout, and optional theme to switch styles in one click across devices.",
                        ),
                )
                .child(
                    preset_chip_btn("rpreset-empty-save", rth, app_th, true)
                        .h(app_th.sz(28.0))
                        .px(app_th.sz(12.0))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.open_new_preset_editor(false, window, cx);
                        }))
                        .child(icon(Icon::Add, 12.0, false, rth.accent()))
                        .child("Save current as preset"),
                ),
        );
        return col;
    }

    // --- Preset cards ---
    for (idx, preset) in all_presets.iter().enumerate() {
        if !app.preset_device_matches_filter(preset.device) {
            continue;
        }
        let is_book_bound = book_preset_id.as_deref() == Some(preset.id.as_str());
        let is_active = if book_preset_id.is_some() {
            is_book_bound
        } else {
            active_global_id == Some(preset.id.as_str())
        };

        let card_theme = preset
            .theme
            .as_ref()
            .map(|t| {
                if t.follow_app_theme {
                    let fid = if app.dark_mode {
                        "catppuccin-mocha"
                    } else {
                        "catppuccin-latte"
                    };
                    crate::theme::resolve_reader_theme(fid, &app.custom_themes)
                } else {
                    crate::theme::resolve_reader_theme(&t.id, &app.custom_themes)
                }
            })
            .unwrap_or(*rth);

        let theme_name = app.preset_theme_display_name(preset);
        let summary = preset_summary_line(preset, theme_name.as_deref());
        let specimen = script_specimen(preset.fonts.as_ref().map(|f| f.script.as_str()));

        let id_apply = preset.id.clone();
        let id_book = preset.id.clone();
        let id_update = preset.id.clone();
        let id_edit = preset.id.clone();
        let id_dup = preset.id.clone();
        let id_del = preset.id.clone();

        let mut badges = div().flex().items_center().gap(px(4.0)).flex_wrap();
        if let Some(fonts) = &preset.fonts {
            let sb = script_badge(&fonts.script);
            if !sb.is_empty() {
                badges = badges.child(
                    div()
                        .px(px(4.5))
                        .py(px(1.0))
                        .rounded(px(4.0))
                        .bg(rth.desk())
                        .border_1()
                        .border_color(rth.border())
                        .text_size(gpui::rems(9.5 / 16.0))
                        .text_color(rth.subtle())
                        .child(sb),
                );
            }
        }
        if let Some(dev) = preset.device {
            badges = badges.child(
                div()
                    .px(px(4.5))
                    .py(px(1.0))
                    .rounded(px(4.0))
                    .bg(rth.desk())
                    .border_1()
                    .border_color(rth.border())
                    .text_size(gpui::rems(9.5 / 16.0))
                    .text_color(rth.subtle())
                    .child(dev.label()),
            );
        }
        if is_book_bound {
            badges = badges.child(
                div()
                    .px(px(4.5))
                    .py(px(1.0))
                    .rounded(px(4.0))
                    .bg(with_alpha(rth.accent(), 0.20))
                    .text_size(gpui::rems(9.5 / 16.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rth.accent())
                    .child("This book"),
            );
        }

        let mut actions = div().flex().items_center().gap(px(2.0));
        if open_book_id.is_some() {
            actions = actions.child(
                preset_icon_btn(
                    ("rpreset-pin", idx),
                    Icon::Pin,
                    is_book_bound,
                    rth,
                    app_th,
                    if is_book_bound {
                        "Clear per-book preset"
                    } else {
                        "Use for this book only"
                    },
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.toggle_book_preset(&id_book, cx);
                })),
            );
        }
        actions = actions
            .child(
                preset_icon_btn(
                    ("rpreset-upd", idx),
                    Icon::Refresh,
                    false,
                    rth,
                    app_th,
                    "Update preset from current settings",
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.update_preset_from_current(&id_update, cx);
                })),
            )
            .child(
                preset_icon_btn(
                    ("rpreset-ed", idx),
                    Icon::Edit,
                    false,
                    rth,
                    app_th,
                    "Edit name and options",
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.open_edit_preset_editor(&id_edit, window, cx);
                })),
            )
            .child(
                preset_icon_btn(
                    ("rpreset-dup", idx),
                    Icon::Copy,
                    false,
                    rth,
                    app_th,
                    "Duplicate preset",
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.duplicate_preset(&id_dup, cx);
                })),
            )
            .child(
                preset_icon_btn(
                    ("rpreset-del", idx),
                    Icon::Delete,
                    false,
                    rth,
                    app_th,
                    "Delete preset",
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.delete_preset(&id_del, cx);
                })),
            );

        let card_el = div()
            .p(px(8.0))
            .rounded(px(9.0))
            .bg(rth.page())
            .border_1()
            .border_color(if is_active {
                rth.accent()
            } else {
                rth.border()
            })
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(
                div()
                    .id(("rpreset-apply", idx))
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .cursor(CursorStyle::PointingHand)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.apply_preset_globally(&id_apply, cx);
                    }))
                    .child(
                        // Kobalt-inspired visual typography & theme specimen
                        div()
                            .w(app_th.sz(62.0))
                            .h(app_th.sz(38.0))
                            .px(px(4.0))
                            .rounded(px(6.0))
                            .bg(card_theme.page())
                            .border_1()
                            .border_color(if preset.theme.is_some() {
                                card_theme.accent()
                            } else {
                                card_theme.border()
                            })
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(gpui::rems(11.5 / 16.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(card_theme.ink())
                            .truncate()
                            .child(specimen),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(5.0))
                                    .child(
                                        div()
                                            .text_size(gpui::rems(12.0 / 16.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(if is_active {
                                                rth.accent()
                                            } else {
                                                rth.text()
                                            })
                                            .truncate()
                                            .child(preset.name.clone()),
                                    )
                                    .child(badges),
                            )
                            .child(
                                div()
                                    .text_size(gpui::rems(10.5 / 16.0))
                                    .text_color(rth.muted())
                                    .truncate()
                                    .child(summary),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .pt(px(2.0))
                    .border_t_1()
                    .border_color(with_alpha(rth.border(), 0.55))
                    .child(
                        div()
                            .text_size(gpui::rems(10.0 / 16.0))
                            .text_color(rth.muted())
                            .child(if is_active {
                                "Active"
                            } else {
                                "Click card to apply"
                            }),
                    )
                    .child(actions),
            );
        col = col.child(card_el);
    }

    col
}

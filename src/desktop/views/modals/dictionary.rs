//! Settings: Dictionary.

use super::*;

pub(super) fn render_settings_dictionary(
    app: &YeduApp,
    th: &YeduTheme,
    window: &Window,
    cx: &mut Context<YeduApp>,
) -> Div {
    let scan_delay_el = app.dict_scan_delay_input.update(cx, |inp, cx| {
        inp.render_compact_numeric(th, window, cx)
            .into_any_element()
    });
    let hide_delay_el = app.dict_hide_delay_input.update(cx, |inp, cx| {
        inp.render_compact_numeric(th, window, cx)
            .into_any_element()
    });
    let cfg = &app.dict_engine.config;
    let cur_mod = cfg.lookup_key;
    let dicts = app.dict_engine.list_dicts_meta();
    let available_updates: Vec<(String, String, String, String)> = dicts
        .iter()
        .filter_map(|d| match &d.update_check {
            Some(hanstat::dict::format::CheckResult::Available {
                revision,
                download_url,
            }) if !download_url.is_empty() => Some((
                d.id.clone(),
                d.title.clone(),
                download_url.clone(),
                revision.clone(),
            )),
            _ => None,
        })
        .collect();
    let busy_updating = !app.dict_updating_ids.is_empty();
    let checking_updates = app.dict_checking_updates;
    let busy = app.dict_importing || checking_updates || busy_updating;

    let mut header_actions = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(6.0))
        .child(
            button(
                "btn-dict-import",
                "Import .zip…",
                Some(Icon::Import),
                ButtonVariant::Primary,
                busy,
                th,
            )
            .h(th.sz(26.0))
            .px(px(10.0))
            .text_size(th.sz(11.5))
            .on_click(cx.listener(|this, _, _, cx| {
                this.import_yomitan_dialog(false, cx);
            })),
        )
        .child(
            button(
                "btn-dict-import-collection",
                "Import collection…",
                Some(Icon::Import),
                ButtonVariant::Secondary,
                busy,
                th,
            )
            .h(th.sz(26.0))
            .px(px(10.0))
            .text_size(th.sz(11.5))
            .tooltip(tip(
                "Add missing dictionaries from Yomitan → Settings → Backup → Export Dictionary Collection (.json). Already installed dictionaries are skipped.",
                th.dark,
            ))
            .on_click(cx.listener(|this, _, _, cx| {
                this.import_yomitan_dialog(true, cx);
            })),
        )
        .child(
            button(
                "btn-dict-check-updates",
                if checking_updates {
                    "Checking…"
                } else {
                    "Check for updates"
                },
                Some(Icon::Refresh),
                ButtonVariant::Secondary,
                dicts.is_empty() || busy,
                th,
            )
            .h(th.sz(26.0))
            .px(px(10.0))
            .text_size(th.sz(11.5))
            .tooltip(tip(
                "Check installed dictionaries that publish an update URL for newer revisions",
                th.dark,
            ))
            .on_click(cx.listener(|this, _, _, cx| {
                this.check_dict_updates_bg(cx);
            })),
        );

    if available_updates.len() >= 2 {
        let all_updates = available_updates.clone();
        header_actions = header_actions.child(
            button(
                "btn-dict-update-all",
                if busy_updating {
                    "Updating…".to_owned()
                } else {
                    format!("Update all ({})", all_updates.len())
                },
                Some(Icon::Download),
                ButtonVariant::Primary,
                busy,
                th,
            )
            .h(th.sz(26.0))
            .px(px(10.0))
            .text_size(th.sz(11.5))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.update_dicts_bg(all_updates.clone(), cx);
            })),
        );
    }

    header_actions = header_actions.child(
        button(
            "btn-dict-reload",
            "Reload",
            Some(Icon::Refresh),
            ButtonVariant::Secondary,
            busy_updating,
            th,
        )
        .h(th.sz(26.0))
        .px(px(10.0))
        .text_size(th.sz(11.5))
        .on_click(cx.listener(|this, _, _, cx| {
            this.dict_engine.reload();
            this.push_toast(
                format!(
                    "Loaded {} enabled dictionaries",
                    this.dict_engine.installed_dict_titles().len()
                ),
                cx,
            );
        })),
    );

    let dict_sizes: std::collections::HashMap<String, u64> = dicts
        .iter()
        .map(|d| (d.id.clone(), crate::dict_popup::dict_dir_size_bytes(&d.id)))
        .collect();
    let total_dict_bytes: u64 = dict_sizes.values().sum();
    let fmt_dict_bytes = |b: u64| -> String {
        if b >= 1 << 20 {
            format!("{:.1} MB", b as f64 / (1024.0 * 1024.0))
        } else if b >= 1 << 10 {
            format!("{:.0} KB", b as f64 / 1024.0)
        } else {
            format!("{b} B")
        }
    };

    let mut list_card = card(th)
        .p(px(16.0))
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
                .child(kicker(
                    if dicts.is_empty() {
                        "INSTALLED YOMITAN DICTIONARIES (0)".to_owned()
                    } else {
                        format!(
                            "INSTALLED YOMITAN DICTIONARIES ({} · {})",
                            dicts.len(),
                            fmt_dict_bytes(total_dict_bytes)
                        )
                    },
                    th.muted,
                ))
                .child(header_actions),
        )
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .py(px(2.0))
                .child(
                    div()
                        .text_size(th.sz(11.5))
                        .text_color(th.subtext1)
                        .child("Check for dictionary updates automatically once a day"),
                )
                .child(
                    toggle_switch("set-dict-auto-upd", cfg.check_updates, th).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.dict_engine.config.check_updates =
                                !this.dict_engine.config.check_updates;
                            this.dict_engine.save_config();
                            cx.notify();
                        }),
                    ),
                ),
        );

    if let Some(status) = &app.dict_update_status {
        list_card = list_card.child(
            div()
                .text_size(th.sz(11.5))
                .text_color(th.subtext1)
                .child(status.clone()),
        );
    }

    if dicts.is_empty() {
        list_card = list_card.child(
            div()
                .text_size(th.sz(12.5))
                .text_color(th.subtext1)
                .child("Import a Yomitan dictionary (.zip) or a dictionary collection (.json)."),
        );
    } else {
        let zh_dicts: Vec<crate::dict_popup::DictMetaRow> =
            dicts.iter().filter(|d| d.lang.is_zh()).cloned().collect();
        let ko_dicts: Vec<crate::dict_popup::DictMetaRow> =
            dicts.iter().filter(|d| d.lang.is_ko()).cloned().collect();
        let ja_dicts: Vec<crate::dict_popup::DictMetaRow> =
            dicts.iter().filter(|d| d.lang.is_ja()).cloned().collect();
        let en_dicts: Vec<crate::dict_popup::DictMetaRow> =
            dicts.iter().filter(|d| d.lang.is_en()).cloned().collect();
        let de_dicts: Vec<crate::dict_popup::DictMetaRow> =
            dicts.iter().filter(|d| d.lang.is_de()).cloned().collect();
        let fr_dicts: Vec<crate::dict_popup::DictMetaRow> =
            dicts.iter().filter(|d| d.lang.is_fr()).cloned().collect();
        let es_dicts: Vec<crate::dict_popup::DictMetaRow> =
            dicts.iter().filter(|d| d.lang.is_es()).cloned().collect();
        let id_dicts: Vec<crate::dict_popup::DictMetaRow> =
            dicts.iter().filter(|d| d.lang.is_id()).cloned().collect();
        let groups: [(Lang, &str, &str, Vec<crate::dict_popup::DictMetaRow>); Lang::COUNT] = [
            (
                Lang::Zh,
                "CHINESE DICTIONARIES (中文)",
                "Used when looking up Chinese text in the Reader and Book Analysis",
                zh_dicts,
            ),
            (
                Lang::Ko,
                "KOREAN DICTIONARIES (한국어)",
                "Each language has its own dictionaries and order — Korean text is looked up in these only",
                ko_dicts,
            ),
            (
                Lang::Ja,
                "JAPANESE DICTIONARIES (日本語)",
                "Used when looking up Japanese text in the Reader and Book Analysis",
                ja_dicts,
            ),
            (
                Lang::En,
                "ENGLISH DICTIONARIES",
                "Used when looking up English text in the Reader and Book Analysis",
                en_dicts,
            ),
            (
                Lang::De,
                "GERMAN DICTIONARIES (Deutsch)",
                "Used when looking up German text (including separable verbs and compound nouns)",
                de_dicts,
            ),
            (
                Lang::Fr,
                "FRENCH DICTIONARIES (Français)",
                "Used when looking up French text (including elisions, enclitics, and literary tenses)",
                fr_dicts,
            ),
            (
                Lang::Es,
                "SPANISH DICTIONARIES (Español)",
                "Used when looking up Spanish text (including enclitic pronouns, stem changes, and reflexives)",
                es_dicts,
            ),
            (
                Lang::Id,
                "INDONESIAN DICTIONARIES (Bahasa Indonesia)",
                "Used when looking up Indonesian text (including affixes, reduplication, clitics, and compounds)",
                id_dicts,
            ),
        ];

        for (g_idx, (group_lang, g_title, g_help, rows)) in groups.into_iter().enumerate() {
            if rows.is_empty() {
                continue;
            }
            let hdr_tint = with_alpha(th.mauve, if th.dark { 0.16 } else { 0.10 });
            let hdr_mauve = th.mauve;
            list_card = list_card.child(
                div()
                    .pt(if g_idx == 0 { px(2.0) } else { px(10.0) })
                    .pb(px(2.0))
                    .px(px(4.0))
                    .rounded(px(6.0))
                    .border_1()
                    .border_color(gpui::transparent_black())
                    .flex()
                    .items_center()
                    .justify_between()
                    .can_drop(move |v, _, _| {
                        v.downcast_ref::<DraggedDict>()
                            .is_some_and(|d| d.lang != group_lang)
                    })
                    .drag_over::<DraggedDict>(move |s, d, _, _| {
                        if d.lang != group_lang {
                            s.border_color(hdr_mauve).bg(hdr_tint)
                        } else {
                            s
                        }
                    })
                    .on_drop(cx.listener(move |this, d: &DraggedDict, _, cx| {
                        if d.lang != group_lang {
                            if let Err(e) =
                                this.dict_engine.set_dict_language(&d.id, Some(group_lang))
                            {
                                this.push_toast(e, cx);
                            } else {
                                cx.notify();
                            }
                        }
                    }))
                    .child(
                        div()
                            .id(("dict-grp-hdr", g_idx))
                            .tooltip(tip(g_help, th.dark))
                            .child(kicker(format!("{g_title} ({})", rows.len()), th.mauve_ink)),
                    ),
            );
            for (i, d) in rows.iter().enumerate() {
                let uid = g_idx * 1000 + i;
                let lang = d.lang;
                let lang_override = d.lang_override;
                let lang_open = app.settings_dict_lang_open.as_deref() == Some(d.id.as_str());
                let prev_id = i.checked_sub(1).map(|p| rows[p].id.clone());
                let next_id = rows.get(i + 1).map(|n| n.id.clone());
                let id_tog = d.id.clone();
                let id_col = d.id.clone();
                let id_lang_btn = d.id.clone();
                let id_up = d.id.clone();
                let id_dn = d.id.clone();
                let id_del = d.id.clone();
                let title_del = d.title.clone();
                let enabled = d.enabled;
                let collapsed = d.collapsed;
                let is_updating = app.dict_updating_ids.contains(&d.id);
                let update_avail = match &d.update_check {
                    Some(hanstat::dict::format::CheckResult::Available {
                        revision,
                        download_url,
                    }) if !download_url.is_empty() => {
                        Some((revision.clone(), download_url.clone()))
                    }
                    _ => None,
                };
                let mut desc_tip = d.description.clone().unwrap_or_else(|| d.title.clone());
                if let Some(hanstat::dict::format::CheckResult::Failed(err)) = &d.update_check {
                    desc_tip.push_str(&format!("\nUpdate check failed: {err}"));
                }

                let sz_str = fmt_dict_bytes(dict_sizes.get(&d.id).copied().unwrap_or(0));
                let base_sub = if d.rev.is_empty() {
                    format!("{} entries · {}", fmt_int(d.count as u64), sz_str)
                } else {
                    format!(
                        "{} entries · rev {} · {}",
                        fmt_int(d.count as u64),
                        d.rev,
                        sz_str
                    )
                };
                let mut sub_row = div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(4.0))
                    .text_size(th.sz(11.0))
                    .text_color(th.muted)
                    .child(base_sub);
                match &d.update_check {
                    Some(hanstat::dict::format::CheckResult::Available { revision, .. }) => {
                        sub_row = sub_row.child(
                            div()
                                .text_color(th.green_ink)
                                .font_weight(FontWeight::MEDIUM)
                                .child(format!("· Update available (rev {revision})")),
                        );
                    }
                    Some(hanstat::dict::format::CheckResult::UpToDate) => {
                        sub_row =
                            sub_row.child(div().text_color(th.green_ink).child("· Up to date"));
                    }
                    Some(hanstat::dict::format::CheckResult::Failed(_)) => {
                        sub_row = sub_row
                            .child(div().text_color(th.red_ink).child("· Update check failed"));
                    }
                    None => {}
                }

                let mut row_controls = div().flex().items_center().gap(px(4.0));
                if let Some((new_rev, dl_url)) = update_avail {
                    let id_upd = d.id.clone();
                    let title_upd = d.title.clone();
                    row_controls = row_controls.child(
                        button(
                            ("d-upd", uid),
                            if is_updating { "Updating…" } else { "Update" },
                            Some(Icon::Download),
                            ButtonVariant::Primary,
                            is_updating || checking_updates || app.dict_importing,
                            th,
                        )
                        .h(th.sz(24.0))
                        .px(px(8.0))
                        .text_size(th.sz(11.0))
                        .tooltip(tip(
                            format!("Download and install revision {new_rev}"),
                            th.dark,
                        ))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.update_dicts_bg(
                                vec![(
                                    id_upd.clone(),
                                    title_upd.clone(),
                                    dl_url.clone(),
                                    new_rev.clone(),
                                )],
                                cx,
                            );
                        })),
                    );
                }

                // Drag the grip onto another row (same language to reorder, or another language to move).
                let drop_id = d.id.clone();
                let drop_tint = with_alpha(th.mauve, if th.dark { 0.16 } else { 0.10 });
                let mauve = th.mauve;
                let grip = div()
                    .id(("d-grip", uid))
                    .flex()
                    .items_center()
                    .justify_center()
                    .w(th.sz(16.0))
                    .h(th.sz(28.0))
                    .cursor(CursorStyle::OpenHand)
                    .tooltip(tip(
                        "Drag to reorder or drop onto another language",
                        th.dark,
                    ))
                    .child(icon(Icon::Drag, 14.0, false, th.muted))
                    .on_drag(
                        DraggedDict {
                            id: d.id.clone(),
                            title: d.title.clone().into(),
                            lang,
                            bg: th.surface0,
                            fg: th.text,
                            border: th.mauve,
                        },
                        |d, _, _, cx| cx.new(|_| DraggedDictGhost(d.clone())),
                    );
                let rank_editing = app.dict_rank_edit_id.as_deref() == Some(d.id.as_str());
                let details_open = app.dict_expanded_id.as_deref() == Some(d.id.as_str());
                let id_rank_click = d.id.clone();
                let id_rank_apply = d.id.clone();
                let group_ids_for_rank: Vec<String> = rows.iter().map(|r| r.id.clone()).collect();
                let position = if rank_editing {
                    div()
                        .flex()
                        .items_center()
                        .gap(px(3.0))
                        .child(div().w(th.sz(38.0)).child(app.dict_rank_input.update(
                            cx,
                            |inp, cx| {
                                inp.render_compact_numeric(th, window, cx)
                                    .into_any_element()
                            },
                        )))
                        .child(
                            button(
                                ("d-rank-ok", uid),
                                "",
                                Some(Icon::Confirm),
                                ButtonVariant::Primary,
                                false,
                                th,
                            )
                            .h(th.sz(22.0))
                            .px(px(5.0))
                            .text_size(th.sz(10.5))
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    let raw = this.dict_rank_input.read(cx).value.trim().to_owned();
                                    this.dict_rank_edit_id = None;
                                    if let Ok(pos1) = raw.parse::<usize>()
                                        && pos1 >= 1
                                        && !group_ids_for_rank.is_empty()
                                    {
                                        let target_idx =
                                            (pos1 - 1).min(group_ids_for_rank.len() - 1);
                                        let target_id = &group_ids_for_rank[target_idx];
                                        if target_id != &id_rank_apply {
                                            let _ = this
                                                .dict_engine
                                                .move_dict_to(&id_rank_apply, target_id);
                                        }
                                    }
                                    cx.notify();
                                },
                            )),
                        )
                        .into_any_element()
                } else {
                    div()
                        .id(("d-rank-btn", uid))
                        .flex()
                        .items_center()
                        .justify_center()
                        .min_w(th.sz(22.0))
                        .h(th.sz(22.0))
                        .rounded(px(5.0))
                        .cursor(CursorStyle::PointingHand)
                        .hover(|s| s.bg(th.hover_fill))
                        .tooltip(tip("Click to enter exact priority rank", th.dark))
                        .text_size(th.sz(11.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(th.muted)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.dict_rank_edit_id = Some(id_rank_click.clone());
                            this.dict_rank_input.update(cx, |inp, cx| {
                                inp.set_value((i + 1).to_string());
                                cx.notify();
                            });
                            cx.notify();
                        }))
                        .child(format!("{}", i + 1))
                        .into_any_element()
                };
                let mut lang_picker = div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(5.0))
                    .pt(px(6.0));
                if lang_open {
                    for (li, target_lang) in app.visible_languages(&[lang]).into_iter().enumerate()
                    {
                        let id_set = d.id.clone();
                        let is_cur = target_lang == lang;
                        lang_picker = lang_picker.child(
                            button(
                                ("d-lang-opt", uid * 16 + li),
                                target_lang.name(),
                                if is_cur { Some(Icon::Confirm) } else { None },
                                if is_cur {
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
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.settings_dict_lang_open = None;
                                    if let Err(e) = this
                                        .dict_engine
                                        .set_dict_language(&id_set, Some(target_lang))
                                    {
                                        this.push_toast(e, cx);
                                    } else {
                                        cx.notify();
                                    }
                                },
                            )),
                        );
                    }
                    if lang_override.is_some() {
                        let id_auto = d.id.clone();
                        lang_picker = lang_picker.child(
                            button(
                                ("d-lang-auto", uid),
                                "Reset to auto",
                                None,
                                ButtonVariant::Ghost,
                                false,
                                th,
                            )
                            .h(th.sz(24.0))
                            .px(px(8.0))
                            .text_size(th.sz(11.0))
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.settings_dict_lang_open = None;
                                    if let Err(e) =
                                        this.dict_engine.set_dict_language(&id_auto, None)
                                    {
                                        this.push_toast(e, cx);
                                    } else {
                                        cx.notify();
                                    }
                                },
                            )),
                        );
                    }
                }
                let drop_id_check = drop_id.clone();
                let drop_id_hover = drop_id.clone();
                list_card = list_card.child(
                    div()
                        .flex()
                        .flex_col()
                        .px(px(10.0))
                        .py(px(8.0))
                        .rounded(px(8.0))
                        .bg(th.mantle)
                        .border_1()
                        .border_color(gpui::transparent_black())
                        .can_drop(move |v, _, _| {
                            v.downcast_ref::<DraggedDict>()
                                .is_some_and(|d| d.id != drop_id_check)
                        })
                        .drag_over::<DraggedDict>(move |s, d, _, _| {
                            if d.id != drop_id_hover {
                                s.border_color(mauve).bg(drop_tint)
                            } else {
                                s
                            }
                        })
                        .on_drop(cx.listener(move |this, d: &DraggedDict, _, cx| {
                            if d.id != drop_id {
                                if d.lang != lang
                                    && let Err(e) =
                                        this.dict_engine.set_dict_language(&d.id, Some(lang))
                                {
                                    this.push_toast(e, cx);
                                    return;
                                }
                                let _ = this.dict_engine.move_dict_to(&d.id, &drop_id);
                                cx.notify();
                            }
                        }))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(10.0))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(6.0))
                                        .child(grip)
                                        .child(position),
                                )
                                .child(
                                    div()
                                        .id(("d-info", uid))
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .gap(px(2.0))
                                        .tooltip(tip(desc_tip, th.dark))
                                        .child(
                                            div()
                                                .min_w_0()
                                                .flex()
                                                .items_center()
                                                .gap(px(6.0))
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .text_size(th.sz(13.0))
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .text_color(if enabled {
                                                            th.text
                                                        } else {
                                                            th.muted
                                                        })
                                                        .truncate()
                                                        .child(d.title.clone()),
                                                )
                                                .child(pill_badge(
                                                    d.kind,
                                                    if d.kind.contains("Freq") {
                                                        th.blue
                                                    } else if d.kind == "Pronunciation" {
                                                        th.teal
                                                    } else {
                                                        th.surface1
                                                    },
                                                    if d.kind.contains("Freq") {
                                                        th.blue_ink
                                                    } else if d.kind == "Pronunciation" {
                                                        th.teal_ink
                                                    } else {
                                                        th.subtext1
                                                    },
                                                    th.dark,
                                                )),
                                        )
                                        .child(sub_row),
                                )
                                .child(
                                    row_controls
                                        .child(
                                            button(
                                                ("d-lang", uid),
                                                lang.name(),
                                                None,
                                                if lang_override.is_some() {
                                                    ButtonVariant::Secondary
                                                } else {
                                                    ButtonVariant::Ghost
                                                },
                                                false,
                                                th,
                                            )
                                            .child(icon(
                                                if lang_open {
                                                    Icon::Collapse
                                                } else {
                                                    Icon::Expand
                                                },
                                                11.0,
                                                false,
                                                if lang_override.is_some() {
                                                    th.text
                                                } else {
                                                    th.subtext1
                                                },
                                            ))
                                            .h(th.sz(24.0))
                                            .px(px(7.0))
                                            .text_size(th.sz(11.0))
                                            .tooltip(tip(
                                                "Change the language category for this dictionary",
                                                th.dark,
                                            ))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                if this.settings_dict_lang_open.as_deref()
                                                    == Some(id_lang_btn.as_str())
                                                {
                                                    this.settings_dict_lang_open = None;
                                                } else {
                                                    this.settings_dict_lang_open =
                                                        Some(id_lang_btn.clone());
                                                }
                                                cx.notify();
                                            })),
                                        )
                                        .child(
                                            button(
                                                ("d-up", uid),
                                                "",
                                                Some(Icon::ArrowUp),
                                                ButtonVariant::Ghost,
                                                prev_id.is_none(),
                                                th,
                                            )
                                            .h(th.sz(24.0))
                                            .px(px(6.0))
                                            .tooltip(tip("Move earlier in popup", th.dark))
                                            .when_some(prev_id, |b, pid| {
                                                b.on_click(cx.listener(move |this, _, _, cx| {
                                                    let _ =
                                                        this.dict_engine.move_dict_to(&id_up, &pid);
                                                    cx.notify();
                                                }))
                                            }),
                                        )
                                        .child(
                                            button(
                                                ("d-dn", uid),
                                                "",
                                                Some(Icon::ArrowDown),
                                                ButtonVariant::Ghost,
                                                next_id.is_none(),
                                                th,
                                            )
                                            .h(th.sz(24.0))
                                            .px(px(6.0))
                                            .tooltip(tip("Move later in popup", th.dark))
                                            .when_some(next_id, |b, nid| {
                                                b.on_click(cx.listener(move |this, _, _, cx| {
                                                    let _ =
                                                        this.dict_engine.move_dict_to(&id_dn, &nid);
                                                    cx.notify();
                                                }))
                                            }),
                                        )
                                        .child(
                                            button(
                                                ("d-col", uid),
                                                if collapsed { "Collapsed" } else { "Expanded" },
                                                None,
                                                ButtonVariant::Ghost,
                                                false,
                                                th,
                                            )
                                            .h(th.sz(24.0))
                                            .px(px(7.0))
                                            .text_size(th.sz(11.0))
                                            .tooltip(tip(
                                                "Choose whether this dictionary starts collapsed or expanded in the popup",
                                                th.dark,
                                            ))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                let _ =
                                                    this.dict_engine.toggle_dict_collapsed(&id_col);
                                                cx.notify();
                                            })),
                                        )
                                        .child(
                                            toggle_switch(("d-en", uid), enabled, th)
                                                .tooltip(tip(
                                                    "Enable or disable this dictionary in the popup",
                                                    th.dark,
                                                ))
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    let _ = this
                                                        .dict_engine
                                                        .toggle_dict_enabled(&id_tog);
                                                    cx.notify();
                                                })),
                                        )
                                        .child(
                                            button(
                                                ("d-det", uid),
                                                "Details",
                                                None,
                                                ButtonVariant::Ghost,
                                                false,
                                                th,
                                            )
                                            .child(icon(
                                                if details_open {
                                                    Icon::Collapse
                                                } else {
                                                    Icon::Expand
                                                },
                                                11.0,
                                                false,
                                                th.subtext1,
                                            ))
                                            .h(th.sz(24.0))
                                            .px(px(6.0))
                                            .text_size(th.sz(11.0))
                                            .on_click({
                                                let id_det = d.id.clone();
                                                cx.listener(move |this, _, _, cx| {
                                                    if this.dict_expanded_id.as_deref()
                                                        == Some(id_det.as_str())
                                                    {
                                                        this.dict_expanded_id = None;
                                                    } else {
                                                        this.dict_expanded_id =
                                                            Some(id_det.clone());
                                                    }
                                                    cx.notify();
                                                })
                                            }),
                                        )
                                        .child(
                                            button(
                                                ("d-del", uid),
                                                "",
                                                Some(Icon::Delete),
                                                ButtonVariant::Ghost,
                                                is_updating,
                                                th,
                                            )
                                            .h(th.sz(24.0))
                                            .px(px(6.0))
                                            .tooltip(tip(
                                                "Remove this dictionary from disk",
                                                th.dark,
                                            ))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.ask_delete_file(
                                                    "dict",
                                                    id_del.clone(),
                                                    title_del.clone(),
                                                    cx,
                                                );
                                            })),
                                        ),
                                ),
                        )
                        .when(lang_open, |card| card.child(lang_picker))
                        .when(details_open, |card| {
                            card.child(
                                div()
                                    .mt(px(6.0))
                                    .pt(px(6.0))
                                    .border_t_1()
                                    .border_color(with_alpha(th.hairline, 0.45))
                                    .flex()
                                    .flex_col()
                                    .gap(px(3.0))
                                    .text_size(th.sz(11.0))
                                    .text_color(th.subtext1)
                                    .child(format!(
                                        "Folder ID: {} · Type: {} · Size: {} · Auto-update URL: {}",
                                        d.id,
                                        d.kind,
                                        sz_str,
                                        if d.has_update_url { "Yes" } else { "None" }
                                    ))
                                    .when_some(d.description.clone(), |c, desc| {
                                        c.child(
                                            div()
                                                .text_color(th.muted)
                                                .child(desc),
                                        )
                                    }),
                            )
                        }),
                );
            }
        }
    }

    let dict_tab = app.settings_dict_tab;
    let dict_tabs = segmented_track(th)
        .child(
            segmented_item(
                "set-dict-tab-pop",
                "Popup & display",
                dict_tab == DictSettingsTab::Popup,
                th,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.settings_dict_tab = DictSettingsTab::Popup;
                this.settings_dict_theme_open = false;
                this.settings_dict_lang_open = None;
                cx.notify();
            })),
        )
        .child(
            segmented_item(
                "set-dict-controls",
                "Controls",
                dict_tab == DictSettingsTab::Controls,
                th,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.settings_dict_tab = DictSettingsTab::Controls;
                this.settings_dict_theme_open = false;
                this.settings_dict_lang_open = None;
                cx.notify();
            })),
        )
        .child(
            segmented_item(
                "set-dict-tab-inst",
                format!("Installed ({})", dicts.len()),
                dict_tab == DictSettingsTab::Installed,
                th,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.settings_dict_tab = DictSettingsTab::Installed;
                cx.notify();
            })),
        )
        .child(
            segmented_item(
                "set-dict-tab-start",
                {
                    let vis_starter = app.visible_languages(&[]);
                    let n = hanstat_dict::defaults::ALL
                        .iter()
                        .filter(|s| vis_starter.contains(&s.lang))
                        .count();
                    format!("Starter ({n})")
                },
                dict_tab == DictSettingsTab::Starter,
                th,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.settings_dict_tab = DictSettingsTab::Starter;
                cx.notify();
            })),
        );

    let popup_card = card(th)
                .flex()
                .flex_col()
                .child(setting_row(
                    "Lookup modifier key",
                    "Hold this key while hovering over any word, or choose No key to rest on a word",
                    segmented_track(th)
                        .child(
                            segmented_item("dm-shift", "Shift", cur_mod == LookupModifier::Shift, th)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.dict_engine.config.lookup_key = LookupModifier::Shift;
                                    this.dict_engine.save_config();
                                    cx.notify();
                                })),
                        )
                        .child(
                            segmented_item("dm-alt", "Alt", cur_mod == LookupModifier::Alt, th)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.dict_engine.config.lookup_key = LookupModifier::Alt;
                                    this.dict_engine.save_config();
                                    cx.notify();
                                })),
                        )
                        .child(
                            segmented_item("dm-ctrl", "Ctrl", cur_mod == LookupModifier::Ctrl, th)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.dict_engine.config.lookup_key = LookupModifier::Ctrl;
                                    this.dict_engine.save_config();
                                    cx.notify();
                                })),
                        )
                        .child(
                            segmented_item("dm-none", "No key", cur_mod == LookupModifier::None, th)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.dict_engine.config.lookup_key = LookupModifier::None;
                                    this.dict_engine.save_config();
                                    cx.notify();
                                })),
                        ),
                    th,
                ))
                .when(cur_mod != LookupModifier::None, |c| {
                    c.child(setting_row(
                        match cur_mod {
                            LookupModifier::Shift => "Tap Shift again to dismiss popup",
                            LookupModifier::Alt => "Tap Alt again to dismiss popup",
                            LookupModifier::Ctrl => "Tap Ctrl again to dismiss popup",
                            LookupModifier::None => unreachable!(),
                        },
                        "Press and release the lookup modifier key again while the popup is open to close it",
                        toggle_switch(
                            "dict-dismiss-key",
                            cfg.dismiss_on_lookup_key,
                            th,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.dict_engine.config.dismiss_on_lookup_key =
                                !this.dict_engine.config.dismiss_on_lookup_key;
                            this.dict_engine.save_config();
                            cx.notify();
                        })),
                        th,
                    ))
                })
                .when(cur_mod == LookupModifier::None, |c| {
                    c.child(setting_row(
                        "Scan delay",
                        "How long the pointer rests on a word before looking it up (0–2000 ms)",
                        div()
                            .flex()
                            .items_center()
                            .gap(px(5.0))
                            .child(
                                button(
                                    "dict-scan-dec",
                                    "",
                                    Some(Icon::Remove),
                                    ButtonVariant::Secondary,
                                    false,
                                    th,
                                )
                                    .h(th.sz(26.0))
                                    .px(px(8.0))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.dict_engine.config.scan_delay_ms =
                                            this.dict_engine.config.scan_delay_ms.saturating_sub(50);
                                        this.dict_engine.save_config();
                                        this.sync_numeric_inputs(cx);
                                        cx.notify();
                                    })),
                            )
                            .child(div().w(th.sz(62.0)).child(scan_delay_el))
                            .child(
                                button(
                                    "dict-scan-inc",
                                    "",
                                    Some(Icon::Add),
                                    ButtonVariant::Secondary,
                                    false,
                                    th,
                                )
                                    .h(th.sz(26.0))
                                    .px(px(8.0))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.dict_engine.config.scan_delay_ms =
                                            (this.dict_engine.config.scan_delay_ms + 50).min(2000);
                                        this.dict_engine.save_config();
                                        this.sync_numeric_inputs(cx);
                                        cx.notify();
                                    })),
                            )
                            .child(div().text_size(th.sz(11.5)).text_color(th.muted).child("ms")),
                        th,
                    ))
                })
                .child(setting_row(
                    "Auto-hide popup when pointer leaves text",
                    "Close the dictionary popup automatically after the pointer leaves the text (stays open while hovering the popup). A popup opened from another one closes when the pointer goes back to that one",
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.0))
                        .child(
                            toggle_switch("dict-autohide", cfg.auto_hide, th).on_click(cx.listener(
                                |this, _, _, cx| {
                                    this.dict_engine.config.auto_hide =
                                        !this.dict_engine.config.auto_hide;
                                    this.dict_engine.save_config();
                                    cx.notify();
                                },
                            )),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(5.0))
                                .opacity(if cfg.auto_hide { 1.0 } else { 0.45 })
                                .child(
                                    div()
                                        .text_size(th.sz(11.5))
                                        .text_color(th.muted)
                                        .child("after"),
                                )
                                .child(
                                    button(
                                        "dict-hide-dec",
                                        "",
                                        Some(Icon::Remove),
                                        ButtonVariant::Secondary,
                                        false,
                                        th,
                                    )
                                    .h(th.sz(26.0))
                                    .px(px(8.0))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.dict_engine.config.hide_delay_ms = this
                                            .dict_engine
                                            .config
                                            .hide_delay_ms
                                            .saturating_sub(100);
                                        this.dict_engine.save_config();
                                        this.sync_numeric_inputs(cx);
                                        cx.notify();
                                    })),
                                )
                                .child(div().w(th.sz(62.0)).child(hide_delay_el))
                                .child(
                                    button(
                                        "dict-hide-inc",
                                        "",
                                        Some(Icon::Add),
                                        ButtonVariant::Secondary,
                                        false,
                                        th,
                                    )
                                    .h(th.sz(26.0))
                                    .px(px(8.0))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.dict_engine.config.hide_delay_ms =
                                            (this.dict_engine.config.hide_delay_ms + 100).min(5000);
                                        this.dict_engine.save_config();
                                        this.sync_numeric_inputs(cx);
                                        cx.notify();
                                    })),
                                )
                                .child(
                                    div().text_size(th.sz(11.5)).text_color(th.muted).child("ms"),
                                ),
                        ),
                    th,
                ))
                .when(app.has_visible_lang(Lang::Zh), |d| {
                    d.child(setting_row(
                        "Tone-coloured pinyin & headword",
                        "Colour Pinyin syllables and optionally headword characters by Mandarin tone",
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.0))
                            .child(
                                button(
                                    "dict-tone-py",
                                    "Pinyin",
                                    if cfg.tone_colors { Some(Icon::Confirm) } else { None },
                                    if cfg.tone_colors {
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
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.dict_engine.config.tone_colors =
                                        !this.dict_engine.config.tone_colors;
                                    this.dict_engine.save_config();
                                    cx.notify();
                                })),
                            )
                            .child(
                                button(
                                    "dict-tone-word",
                                    "Characters",
                                    if cfg.tone_colors_word {
                                        Some(Icon::Confirm)
                                    } else {
                                        None
                                    },
                                    if cfg.tone_colors_word {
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
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.dict_engine.config.tone_colors_word =
                                        !this.dict_engine.config.tone_colors_word;
                                    this.dict_engine.save_config();
                                    cx.notify();
                                })),
                            ),
                        th,
                    ))
                })
                .child(setting_row(
                    "Show words your dictionaries don’t have",
                    "Put the book’s word on top as an entry of its own, to mark it known or add it to Anki. When off, it only shows if nothing else is found",
                    toggle_switch("dict-show-unlisted", cfg.show_unlisted, th).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.dict_engine.config.show_unlisted =
                                !this.dict_engine.config.show_unlisted;
                            this.dict_engine.save_config();
                            cx.notify();
                        }),
                    ),
                    th,
                ))
                .when(app.has_visible_lang(Lang::Zh) || app.has_visible_lang(Lang::Ja), |d| {
                    d.child(setting_row(
                        "Show kanji / character info cards",
                        "Attach installed kanji dictionary entries (stroke count, readings, meanings) below headwords",
                        toggle_switch("dict-show-kanji", cfg.show_kanji, th).on_click(cx.listener(
                            |this, _, _, cx| {
                                this.dict_engine.config.show_kanji =
                                    !this.dict_engine.config.show_kanji;
                                this.dict_engine.save_config();
                                cx.notify();
                            },
                        )),
                        th,
                    ))
                })
                .when(app.has_visible_lang(Lang::Ja), |d| {
                    d.child(setting_row(
                        "Pitch accent (Japanese)",
                        "From installed pitch-accent dictionaries: the downstep line over the reading, and optional colours by pattern (平板 heiban, 頭高 atamadaka, 中高 nakadaka, 尾高 odaka)",
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.0))
                            .child(
                                button(
                                    "dict-pitch-line",
                                    "Line",
                                    if cfg.pitch_line { Some(Icon::Confirm) } else { None },
                                    if cfg.pitch_line {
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
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.dict_engine.config.pitch_line =
                                        !this.dict_engine.config.pitch_line;
                                    this.dict_engine.save_config();
                                    cx.notify();
                                })),
                            )
                            .child(
                                button(
                                    "dict-pitch-read",
                                    "Reading colour",
                                    if cfg.pitch_colors { Some(Icon::Confirm) } else { None },
                                    if cfg.pitch_colors {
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
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.dict_engine.config.pitch_colors =
                                        !this.dict_engine.config.pitch_colors;
                                    this.dict_engine.save_config();
                                    cx.notify();
                                })),
                            )
                            .child(
                                button(
                                    "dict-pitch-word",
                                    "Headword colour",
                                    if cfg.pitch_colors_word { Some(Icon::Confirm) } else { None },
                                    if cfg.pitch_colors_word {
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
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.dict_engine.config.pitch_colors_word =
                                        !this.dict_engine.config.pitch_colors_word;
                                    this.dict_engine.save_config();
                                    cx.notify();
                                })),
                            ),
                        th,
                    ))
                })
                .when(app.has_visible_gender_lang(), |d| {
                    d.child(setting_row(
                        "Noun gender colours (German / French / Spanish)",
                        "Colour der/die/das, le/la & el/la badges or headwords by grammatical gender (masculine, feminine, neuter)",
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                button(
                                    "dict-gender-badge",
                                    "Badge colour",
                                    if cfg.gender_colors { Some(Icon::Confirm) } else { None },
                                    if cfg.gender_colors {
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
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.dict_engine.config.gender_colors =
                                        !this.dict_engine.config.gender_colors;
                                    this.dict_engine.save_config();
                                    cx.notify();
                                })),
                            )
                            .child(
                                button(
                                    "dict-gender-word",
                                    "Headword colour",
                                    if cfg.gender_colors_word {
                                        Some(Icon::Confirm)
                                    } else {
                                        None
                                    },
                                    if cfg.gender_colors_word {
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
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.dict_engine.config.gender_colors_word =
                                        !this.dict_engine.config.gender_colors_word;
                                    this.dict_engine.save_config();
                                    cx.notify();
                                })),
                            ),
                        th,
                    ))
                })
                .when(app.has_visible_gender_lang() && (cfg.gender_colors || cfg.gender_colors_word), |d| {
                    d.child(setting_row(
                        "Noun gender colour palette",
                        "Palette for masculine, feminine, and neuter nouns",
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .children(
                                [
                                    ("dict-gpal-def", "Theme", None),
                                    (
                                        "dict-gpal-pastel",
                                        "Pastel",
                                        Some([[116, 168, 232], [232, 128, 148], [122, 198, 144]]),
                                    ),
                                    (
                                        "dict-gpal-bright",
                                        "Bright",
                                        Some([[37, 99, 235], [220, 38, 38], [22, 163, 74]]),
                                    ),
                                ]
                                .into_iter()
                                .map(|(id, label, val)| {
                                    let active = cfg.custom_gender_colors == val;
                                    button(
                                        id,
                                        label,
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
                                    .text_size(th.sz(11.5))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.dict_engine.config.custom_gender_colors = val;
                                        this.dict_engine.save_config();
                                        cx.notify();
                                    }))
                                }),
                            ),
                        th,
                    ))
                })
                .child(setting_row(
                    "Show dictionary names",
                    "Label definition sections and frequency badges with their dictionary names",
                    toggle_switch("dict-show-names", cfg.show_dict_names, th).on_click(cx.listener(
                        |this, _, _, cx| {
                            let cfg = &mut this.dict_engine.config;
                            cfg.show_dict_names = !cfg.show_dict_names;
                            this.dict_engine.save_config();
                            cx.notify();
                        },
                    )),
                    th,
                ))
                .child(setting_row(
                    "Show frequency ranks",
                    "Display frequency list badges (e.g. Bilibili, Danmei) under the headword",
                    toggle_switch("dict-show-freq", cfg.show_freq, th).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.dict_engine.config.show_freq = !this.dict_engine.config.show_freq;
                            this.dict_engine.save_config();
                            cx.notify();
                        },
                    )),
                    th,
                ))
                .when(cfg.show_freq, |card| {
                    card.child(setting_row(
                        "Use harmonic mean",
                        "Show one combined rank using the first positive rank from each dictionary",
                        toggle_switch("dict-harmonic-freq", cfg.harmonic_freq, th).on_click(
                            cx.listener(|this, _, _, cx| {
                                let cfg = &mut this.dict_engine.config;
                                cfg.harmonic_freq = !cfg.harmonic_freq;
                                this.dict_engine.save_config();
                                cx.notify();
                            }),
                        ),
                        th,
                    ))
                })
                .child(setting_block(
                    "Sort entries by frequency list",
                    "Order readings and headwords of equal length by rank from this frequency list",
                    {
                        let freq_list = app.dict_engine.freq_dicts();
                        let cur_sort = cfg.freq_sort.clone();
                        let mut row = div().w_full().flex().flex_wrap().items_center().gap(px(6.0));
                        row = row.child(
                            button(
                                "dict-fsort-none",
                                "Default",
                                None,
                                if cur_sort.is_none() {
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
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.dict_engine.config.freq_sort = None;
                                this.dict_engine.save_config();
                                this.dict_engine.reload();
                                cx.notify();
                            })),
                        );
                        for (fi, (fid, ftitle)) in freq_list.into_iter().enumerate() {
                            let active = cur_sort.as_deref() == Some(fid.as_str());
                            let fid_set = fid.clone();
                            row = row.child(
                                button(
                                    ("dict-fsort", fi),
                                    ftitle,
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
                                    this.dict_engine.config.freq_sort = Some(fid_set.clone());
                                    this.dict_engine.save_config();
                                    this.dict_engine.reload();
                                    cx.notify();
                                })),
                            );
                        }
                        row
                    },
                    th,
                ))
                .child(setting_row(
                    "Show vocabulary levels",
                    {
                        let mut ex: Vec<&str> = Vec::new();
                        if app.has_visible_lang(Lang::Zh) {
                            ex.push("“HSK 5”");
                            ex.push("“TOCFL Level 1”");
                        }
                        if app.has_visible_lang(Lang::Ja) {
                            ex.push("“JLPT N3”");
                        }
                        if app.has_visible_lang(Lang::Ko) {
                            ex.push("“NIKL 2”");
                        }
                        if app.has_visible_latin() {
                            ex.push("“CEFR B1”");
                        }
                        if ex.is_empty() {
                            "Show curriculum level pills under the headword".to_owned()
                        } else {
                            format!(
                                "Show level pills such as {} under the headword",
                                ex.join(", ")
                            )
                        }
                    },
                    toggle_switch("dict-show-lvl", cfg.show_levels, th).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.dict_engine.config.show_levels =
                                !this.dict_engine.config.show_levels;
                            this.dict_engine.save_config();
                            cx.notify();
                        },
                    )),
                    th,
                ))
                .child(setting_row(
                    "Show how often the word occurs",
                    "Show “N× in this book · M× in B books” under the headword",
                    toggle_switch("dict-show-cnt", cfg.show_counts, th).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.dict_engine.config.show_counts =
                                !this.dict_engine.config.show_counts;
                            this.dict_engine.save_config();
                            cx.notify();
                        },
                    )),
                    th,
                ))
                .child(setting_row(
                    "Show how often you looked it up",
                    "Show “Looked up N×” under the headword (lookups are still recorded for Vocabulary)",
                    toggle_switch("dict-show-lu", cfg.show_lookups, th).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.dict_engine.config.show_lookups =
                                !this.dict_engine.config.show_lookups;
                            this.dict_engine.save_config();
                            cx.notify();
                        },
                    )),
                    th,
                ))
                .child(setting_block(
                    "Popup theme",
                    "Follow the active Reader page theme, or pin the dictionary popup to its own palette",
                    {
                        let cur_pt = cfg.popup_theme.clone();
                        let own = crate::theme::own_popup_theme(&cur_pt, &app.custom_themes);
                        let same_active = own.is_none();
                        let active_label =
                            own.map_or_else(|| "Same as pages".to_owned(), |(name, _)| name);
                        let mut prow = div().w_full().flex().flex_wrap().items_center().gap(px(6.0));
                        prow = prow.child(
                            button(
                                "dict-ptheme-same",
                                "Same as pages",
                                if same_active { Some(Icon::Confirm) } else { None },
                                if same_active {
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
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.dict_engine.config.popup_theme = "pages".to_owned();
                                this.dict_engine.save_config();
                                this.settings_dict_theme_open = false;
                                cx.notify();
                            })),
                        );
                        for (ti, t) in READER_THEMES.iter().enumerate() {
                            let active = cur_pt == t.id;
                            let tid = t.id;
                            prow = prow.child(
                                div()
                                    .id(("dict-ptheme", ti))
                                    .h(th.sz(28.0))
                                    .px(px(10.0))
                                    .rounded(px(7.0))
                                    .bg(t.page())
                                    .border_2()
                                    .border_color(if active {
                                        th.mauve
                                    } else {
                                        t.border()
                                    })
                                    .cursor(CursorStyle::PointingHand)
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .text_size(th.sz(11.5))
                                    .font_weight(if active {
                                        FontWeight::SEMIBOLD
                                    } else {
                                        FontWeight::MEDIUM
                                    })
                                    .text_color(t.ink())
                                    .child(
                                        div()
                                            .size(px(8.0))
                                            .rounded_full()
                                            .bg(t.accent()),
                                    )
                                    .child(t.name)
                                    .when(active, |d| {
                                        d.child(icon(Icon::Confirm, 11.0, false, t.accent()))
                                    })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.dict_engine.config.popup_theme = tid.to_owned();
                                        this.dict_engine.save_config();
                                        this.settings_dict_theme_open = false;
                                        cx.notify();
                                    })),
                            );
                        }
                        for (ci, ct) in app.custom_themes.iter().enumerate() {
                            let active = cur_pt == ct.id;
                            let rt = ct.to_reader_theme();
                            let cid = ct.id.clone();
                            prow = prow.child(
                                div()
                                    .id(("dict-pctheme", ci))
                                    .h(th.sz(28.0))
                                    .px(px(10.0))
                                    .rounded(px(7.0))
                                    .bg(rt.page())
                                    .border_2()
                                    .border_color(if active {
                                        th.mauve
                                    } else {
                                        rt.border()
                                    })
                                    .cursor(CursorStyle::PointingHand)
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .text_size(th.sz(11.5))
                                    .font_weight(if active {
                                        FontWeight::SEMIBOLD
                                    } else {
                                        FontWeight::MEDIUM
                                    })
                                    .text_color(rt.ink())
                                    .child(
                                        div()
                                            .size(px(8.0))
                                            .rounded_full()
                                            .bg(rt.accent()),
                                    )
                                    .child(ct.name.clone())
                                    .when(active, |d| {
                                        d.child(icon(Icon::Confirm, 11.0, false, rt.accent()))
                                    })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.dict_engine.config.popup_theme = cid.clone();
                                        this.dict_engine.save_config();
                                        this.settings_dict_theme_open = false;
                                        cx.notify();
                                    })),
                            );
                        }
                        div()
                            .w_full()
                            .flex()
                            .flex_col()
                            .gap(px(8.0))
                            .child(
                                button(
                                    "dict-ptheme-toggle",
                                    active_label,
                                    None,
                                    ButtonVariant::Secondary,
                                    false,
                                    th,
                                )
                                .child(icon(
                                    if app.settings_dict_theme_open {
                                        Icon::Collapse
                                    } else {
                                        Icon::Expand
                                    },
                                    11.5,
                                    false,
                                    th.text,
                                ))
                                .h(th.sz(28.0))
                                .px(px(12.0))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.settings_dict_theme_open = !this.settings_dict_theme_open;
                                    cx.notify();
                                })),
                            )
                            .when(app.settings_dict_theme_open, |d| d.child(prow))
                    },
                    th,
                ))
                .child(setting_row(
                    "Popup font & window size",
                    "Adjust dictionary text size or reset the dragged popup dimensions",
                    {
                        let cur_pfs = cfg.font_size.unwrap_or(13.0);
                        let has_custom_sz = cfg.popup_size.is_some();
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                button(
                                    "dict-fs-dn",
                                    "",
                                    Some(Icon::FontSmaller),
                                    ButtonVariant::Secondary,
                                    false,
                                    th,
                                )
                                .h(th.sz(26.0))
                                .px(px(9.0))
                                .tooltip(tip("Smaller text", th.dark))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    let cur = this.dict_engine.config.font_size.unwrap_or(13.0);
                                    this.dict_engine.config.font_size = Some((cur - 1.0).max(10.0));
                                    this.dict_engine.save_config();
                                    cx.notify();
                                })),
                            )
                            .child(
                                div()
                                    .text_size(th.sz(12.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(th.text)
                                    .child(format!("{:.0} px", cur_pfs)),
                            )
                            .child(
                                button(
                                    "dict-fs-up",
                                    "",
                                    Some(Icon::FontLarger),
                                    ButtonVariant::Secondary,
                                    false,
                                    th,
                                )
                                .h(th.sz(26.0))
                                .px(px(9.0))
                                .tooltip(tip("Larger text", th.dark))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let cur = this.dict_engine.config.font_size.unwrap_or(13.0);
                                        this.dict_engine.config.font_size = Some((cur + 1.0).min(26.0));
                                        this.dict_engine.save_config();
                                        cx.notify();
                                    })),
                            )
                            .when(has_custom_sz, |d| {
                                d.child(
                                    button("dict-sz-rst", "Reset size", None, ButtonVariant::Ghost, false, th)
                                        .h(th.sz(26.0))
                                        .px(px(8.0))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.dict_engine.config.popup_size = None;
                                            this.dict_engine.save_config();
                                            cx.notify();
                                        })),
                                )
                            })
                    },
                    th,
                ))
                .when(app.has_visible_lang(Lang::Zh) && (cfg.tone_colors || cfg.tone_colors_word), |c| {
                    c.child(setting_block(
                    "Custom tone colours (Tones 1–4)",
                    "Override the theme's default 1st–4th tone colours in the dictionary popup",
                    {
                        let presets: &[(&str, Option<[[u8; 3]; 4]>)] = &[
                            ("Theme default", None),
                            ("Pleco", Some([[227, 66, 52], [46, 160, 67], [38, 139, 210], [160, 90, 220]])),
                            ("MDBG", Some([[220, 50, 47], [203, 125, 22], [42, 161, 100], [38, 139, 210]])),
                            ("Pastel", Some([[243, 139, 168], [166, 227, 161], [137, 180, 250], [203, 166, 247]])),
                        ];
                        let mut prow = div().w_full().flex().flex_wrap().items_center().gap(px(6.0));
                        for (pi, &(lbl, val)) in presets.iter().enumerate() {
                            let active = cfg.custom_tone_colors == val;
                            let mut pill = div()
                                .id(("tone-pre", pi))
                                .h(th.sz(28.0))
                                .px(px(10.0))
                                .rounded(px(7.0))
                                .bg(if active {
                                    with_alpha(th.mauve, if th.dark { 0.22 } else { 0.16 })
                                } else {
                                    th.surface0
                                })
                                .border_1()
                                .border_color(if active { th.mauve } else { th.hairline })
                                .cursor(CursorStyle::PointingHand)
                                .hover(|s| s.bg(th.hover_fill))
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .text_size(th.sz(11.5))
                                .font_weight(if active {
                                    FontWeight::SEMIBOLD
                                } else {
                                    FontWeight::MEDIUM
                                })
                                .text_color(if active { th.mauve_ink } else { th.text })
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.dict_engine.config.custom_tone_colors = val;
                                    this.dict_engine.save_config();
                                    cx.notify();
                                }))
                                .child(lbl);
                            if let Some(cols) = val {
                                let mut dots = div().flex().items_center().gap(px(3.0));
                                for [r, g, b] in cols {
                                    let hex_c = ((r as u32) << 16) | ((g as u32) << 8) | (b as u32);
                                    dots = dots.child(
                                        div().size(px(7.0)).rounded_full().bg(rgb(hex_c)),
                                    );
                                }
                                pill = pill.child(dots);
                            }
                            prow = prow.child(pill);
                        }
                        let active_cols = cfg.custom_tone_colors.unwrap_or([
                            [227, 66, 52],
                            [46, 160, 67],
                            [38, 139, 210],
                            [160, 90, 220],
                        ]);
                        let slot = app.dict_tone_slot.min(3);
                        let cur_rgb = active_cols[slot];
                        let tone_labels = ["Tone 1 (mā)", "Tone 2 (má)", "Tone 3 (mǎ)", "Tone 4 (mà)"];
                        let swatches: &[([u8; 3], &str)] = &[
                            ([227, 66, 52], "Red"),
                            ([230, 126, 34], "Orange"),
                            ([46, 160, 67], "Green"),
                            ([22, 160, 133], "Teal"),
                            ([38, 139, 210], "Blue"),
                            ([160, 90, 220], "Purple"),
                            ([211, 54, 130], "Pink"),
                            ([181, 137, 0], "Gold"),
                        ];
                        let mut slot_tabs = div().flex().flex_wrap().items_center().gap(px(5.0));
                        for (ti, lbl) in tone_labels.iter().enumerate() {
                            let [r, g, b] = active_cols[ti];
                            let c_u32 = ((r as u32) << 16) | ((g as u32) << 8) | (b as u32);
                            let sel = ti == slot;
                            slot_tabs = slot_tabs.child(
                                div()
                                    .id(("tone-slot", ti))
                                    .px(px(8.0))
                                    .py(px(4.0))
                                    .rounded(px(6.0))
                                    .cursor(CursorStyle::PointingHand)
                                    .bg(if sel {
                                        with_alpha(rgb(c_u32).into(), 0.22)
                                    } else {
                                        th.surface0
                                    })
                                    .border_1()
                                    .border_color(if sel { rgb(c_u32).into() } else { th.hairline })
                                    .text_size(th.sz(11.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(c_u32))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.dict_tone_slot = ti;
                                        let cols = this
                                            .dict_engine
                                            .config
                                            .custom_tone_colors
                                            .unwrap_or([
                                                [227, 66, 52],
                                                [46, 160, 67],
                                                [38, 139, 210],
                                                [160, 90, 220],
                                            ]);
                                        let [rr, gg, bb] = cols[ti];
                                        this.dict_tone_hex_input.update(cx, |inp, cx| {
                                            inp.set_value(format!("#{rr:02X}{gg:02X}{bb:02X}"));
                                            cx.notify();
                                        });
                                        cx.notify();
                                    }))
                                    .child(*lbl),
                            );
                        }
                        let mut sw_row = div().flex().flex_wrap().items_center().gap(px(5.0));
                        for (si, &(srgb, sname)) in swatches.iter().enumerate() {
                            let c_u32 =
                                ((srgb[0] as u32) << 16) | ((srgb[1] as u32) << 8) | (srgb[2] as u32);
                            sw_row = sw_row.child(
                                div()
                                    .id(("tone-sw", si))
                                    .size(px(18.0))
                                    .rounded_full()
                                    .bg(rgb(c_u32))
                                    .border_1()
                                    .border_color(if cur_rgb == srgb {
                                        th.text
                                    } else {
                                        th.hairline
                                    })
                                    .cursor(CursorStyle::PointingHand)
                                    .tooltip(tip(sname, th.dark))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        let mut cols = this
                                            .dict_engine
                                            .config
                                            .custom_tone_colors
                                            .unwrap_or([
                                                [227, 66, 52],
                                                [46, 160, 67],
                                                [38, 139, 210],
                                                [160, 90, 220],
                                            ]);
                                        let s = this.dict_tone_slot.min(3);
                                        cols[s] = srgb;
                                        this.dict_engine.config.custom_tone_colors = Some(cols);
                                        this.dict_engine.save_config();
                                        this.dict_tone_hex_input.update(cx, |inp, cx| {
                                            inp.set_value(format!(
                                                "#{:02X}{:02X}{:02X}",
                                                srgb[0], srgb[1], srgb[2]
                                            ));
                                            cx.notify();
                                        });
                                        cx.notify();
                                    })),
                            );
                        }
                        let mut rgb_row = div().flex().flex_wrap().items_center().gap(px(8.0));
                        for (ci, ch_lbl) in ["R", "G", "B"].iter().enumerate() {
                            let val = cur_rgb[ci];
                            rgb_row = rgb_row.child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(3.0))
                                    .text_size(th.sz(11.0))
                                    .text_color(th.subtext1)
                                    .child(format!("{ch_lbl}:{val}"))
                                    .child(
                                        button(
                                            ("tone-dec", ci),
                                            "",
                                            Some(Icon::Remove),
                                            ButtonVariant::Secondary,
                                            false,
                                            th,
                                        )
                                        .h(th.sz(22.0))
                                        .px(px(6.0))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            let mut cols = this
                                                .dict_engine
                                                .config
                                                .custom_tone_colors
                                                .unwrap_or([
                                                    [227, 66, 52],
                                                    [46, 160, 67],
                                                    [38, 139, 210],
                                                    [160, 90, 220],
                                                ]);
                                            let s = this.dict_tone_slot.min(3);
                                            cols[s][ci] = cols[s][ci].saturating_sub(12);
                                            let [rr, gg, bb] = cols[s];
                                            this.dict_engine.config.custom_tone_colors = Some(cols);
                                            this.dict_engine.save_config();
                                            this.dict_tone_hex_input.update(cx, |inp, cx| {
                                                inp.set_value(format!("#{rr:02X}{gg:02X}{bb:02X}"));
                                                cx.notify();
                                            });
                                            cx.notify();
                                        })),
                                    )
                                    .child(
                                        button(
                                            ("tone-inc", ci),
                                            "",
                                            Some(Icon::Add),
                                            ButtonVariant::Secondary,
                                            false,
                                            th,
                                        )
                                        .h(th.sz(22.0))
                                        .px(px(6.0))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            let mut cols = this
                                                .dict_engine
                                                .config
                                                .custom_tone_colors
                                                .unwrap_or([
                                                    [227, 66, 52],
                                                    [46, 160, 67],
                                                    [38, 139, 210],
                                                    [160, 90, 220],
                                                ]);
                                            let s = this.dict_tone_slot.min(3);
                                            cols[s][ci] = cols[s][ci].saturating_add(12);
                                            let [rr, gg, bb] = cols[s];
                                            this.dict_engine.config.custom_tone_colors = Some(cols);
                                            this.dict_engine.save_config();
                                            this.dict_tone_hex_input.update(cx, |inp, cx| {
                                                inp.set_value(format!("#{rr:02X}{gg:02X}{bb:02X}"));
                                                cx.notify();
                                            });
                                            cx.notify();
                                        })),
                                    ),
                            );
                        }
                        let hex_el = div()
                            .w(th.sz(96.0))
                            .child(text_input(&app.dict_tone_hex_input, th, window, cx));
                        div()
                            .w_full()
                            .flex()
                            .flex_col()
                            .gap(px(8.0))
                            .child(prow)
                            .child(slot_tabs)
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(hex_el)
                                    .child(rgb_row),
                            )
                            .child(sw_row)
                    },
                    th,
                    ))
                })
                .when(app.has_visible_lang(Lang::Ja) && (cfg.pitch_colors || cfg.pitch_colors_word), |c| {
                    c.child(setting_block(
                    "Pitch-accent colours (平板, 頭高, 中高, 尾高)",
                    "Colours for the Japanese accent patterns when pitch colouring is on",
                    {
                        let presets: &[(&str, Option<[[u8; 3]; 4]>)] = &[
                            ("Theme default", None),
                            ("Bright", Some([[38, 139, 210], [220, 50, 47], [230, 140, 30], [46, 160, 67]])),
                            ("Pastel", Some([[137, 180, 250], [243, 139, 168], [250, 179, 135], [166, 227, 161]])),
                        ];
                        let mut prow = div().w_full().flex().flex_wrap().items_center().gap(px(6.0));
                        for (pi, &(lbl, val)) in presets.iter().enumerate() {
                            let active = cfg.custom_pitch_colors == val;
                            let mut pill = div()
                                .id(("pitch-pre", pi))
                                .h(th.sz(28.0))
                                .px(px(10.0))
                                .rounded(px(7.0))
                                .bg(if active {
                                    with_alpha(th.mauve, if th.dark { 0.22 } else { 0.16 })
                                } else {
                                    th.surface0
                                })
                                .border_1()
                                .border_color(if active { th.mauve } else { th.hairline })
                                .cursor(CursorStyle::PointingHand)
                                .hover(|s| s.bg(th.hover_fill))
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .text_size(th.sz(11.5))
                                .font_weight(if active {
                                    FontWeight::SEMIBOLD
                                } else {
                                    FontWeight::MEDIUM
                                })
                                .text_color(if active { th.mauve_ink } else { th.text })
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.dict_engine.config.custom_pitch_colors = val;
                                    this.dict_engine.save_config();
                                    cx.notify();
                                }))
                                .child(lbl);
                            let cols: Vec<gpui::Hsla> = match val {
                                Some(cols) => cols
                                    .iter()
                                    .map(|[r, g, b]| {
                                        rgb(((*r as u32) << 16) | ((*g as u32) << 8) | (*b as u32)).into()
                                    })
                                    .collect(),
                                None => {
                                    use hanstat_reading_core::ja::Accent;
                                    [Accent::Heiban, Accent::Atamadaka, Accent::Nakadaka, Accent::Odaka]
                                        .into_iter()
                                        .map(|a| th.pitch_color(a))
                                        .collect()
                                }
                            };
                            let mut dots = div().flex().items_center().gap(px(3.0));
                            for c in cols {
                                dots = dots.child(div().size(px(7.0)).rounded_full().bg(c));
                            }
                            pill = pill.child(dots);
                            prow = prow.child(pill);
                        }
                        let active_cols = cfg.custom_tone_colors.unwrap_or([
                            [227, 66, 52],
                            [46, 160, 67],
                            [38, 139, 210],
                            [160, 90, 220],
                        ]);
                        let slot = app.dict_tone_slot.min(3);
                        let cur_rgb = active_cols[slot];
                        let tone_labels = ["Tone 1 (mā)", "Tone 2 (má)", "Tone 3 (mǎ)", "Tone 4 (mà)"];
                        let swatches: &[([u8; 3], &str)] = &[
                            ([227, 66, 52], "Red"),
                            ([230, 126, 34], "Orange"),
                            ([46, 160, 67], "Green"),
                            ([22, 160, 133], "Teal"),
                            ([38, 139, 210], "Blue"),
                            ([160, 90, 220], "Purple"),
                            ([211, 54, 130], "Pink"),
                            ([181, 137, 0], "Gold"),
                        ];
                        let mut slot_tabs = div().flex().flex_wrap().items_center().gap(px(5.0));
                        for (ti, lbl) in tone_labels.iter().enumerate() {
                            let [r, g, b] = active_cols[ti];
                            let c_u32 = ((r as u32) << 16) | ((g as u32) << 8) | (b as u32);
                            let sel = ti == slot;
                            slot_tabs = slot_tabs.child(
                                div()
                                    .id(("tone-slot", ti))
                                    .px(px(8.0))
                                    .py(px(4.0))
                                    .rounded(px(6.0))
                                    .cursor(CursorStyle::PointingHand)
                                    .bg(if sel {
                                        with_alpha(rgb(c_u32).into(), 0.22)
                                    } else {
                                        th.surface0
                                    })
                                    .border_1()
                                    .border_color(if sel { rgb(c_u32).into() } else { th.hairline })
                                    .text_size(th.sz(11.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(c_u32))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.dict_tone_slot = ti;
                                        let cols = this
                                            .dict_engine
                                            .config
                                            .custom_tone_colors
                                            .unwrap_or([
                                                [227, 66, 52],
                                                [46, 160, 67],
                                                [38, 139, 210],
                                                [160, 90, 220],
                                            ]);
                                        let [rr, gg, bb] = cols[ti];
                                        this.dict_tone_hex_input.update(cx, |inp, cx| {
                                            inp.set_value(format!("#{rr:02X}{gg:02X}{bb:02X}"));
                                            cx.notify();
                                        });
                                        cx.notify();
                                    }))
                                    .child(*lbl),
                            );
                        }
                        let mut sw_row = div().flex().flex_wrap().items_center().gap(px(5.0));
                        for (si, &(srgb, sname)) in swatches.iter().enumerate() {
                            let c_u32 =
                                ((srgb[0] as u32) << 16) | ((srgb[1] as u32) << 8) | (srgb[2] as u32);
                            sw_row = sw_row.child(
                                div()
                                    .id(("tone-sw", si))
                                    .size(px(18.0))
                                    .rounded_full()
                                    .bg(rgb(c_u32))
                                    .border_1()
                                    .border_color(if cur_rgb == srgb {
                                        th.text
                                    } else {
                                        th.hairline
                                    })
                                    .cursor(CursorStyle::PointingHand)
                                    .tooltip(tip(sname, th.dark))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        let mut cols = this
                                            .dict_engine
                                            .config
                                            .custom_tone_colors
                                            .unwrap_or([
                                                [227, 66, 52],
                                                [46, 160, 67],
                                                [38, 139, 210],
                                                [160, 90, 220],
                                            ]);
                                        let s = this.dict_tone_slot.min(3);
                                        cols[s] = srgb;
                                        this.dict_engine.config.custom_tone_colors = Some(cols);
                                        this.dict_engine.save_config();
                                        this.dict_tone_hex_input.update(cx, |inp, cx| {
                                            inp.set_value(format!(
                                                "#{:02X}{:02X}{:02X}",
                                                srgb[0], srgb[1], srgb[2]
                                            ));
                                            cx.notify();
                                        });
                                        cx.notify();
                                    })),
                            );
                        }
                        let mut rgb_row = div().flex().flex_wrap().items_center().gap(px(8.0));
                        for (ci, ch_lbl) in ["R", "G", "B"].iter().enumerate() {
                            let val = cur_rgb[ci];
                            rgb_row = rgb_row.child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(3.0))
                                    .text_size(th.sz(11.0))
                                    .text_color(th.subtext1)
                                    .child(format!("{ch_lbl}:{val}"))
                                    .child(
                                        button(
                                            ("tone-dec", ci),
                                            "",
                                            Some(Icon::Remove),
                                            ButtonVariant::Secondary,
                                            false,
                                            th,
                                        )
                                        .h(th.sz(22.0))
                                        .px(px(6.0))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            let mut cols = this
                                                .dict_engine
                                                .config
                                                .custom_tone_colors
                                                .unwrap_or([
                                                    [227, 66, 52],
                                                    [46, 160, 67],
                                                    [38, 139, 210],
                                                    [160, 90, 220],
                                                ]);
                                            let s = this.dict_tone_slot.min(3);
                                            cols[s][ci] = cols[s][ci].saturating_sub(12);
                                            let [rr, gg, bb] = cols[s];
                                            this.dict_engine.config.custom_tone_colors = Some(cols);
                                            this.dict_engine.save_config();
                                            this.dict_tone_hex_input.update(cx, |inp, cx| {
                                                inp.set_value(format!("#{rr:02X}{gg:02X}{bb:02X}"));
                                                cx.notify();
                                            });
                                            cx.notify();
                                        })),
                                    )
                                    .child(
                                        button(
                                            ("tone-inc", ci),
                                            "",
                                            Some(Icon::Add),
                                            ButtonVariant::Secondary,
                                            false,
                                            th,
                                        )
                                        .h(th.sz(22.0))
                                        .px(px(6.0))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            let mut cols = this
                                                .dict_engine
                                                .config
                                                .custom_tone_colors
                                                .unwrap_or([
                                                    [227, 66, 52],
                                                    [46, 160, 67],
                                                    [38, 139, 210],
                                                    [160, 90, 220],
                                                ]);
                                            let s = this.dict_tone_slot.min(3);
                                            cols[s][ci] = cols[s][ci].saturating_add(12);
                                            let [rr, gg, bb] = cols[s];
                                            this.dict_engine.config.custom_tone_colors = Some(cols);
                                            this.dict_engine.save_config();
                                            this.dict_tone_hex_input.update(cx, |inp, cx| {
                                                inp.set_value(format!("#{rr:02X}{gg:02X}{bb:02X}"));
                                                cx.notify();
                                            });
                                            cx.notify();
                                        })),
                                    ),
                            );
                        }
                        let hex_el = div()
                            .w(th.sz(96.0))
                            .child(text_input(&app.dict_tone_hex_input, th, window, cx));
                        div()
                            .w_full()
                            .flex()
                            .flex_col()
                            .gap(px(8.0))
                            .child(prow)
                            .child(slot_tabs)
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(hex_el)
                                    .child(rgb_row),
                            )
                            .child(sw_row)
                    },
                    th,
                    ))
                });

    let starter_card = {
        let installed_titles: Vec<String> = dicts.iter().map(|d| d.title.to_lowercase()).collect();
        let mut starter_card = card(th)
            .p(px(16.0))
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(kicker("STARTER DICTIONARIES", th.muted))
            .child(
                div()
                    .text_size(th.sz(12.0))
                    .text_color(th.muted)
                    .child("Install recommended open-source dictionaries with one click."),
            );
        let active_langs = app.visible_languages(&[]);
        let ordered_specs: Vec<(usize, &'static hanstat_dict::defaults::DefaultDict)> =
            hanstat_dict::defaults::ALL
                .iter()
                .enumerate()
                .filter(|(_, s)| active_langs.contains(&s.lang))
                .collect();
        for (si, spec) in ordered_specs {
            let installed = installed_titles
                .iter()
                .any(|t| spec.match_tokens.iter().any(|tok| t.contains(tok)));
            let title = spec.title;
            let url = spec.url;
            let action: gpui::AnyElement = if installed {
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .text_size(th.sz(11.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(th.green_ink)
                    .child(icon(Icon::Confirm, 12.0, false, th.green_ink))
                    .child("Installed")
                    .into_any_element()
            } else {
                button(
                    ("btn-starter-dict", si),
                    if busy { "Busy…" } else { "Install" },
                    Some(Icon::Download),
                    ButtonVariant::Secondary,
                    busy,
                    th,
                )
                .h(th.sz(26.0))
                .px(px(10.0))
                .text_size(th.sz(11.5))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.install_starter_dict_bg(title, url, cx);
                }))
                .into_any_element()
            };
            starter_card = starter_card.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(10.0))
                    .px(px(10.0))
                    .py(px(8.0))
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
                                    .text_size(th.sz(13.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(th.text)
                                    .child(format!("{} · {}", spec.title, spec.lang.name())),
                            )
                            .child(
                                div()
                                    .text_size(th.sz(11.5))
                                    .text_color(th.muted)
                                    .child(spec.subtitle),
                            ),
                    )
                    .child(div().flex_none().child(action)),
            );
        }
        starter_card
    };

    div()
        .flex()
        .flex_col()
        .gap(px(14.0))
        .child(div().flex().child(dict_tabs))
        .child(match dict_tab {
            DictSettingsTab::Popup => popup_card,
            DictSettingsTab::Controls => popup_controls(app, th, cx),
            DictSettingsTab::Installed => list_card,
            DictSettingsTab::Starter => starter_card,
        })
}

fn save_popup_controls(app: &mut YeduApp, cx: &mut Context<YeduApp>) {
    app.dict_engine.config.save_from_sync();
    for rev in &mut app.popup_layout_rev {
        *rev = rev.wrapping_add(1);
    }
    app.notify_dict_popup(cx);
    cx.notify();
}

fn popup_controls(app: &YeduApp, th: &YeduTheme, cx: &mut Context<YeduApp>) -> Div {
    type Control = (&'static str, &'static str, Icon);
    const GROUPS: &[(&str, &[Control])] = &[
        (
            "Word actions",
            &[
                ("speak", "Pronounce word", Icon::Sound),
                ("known", "Mark known", Icon::KnownWord),
                ("name", "Mark as name", Icon::ProperName),
                ("save", "Save word", Icon::SaveWord),
                ("history", "Word history", Icon::WordHistory),
                ("card", "Add or edit card", Icon::AddCard),
            ],
        ),
        (
            "Reading and details",
            &[
                ("reading", "Readings and pinyin", Icon::Languages),
                ("ipa", "Pronunciation (IPA)", Icon::Sound),
                ("forms", "Other written forms", Icon::Copy),
                ("article", "Gender article", Icon::Translate),
                ("status", "Anki status", Icon::Flashcard),
                ("grammar", "Grammar and word breakdown", Icon::Grammar),
                ("fields", "Missing word fields", Icon::TextFile),
            ],
        ),
        (
            "Definitions",
            &[
                ("tags", "Dictionary tags", Icon::Tags),
                ("examples", "Examples", Icon::Reader),
                ("notes", "Usage notes", Icon::Notes),
                ("sources", "Source credits", Icon::Info),
                ("nested", "Look up words in definitions", Icon::Dictionary),
                ("fold", "Expand and collapse dictionaries", Icon::Expand),
                ("dividers", "Divider lines", Icon::List),
            ],
        ),
        (
            "Read aloud",
            &[
                ("replay", "Replay sentence", Icon::Replay),
                ("play", "Play and pause", Icon::Play),
                ("next", "Next sentence", Icon::Next),
                ("jump", "Jump to sentence", Icon::GoToSource),
            ],
        ),
        (
            "Navigation and tools",
            &[
                ("help", "Help with icons and buttons", Icon::Help),
                ("settings", "Dictionary settings", Icon::Settings),
                ("close", "Close button (Esc still works)", Icon::Close),
                ("resize", "Resize handle", Icon::Resize),
            ],
        ),
    ];
    let cfg = &app.dict_engine.config;
    let mut list = card(th).flex().flex_col().child(setting_row(
        "Customize the popup",
        "Only on this computer. Hidden buttons keep their keyboard shortcuts. Turn off folding to leave every dictionary open.",
        button("popup-controls-reset", "Show all", None, ButtonVariant::Secondary,
            cfg.hidden_controls.is_empty(), th)
            .on_click(cx.listener(|this, _, _, cx| {
                for (_, options) in GROUPS {
                    for (key, _, _) in *options {
                        this.dict_engine.config.hidden_controls.remove(*key);
                    }
                }
                save_popup_controls(this, cx);
            })),
        th,
    ));
    for &(title, options) in GROUPS {
        let hide = options.iter().any(|(key, _, _)| cfg.shows(key));
        let group_button = button(
            gpui::SharedString::from(format!("popup-group-{title}")),
            if hide { "Hide group" } else { "Show group" },
            None,
            ButtonVariant::Secondary,
            false,
            th,
        )
        .on_click(cx.listener(move |this, _, _, cx| {
            let hidden = &mut this.dict_engine.config.hidden_controls;
            for &(key, _, _) in options {
                if hide {
                    hidden.insert(key.to_owned());
                } else {
                    hidden.remove(key);
                }
            }
            save_popup_controls(this, cx);
        }));
        let has_zh_ctrl = app.has_visible_lang(Lang::Zh);
        let has_gender_ctrl = app.has_visible_gender_lang();
        let mut grid = div().flex().flex_wrap().gap(th.sz(8.0));
        for &(key, raw_label, glyph) in options {
            if key == "article" && !has_gender_ctrl {
                continue;
            }
            let label = if key == "reading" && !has_zh_ctrl {
                "Readings"
            } else {
                raw_label
            };
            let on = cfg.shows(key);
            let hover = th.surface0;
            grid = grid.child(
                div()
                    .id(gpui::SharedString::from(format!("popup-control-{key}")))
                    .flex()
                    .items_center()
                    .gap(th.sz(10.0))
                    .flex_1()
                    .min_w(th.sz(234.0))
                    .min_h(th.sz(44.0))
                    .px(th.sz(11.0))
                    .py(th.sz(6.0))
                    .rounded(th.sz(8.0))
                    .border_1()
                    .border_color(th.hairline)
                    .cursor(CursorStyle::PointingHand)
                    .hover(move |s| s.bg(hover))
                    .child(icon(
                        glyph,
                        17.0,
                        false,
                        if on { th.text } else { th.muted },
                    ))
                    .child(div().flex_1().min_w_0().text_size(th.sz(13.0)).child(label))
                    .child(toggle_switch(key, on, th))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let cfg = &mut this.dict_engine.config;
                        if !cfg.hidden_controls.remove(key) {
                            cfg.hidden_controls.insert(key.to_owned());
                        }
                        save_popup_controls(this, cx);
                    })),
            );
        }
        list = list.child(
            div()
                .flex()
                .flex_col()
                .gap(th.sz(8.0))
                .p(th.sz(14.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_size(th.sz(14.0))
                                .child(title),
                        )
                        .child(group_button),
                )
                .child(grid),
        );
    }
    list
}

/// A dictionary row dragged by its grip in Settings > Dictionary.
#[derive(Clone)]
pub(super) struct DraggedDict {
    pub(super) id: String,
    pub(super) title: gpui::SharedString,
    pub(super) lang: hanstat_reading_core::lang::Lang,
    pub(super) bg: gpui::Hsla,
    pub(super) fg: gpui::Hsla,
    pub(super) border: gpui::Hsla,
}

/// What follows the pointer while a dictionary row is dragged.
pub(super) struct DraggedDictGhost(pub(super) DraggedDict);

impl Render for DraggedDictGhost {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let d = &self.0;
        div()
            .px(px(10.0))
            .py(px(6.0))
            .rounded(px(8.0))
            .bg(d.bg)
            .border_1()
            .border_color(d.border)
            .text_color(d.fg)
            .text_size(px(13.0))
            .child(d.title.clone())
    }
}

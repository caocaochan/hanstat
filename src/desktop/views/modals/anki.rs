//! Settings: Anki, and the card preview.

use super::*;

pub(super) fn render_settings_anki(
    app: &YeduApp,
    th: &YeduTheme,
    window: &Window,
    cx: &mut Context<YeduApp>,
) -> Div {
    let tab = app.settings_anki_tab;
    let deck_count = app.anki_info.as_ref().map(|i| i.decks.len()).unwrap_or(0);
    let tabs = segmented_track(th)
        .child(
            segmented_item(
                "set-anki-tab-cards",
                "Card creation",
                tab == AnkiSettingsTab::Cards,
                th,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.settings_anki_tab = AnkiSettingsTab::Cards;
                cx.notify();
            })),
        )
        .child(
            segmented_item(
                "set-anki-tab-track",
                "Vocabulary tracking",
                tab == AnkiSettingsTab::Tracking,
                th,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.settings_anki_tab = AnkiSettingsTab::Tracking;
                cx.notify();
            })),
        )
        .child(
            segmented_item(
                "set-anki-tab-decks",
                if deck_count > 0 {
                    format!("Decks & fields ({deck_count})")
                } else {
                    "Decks & fields".to_owned()
                },
                tab == AnkiSettingsTab::Decks,
                th,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.settings_anki_tab = AnkiSettingsTab::Decks;
                cx.notify();
            })),
        );

    let root = div()
        .flex()
        .flex_col()
        .gap(px(14.0))
        .child(div().flex().child(tabs));
    match tab {
        AnkiSettingsTab::Cards => root.child({
            use hanstat_reading_core::lang::Lang;
            let lang = app.anki_card_lang;
            let anki = &app.dict_engine.config.anki;
            let prof = anki.profile(lang);
            let loading = matches!(app.anki_schema, AnkiSchema::Loading);
            let all_markers = app.dict_engine.all_anki_markers();
            let mapped_n = prof.fields.iter().filter(|(_, t)| !t.trim().is_empty()).count();
            let total_n = prof.fields.len();
            let copy_source = Lang::ALL
                .into_iter()
                .find(|&l| l != lang && !anki.profile(l).model.trim().is_empty());
            let other_lang = copy_source.map(|l| l.spec().name).unwrap_or("");
            let other_has_model = copy_source.is_some();
            let first_empty = prof
                .fields
                .first()
                .is_some_and(|(_, t)| t.trim().is_empty());

            // Collapsible Fields editor: free-form editable handlebars TextInput + Yomitan "+" marker picker
            let mut fields_col = div().flex().flex_col().gap(px(6.0));
            if prof.model.is_empty() && prof.fields.is_empty() {
                fields_col = fields_col.child(
                    div()
                        .text_size(th.sz(12.0))
                        .text_color(th.muted)
                        .child("Choose a note type to load its fields."),
                );
            } else {
                for (fi, (fname, ent)) in app.anki_field_inputs.iter().enumerate() {
                    let picker_open = app.anki_marker_picker_idx == Some(fi);
                    let mut row_wrap = div()
                        .flex()
                        .flex_col()
                        .gap(px(5.0))
                        .px(px(10.0))
                        .py(px(6.0))
                        .rounded(px(7.0))
                        .bg(th.mantle)
                        .border_1()
                        .border_color(if picker_open {
                            with_alpha(th.mauve, 0.55)
                        } else {
                            with_alpha(th.hairline, 0.55)
                        })
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .w(th.sz(148.0))
                                        .flex_none()
                                        .overflow_hidden()
                                        .flex()
                                        .items_center()
                                        .gap(px(5.0))
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .text_size(th.sz(12.0))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(th.text)
                                                .truncate()
                                                .child(fname.clone()),
                                        )
                                        .when(fi == 0, |d| {
                                            d.child(
                                                div()
                                                    .id("ac-first-tip")
                                                    .tooltip(tip(
                                                        "First field: Anki uses this field to detect duplicate notes",
                                                        th.dark,
                                                    ))
                                                    .child(pill_badge("1st", th.mauve, th.mauve_ink, th.dark)),
                                            )
                                        }),
                                )
                                .child(
                                    div().flex_1().min_w_0().child(text_input(ent, th, window, cx)),
                                )
                                .child(
                                    button(
                                        ("ac-mbtn", fi),
                                        "",
                                        Some(Icon::Add),
                                        if picker_open {
                                            ButtonVariant::Primary
                                        } else {
                                            ButtonVariant::Secondary
                                        },
                                        false,
                                        th,
                                    )
                                    .w(th.sz(28.0))
                                    .h(th.sz(28.0))
                                    .px(px(0.0))
                                    .text_size(th.sz(13.0))
                                    .tooltip(tip("Insert a Yomitan marker into this field", th.dark))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.anki_marker_picker_idx = if picker_open {
                                            None
                                        } else {
                                            Some(fi)
                                        };
                                        cx.notify();
                                    })),
                                ),
                        );

                    if picker_open {
                        let mut tray = div()
                            .pt(px(5.0))
                            .border_t_1()
                            .border_color(with_alpha(th.hairline, 0.45))
                            .flex()
                            .flex_wrap()
                            .gap(px(4.0));
                        for (mi, (tok, desc)) in all_markers.iter().enumerate() {
                            let tok_c = tok.clone();
                            tray = tray.child(
                                div()
                                    .id(("ac-ins", fi * 64 + mi))
                                    .px(px(7.0))
                                    .py(px(3.0))
                                    .rounded(px(5.0))
                                    .bg(th.base)
                                    .border_1()
                                    .border_color(th.hairline)
                                    .cursor(CursorStyle::PointingHand)
                                    .hover(|s| s.bg(th.hover_fill).border_color(th.mauve))
                                    .tooltip(tip(desc.clone(), th.dark))
                                    .text_size(th.sz(10.5))
                                    .text_color(th.mauve_ink)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.insert_anki_marker_into_field(fi, &tok_c, cx);
                                    }))
                                    .child(tok.clone()),
                            );
                        }
                        row_wrap = row_wrap.child(tray);
                    }
                    fields_col = fields_col.child(row_wrap);
                }
                if first_empty {
                    fields_col = fields_col.child(
                        div()
                            .text_size(th.sz(11.5))
                            .text_color(th.red_ink)
                            .child("The first field needs a template — Anki won't add a note when it's empty."),
                    );
                }
            }

            // Collapsible Markers reference
            let mut markers_ref = div().flex().flex_col().gap(px(4.0));
            for (tok, desc) in &all_markers {
                markers_ref = markers_ref.child(
                    div()
                        .flex()
                        .items_baseline()
                        .gap(px(8.0))
                        .px(px(8.0))
                        .py(px(3.0))
                        .child(
                            div()
                                .flex_none()
                                .text_size(th.sz(11.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(th.mauve_ink)
                                .child(tok.clone()),
                        )
                        .child(
                            div()
                                .flex_1()
                                .text_size(th.sz(11.0))
                                .text_color(th.muted)
                                .child(desc.clone()),
                        ),
                );
            }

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
                        .child(kicker("ANKI CARDS", th.mauve_ink))
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap(px(8.0))
                                .child(anki_language_track(app, lang, th, cx))
                                .child(
                                    button(
                                        "ac-fetch",
                                        if loading { "Loading…" } else { "Refresh" },
                                        Some(Icon::Refresh),
                                        ButtonVariant::Ghost,
                                        loading,
                                        th,
                                    )
                                    .h(th.sz(26.0))
                                    .px(px(9.0))
                                    .text_size(th.sz(11.0))
                                    .tooltip(tip("Refresh decks and note types from AnkiConnect", th.dark))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.fetch_anki_connect_lists(cx);
                                    })),
                                )
                                .child(
                                    toggle_switch("ac-en", anki.enabled, th)
                                        .tooltip(tip("Show the Add-to-Anki card button in the Reader dictionary popup", th.dark))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.dict_engine.config.anki.enabled =
                                                !this.dict_engine.config.anki.enabled;
                                            this.dict_engine.save_config();
                                            this.invalidate_popup_anki_cache();
                                            cx.notify();
                                        })),
                                ),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .gap(px(12.0))
                        .child(Choice::Deck.field(app, th, cx))
                        .child(Choice::Model.field(app, th, cx)),
                )
                .when(!prof.configured(), |d| {
                    d.child(
                        div().flex().flex_wrap().items_center().justify_between().gap(px(6.0))
                            .text_size(th.sz(12.0)).text_color(th.muted)
                            .child("Words save to the book until you choose a deck and map a field.")
                            .when(prof.model.is_empty() && other_has_model && app.anki_pending_model[lang].is_none(), |d| {
                            d.child(
                                button(
                                    "ac-copy-other",
                                    format!("Copy from {other_lang}"),
                                    Some(Icon::Copy),
                                    ButtonVariant::Secondary,
                                    false,
                                    th,
                                )
                                .h(th.sz(24.0))
                                .px(px(8.0))
                                .text_size(th.sz(11.0))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    let Some(src_lang) = copy_source else {
                                        return;
                                    };
                                    let src = this.dict_engine.config.anki.profile(src_lang).clone();
                                    let dst = this.dict_engine.config.anki.profile_mut(lang);
                                    dst.model = src.model;
                                    dst.fields = src.fields;
                                    dst.tags = src.tags;
                                    dst.duplicate_scope = src.duplicate_scope;
                                    dst.check_all_models = src.check_all_models;
                                    dst.allow_duplicates = src.allow_duplicates;
                                    this.dict_engine.save_config();
                                    this.invalidate_popup_anki_cache();
                                    this.sync_anki_card_inputs(cx);
                                    this.push_toast(format!("Copied note type & fields from {other_lang}"), cx);
                                })),
                            )
                        }),
                    )
                })
                // Tags row
                .child(
                    div()
                        .flex()
                        .items_center()
                        .flex_wrap()
                        .gap(px(12.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(220.0))
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .child(div().text_size(th.sz(12.0)).text_color(th.muted).child("Tags"))
                                .child(
                                    div().flex_1().min_w_0().child(text_input(&app.anki_tags_input, th, window, cx)),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .text_size(th.sz(12.0))
                                        .text_color(th.muted)
                                        .child("Duplicate check"),
                                )
                                .child(
                                    segmented_track(th)
                                        .child(
                                            segmented_item(
                                                "ac-dup-deck",
                                                "Deck",
                                                prof.duplicate_scope == hanstat::anki_connect::DuplicateScope::Deck,
                                                th,
                                            )
                                            .tooltip(tip(
                                                "Only flag duplicates already in this deck (and its subdecks)",
                                                th.dark,
                                            ))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                let p = this.dict_engine.config.anki.profile_mut(lang);
                                                if p.duplicate_scope != hanstat::anki_connect::DuplicateScope::Deck {
                                                    p.duplicate_scope = hanstat::anki_connect::DuplicateScope::Deck;
                                                    this.dict_engine.save_config();
                                                    this.invalidate_popup_anki_cache();
                                                    cx.notify();
                                                }
                                            })),
                                        )
                                        .child(
                                            segmented_item(
                                                "ac-dup-coll",
                                                "Collection",
                                                prof.duplicate_scope == hanstat::anki_connect::DuplicateScope::Collection,
                                                th,
                                            )
                                            .tooltip(tip(
                                                "Flag duplicates anywhere in your Anki collection",
                                                th.dark,
                                            ))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                let p = this.dict_engine.config.anki.profile_mut(lang);
                                                if p.duplicate_scope != hanstat::anki_connect::DuplicateScope::Collection {
                                                    p.duplicate_scope = hanstat::anki_connect::DuplicateScope::Collection;
                                                    this.dict_engine.save_config();
                                                    this.invalidate_popup_anki_cache();
                                                    cx.notify();
                                                }
                                            })),
                                        ),
                                ),
                        ),
                )
                // Duplicate options row
                .child(
                    div()
                        .flex()
                        .items_center()
                        .flex_wrap()
                        .gap(px(16.0))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .text_size(th.sz(12.0))
                                        .text_color(th.subtext1)
                                        .child("Check all note types for duplicates"),
                                )
                                .child(
                                    toggle_switch("ac-dup-all", prof.check_all_models, th)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            let p = this.dict_engine.config.anki.profile_mut(lang);
                                            p.check_all_models = !p.check_all_models;
                                            this.dict_engine.save_config();
                                            this.invalidate_popup_anki_cache();
                                            cx.notify();
                                        })),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .text_size(th.sz(12.0))
                                        .text_color(th.subtext1)
                                        .child("Allow duplicate cards"),
                                )
                                .child(
                                    toggle_switch("ac-dup-allow", prof.allow_duplicates, th)
                                        .tooltip(tip(
                                            "Allow adding a card even when it already exists (Shift+click also adds anyway)",
                                            th.dark,
                                        ))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            let p = this.dict_engine.config.anki.profile_mut(lang);
                                            p.allow_duplicates = !p.allow_duplicates;
                                            this.dict_engine.save_config();
                                            cx.notify();
                                        })),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .text_size(th.sz(12.0))
                                        .text_color(th.subtext1)
                                        .child("Quick add without preview"),
                                )
                                .child(
                                    toggle_switch("ac-quick-add", prof.quick_add, th)
                                        .tooltip(tip(
                                            "When off, clicking Add to Anki opens an editable Card Preview modal first (Shift+click always previews)",
                                            th.dark,
                                        ))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            let p = this.dict_engine.config.anki.profile_mut(lang);
                                            p.quick_add = !p.quick_add;
                                            this.dict_engine.save_config();
                                            cx.notify();
                                        })),
                                ),
                        ),
                )
                // Collapsible Fields section
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(8.0))
                        .pt(px(6.0))
                        .border_t_1()
                        .border_color(with_alpha(th.hairline, 0.5))
                        .child(
                            div()
                                .id("ac-tog-fields")
                                .flex()
                                .items_center()
                                .justify_between()
                                .py(px(4.0))
                                .cursor(CursorStyle::PointingHand)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.anki_fields_open = !this.anki_fields_open;
                                    if this.anki_fields_open
                                        && this.anki_field_inputs.len()
                                            != this
                                                .dict_engine
                                                .config
                                                .anki
                                                .profile(this.anki_card_lang)
                                                .fields
                                                .len()
                                    {
                                        this.sync_anki_card_inputs(cx);
                                    }
                                    cx.notify();
                                }))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(6.0))
                                        .text_size(th.sz(12.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(th.text)
                                        .child(icon(if app.anki_fields_open { Icon::Expand } else { Icon::Next }, 12., false, th.text))
                                        .child("Fields"),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(8.0))
                                        .when(total_n > 0, |r| {
                                            r.child(
                                                button(
                                                    "ac-reset-tpl",
                                                    "Reset defaults",
                                                    Some(Icon::Undo),
                                                    ButtonVariant::Ghost,
                                                    false,
                                                    th,
                                                )
                                                .h(th.sz(22.0))
                                                .px(px(8.0))
                                                .text_size(th.sz(11.0))
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    this.reset_anki_profile_templates(lang, cx);
                                                })),
                                            )
                                        })
                                        .child(pill_badge(
                                            if total_n == 0 {
                                                "No fields loaded".to_owned()
                                            } else {
                                                format!("{mapped_n} / {total_n} mapped")
                                            },
                                            th.surface1,
                                            th.subtext1,
                                            th.dark,
                                        )),
                                ),
                        )
                        .when(app.anki_fields_open, |d| d.child(fields_col)),
                )
                // Collapsible Markers reference
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .pt(px(4.0))
                        .border_t_1()
                        .border_color(with_alpha(th.hairline, 0.4))
                        .child(
                            div()
                                .id("ac-tog-markers")
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .py(px(3.0))
                                .cursor(CursorStyle::PointingHand)
                                .text_size(th.sz(12.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(th.subtext1)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.anki_markers_open = !this.anki_markers_open;
                                    cx.notify();
                                }))
                                .child(icon(if app.anki_markers_open { Icon::Expand } else { Icon::Next }, 12., false, th.subtext1))
                                .child("Marker reference"),
                        )
                        .when(app.anki_markers_open, |d| d.child(markers_ref)),
                )
                // Collapsible Connection settings
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(8.0))
                        .pt(px(4.0))
                        .border_t_1()
                        .border_color(with_alpha(th.hairline, 0.4))
                        .child(
                            div()
                                .id("ac-tog-conn")
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .py(px(3.0))
                                .cursor(CursorStyle::PointingHand)
                                .text_size(th.sz(12.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(th.subtext1)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.anki_conn_open = !this.anki_conn_open;
                                    cx.notify();
                                }))
                                .child(icon(if app.anki_conn_open { Icon::Expand } else { Icon::Next }, 12., false, th.subtext1))
                                .child("AnkiConnect settings"),
                        )
                        .when(app.anki_conn_open, |d| {
                            d.child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(10.0))
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .flex()
                                                    .flex_col()
                                                    .gap(px(4.0))
                                                    .child(div().text_size(th.sz(11.0)).text_color(th.muted).child("Address"))
                                                    .child(text_input(&app.anki_url_input, th, window, cx)),
                                            )
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .flex()
                                                    .flex_col()
                                                    .gap(px(4.0))
                                                    .child(div().text_size(th.sz(11.0)).text_color(th.muted).child("API key (optional)"))
                                                    .child(text_input(&app.anki_key_input, th, window, cx)),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_wrap()
                                            .items_center()
                                            .gap(px(8.0))
                                            .child(
                                                button(
                                                    "set-test-ankiconnect",
                                                    "Test AnkiConnect",
                                                    None,
                                                    ButtonVariant::Secondary,
                                                    false,
                                                    th,
                                                )
                                                .h(th.sz(28.0))
                                                .px(px(10.0))
                                                .text_size(th.sz(12.0))
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.test_anki_connect(cx);
                                                })),
                                            )
                                            .when_some(app.anki_connect_status.clone(), |row, st| {
                                                row.child(div().text_size(th.sz(12.0)).text_color(th.subtext1).child(st))
                                            }),
                                    ),
                            )
                        }),
                )
        }),
        AnkiSettingsTab::Tracking => root.child(render_anki_collection(app, th, window, cx)),
        AnkiSettingsTab::Decks => root.child(render_anki_decks_and_fields(app, th, window, cx)),
    }
}

pub(super) fn render_anki_collection(
    app: &YeduApp,
    th: &YeduTheme,
    window: &Window,
    cx: &mut Context<YeduApp>,
) -> Div {
    let (anki_s, profiles) = crate::views::vocab_modal::cached_anki_settings_and_profiles();
    let path_el = text_input(&app.anki_path_input, th, window, cx);

    let mut profile_row = div().flex().flex_wrap().gap(px(6.0));
    for (i, prof) in profiles.iter().enumerate() {
        let selected = anki_s.collection.as_deref() == Some(prof.collection.as_path());
        let p_str = prof.collection.display().to_string();
        profile_row = profile_row.child(
            button(
                ("set-anki-prof", i),
                prof.name.clone(),
                None,
                if selected {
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
                this.set_anki_collection_path(&p_str, cx);
            })),
        );
    }

    let status_el = if let Some(err) = &app.anki_error {
        div()
            .text_size(th.sz(12.0))
            .text_color(th.red_ink)
            .child(format!("Could not open collection: {err}"))
    } else if !anki_s.enabled {
        div()
            .text_size(th.sz(12.0))
            .text_color(th.muted)
            .child("Collection tracking is off.")
    } else if let Some(info) = &app.anki_info {
        div()
            .text_size(th.sz(12.0))
            .text_color(th.green_ink)
            .child(format!(
                "Connected · {} decks · {} note types",
                info.decks.len(),
                info.note_types.len()
            ))
    } else if anki_s.collection.is_some() {
        div()
            .text_size(th.sz(12.0))
            .text_color(th.muted)
            .child("Loading collection metadata…")
    } else {
        div()
            .text_size(th.sz(12.0))
            .text_color(th.muted)
            .child("No collection.anki2 selected yet.")
    };

    div()
        .flex()
        .flex_col()
        .gap(px(14.0))
        .child(
            card(th)
                .p(px(18.0))
                .flex()
                .flex_col()
                .gap(px(14.0))
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap(th.sz(12.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(kicker("ANKI COLLECTION", th.muted))
                                .child(
                                    div()
                                        .w_full()
                                        .text_size(th.sz(12.0))
                                        .text_color(th.subtext1)
                                        .child("Count words from your Anki collection as known."),
                                ),
                        )
                        .child(
                            toggle_switch("set-anki-en", anki_s.enabled, th).on_click(cx.listener(
                                |this, _, _, cx| {
                                    let (mut s, _) = hanstat::anki::Settings::load();
                                    s.enabled = !s.enabled;
                                    let enabled = s.enabled;
                                    let _ = s.save();
                                    crate::views::vocab_modal::invalidate_anki_view_cache();
                                    if enabled {
                                        this.reload_anki_info(cx);
                                    } else {
                                        this.trigger_library_recompute(cx);
                                    }
                                },
                            )),
                        ),
                )
                .when(!profiles.is_empty(), |d| {
                    d.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .text_size(th.sz(11.5))
                                    .text_color(th.muted)
                                    .child("Detected Anki profiles"),
                            )
                            .child(profile_row),
                    )
                })
                .when(profiles.is_empty(), |d| {
                    d.child(
                        div()
                            .text_size(th.sz(12.0))
                            .text_color(th.muted)
                            .child("No Anki installation was detected in the default folder. Paste the path to collection.anki2 or browse below."),
                    )
                })
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(div().flex_1().min_w_0().child(path_el))
                        .child(
                            button(
                                "set-anki-apply",
                                "Apply",
                                None,
                                ButtonVariant::Secondary,
                                false,
                                th,
                            )
                            .h(th.sz(32.0))
                            .px(px(12.0))
                            .text_size(th.sz(12.0))
                            .on_click(cx.listener(|this, _, _, cx| {
                                let val = this.anki_path_input.read(cx).value.clone();
                                this.set_anki_collection_path(&val, cx);
                            })),
                        )
                        .child(
                            button(
                                "set-anki-browse",
                                "Browse…",
                                Some(Icon::Folder),
                                ButtonVariant::Primary,
                                false,
                                th,
                            )
                            .h(th.sz(32.0))
                            .px(px(12.0))
                            .text_size(th.sz(12.0))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.browse_anki_collection(cx);
                            })),
                        )
                        .child(
                            button(
                                "set-anki-reload",
                                "Reload",
                                Some(Icon::Refresh),
                                ButtonVariant::Secondary,
                                false,
                                th,
                            )
                            .h(th.sz(32.0))
                            .px(px(10.0))
                            .text_size(th.sz(12.0))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.reload_anki_info(cx);
                                this.push_toast("Anki collection reloaded", cx);
                            })),
                        )
                        .child(
                            button(
                                "set-anki-clear-cache",
                                "Clear cache",
                                Some(Icon::Delete),
                                ButtonVariant::Ghost,
                                false,
                                th,
                            )
                            .h(th.sz(32.0))
                            .px(px(10.0))
                            .text_size(th.sz(12.0))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.clear_anki_cache(cx);
                            })),
                        )
                        .when(anki_s.collection.is_some(), |d| {
                            d.child(
                                button(
                                    "set-anki-clear",
                                    "Clear",
                                    Some(Icon::Close),
                                    ButtonVariant::Ghost,
                                    false,
                                    th,
                                )
                                .h(th.sz(32.0))
                                .px(px(10.0))
                                .text_size(th.sz(12.0))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.clear_anki_collection_path(cx);
                                })),
                            )
                        }),
                )
                .when_some(
                    {
                        let s = crate::sync_backend::synced_anki_summary();
                        (s.total > 0).then_some((s.known, s.total, s.langs, s.source))
                    },
                    |d, (known, total, langs, src)| {
                        let via = src
                            .map(|s| format!(" · last updated from {s}"))
                            .unwrap_or_default();
                        d.child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(8.0))
                                .pt(px(4.0))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_size(th.sz(11.5))
                                        .text_color(th.subtext1)
                                        .child(format!(
                                            "Synced Anki words: {} known ({} tracked across {} {}){via}",
                                            crate::store::fmt_int(known as u64),
                                            crate::store::fmt_int(total as u64),
                                            langs,
                                            if langs == 1 { "language" } else { "languages" }
                                        )),
                                )
                                .child(
                                    button(
                                        "set-anki-clear-synced",
                                        if app.clear_synced_armed {
                                            "Click again to confirm"
                                        } else {
                                            "Clear synced"
                                        },
                                        Some(Icon::Delete),
                                        if app.clear_synced_armed {
                                            ButtonVariant::Danger
                                        } else {
                                            ButtonVariant::Ghost
                                        },
                                        false,
                                        th,
                                    )
                                    .h(th.sz(28.0))
                                    .px(px(8.0))
                                    .text_size(th.sz(11.5))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.clear_synced_armed = !this.clear_synced_armed;
                                        if this.clear_synced_armed {
                                            return cx.notify();
                                        }
                                        crate::sync_backend::clear_synced_anki_known();
                                        crate::views::vocab_modal::invalidate_anki_view_cache();
                                        this.trigger_library_recompute(cx);
                                        this.push_toast("Cleared the Anki words of your other devices", cx);
                                    })),
                                ),
                        )
                    },
                )
                .child(status_el)
                .when_some(
                    app.reader_knowledge[app.anki_card_lang].as_ref(),
                    |d, k| {
                        use hanstat::anki::Status;
                        let mut mat = 0usize;
                        let mut yng = 0usize;
                        let mut lrn = 0usize;
                        let mut nw = 0usize;
                        for st in k.words.values() {
                            match st {
                                Status::Mature => mat += 1,
                                Status::Young => yng += 1,
                                Status::Learning => lrn += 1,
                                Status::New => nw += 1,
                                _ => {}
                            }
                        }
                        if mat + yng + lrn + nw == 0 {
                            return d;
                        }
                        d.child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap(px(6.0))
                                .child(pill_badge(
                                    format!("Mature: {}", fmt_int(mat as u64)),
                                    th.green,
                                    th.green_ink,
                                    th.dark,
                                ))
                                .child(pill_badge(
                                    format!("Young: {}", fmt_int(yng as u64)),
                                    th.teal,
                                    th.teal_ink,
                                    th.dark,
                                ))
                                .child(pill_badge(
                                    format!("Learning: {}", fmt_int(lrn as u64)),
                                    th.peach,
                                    th.peach_ink,
                                    th.dark,
                                ))
                                .child(pill_badge(
                                    format!("New: {}", fmt_int(nw as u64)),
                                    th.blue,
                                    th.blue_ink,
                                    th.dark,
                                )),
                        )
                    },
                ),
        )
        .child(
            card(th)
                .flex()
                .flex_col()
                .child(setting_row(
                    "Include suspended cards",
                    "Count suspended cards by their interval instead of ignoring them",
                    toggle_switch("set-anki-susp", anki_s.include_suspended, th).on_click(
                        cx.listener(|this, _, _, cx| {
                            let (mut s, _) = hanstat::anki::Settings::load();
                            s.include_suspended = !s.include_suspended;
                            let _ = s.save();
                            crate::sync_backend::touch_sync_settings(&["anki_config"]);
                            crate::views::vocab_modal::invalidate_anki_view_cache();
                            this.trigger_library_recompute(cx);
                        }),
                    ),
                    th,
                ))
                .child(setting_row(
                    "Judge maturity by FSRS stability",
                    format!(
                        "Threshold: {} days stability (instead of 21-day interval)",
                        anki_s.mature_stability_days
                    ),
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .when(anki_s.mature_by_stability, |row| {
                            let days = anki_s.mature_stability_days;
                            row.child(
                                segmented_track(th)
                                    .child(segmented_item("set-fsrs-14", "14d", days == 14, th).on_click(cx.listener(|this, _, _, cx| {
                                        let (mut s, _) = hanstat::anki::Settings::load();
                                        s.mature_stability_days = 14;
                                        let _ = s.save();
                                        crate::sync_backend::touch_sync_settings(&["anki_config"]);
                                        crate::views::vocab_modal::invalidate_anki_view_cache();
                                        this.trigger_library_recompute(cx);
                                    })))
                                    .child(segmented_item("set-fsrs-21", "21d", days == 21, th).on_click(cx.listener(|this, _, _, cx| {
                                        let (mut s, _) = hanstat::anki::Settings::load();
                                        s.mature_stability_days = 21;
                                        let _ = s.save();
                                        crate::sync_backend::touch_sync_settings(&["anki_config"]);
                                        crate::views::vocab_modal::invalidate_anki_view_cache();
                                        this.trigger_library_recompute(cx);
                                    })))
                                    .child(segmented_item("set-fsrs-30", "30d", days == 30, th).on_click(cx.listener(|this, _, _, cx| {
                                        let (mut s, _) = hanstat::anki::Settings::load();
                                        s.mature_stability_days = 30;
                                        let _ = s.save();
                                        crate::sync_backend::touch_sync_settings(&["anki_config"]);
                                        crate::views::vocab_modal::invalidate_anki_view_cache();
                                        this.trigger_library_recompute(cx);
                                    })))
                                    .child(segmented_item("set-fsrs-60", "60d", days == 60, th).on_click(cx.listener(|this, _, _, cx| {
                                        let (mut s, _) = hanstat::anki::Settings::load();
                                        s.mature_stability_days = 60;
                                        let _ = s.save();
                                        crate::sync_backend::touch_sync_settings(&["anki_config"]);
                                        crate::views::vocab_modal::invalidate_anki_view_cache();
                                        this.trigger_library_recompute(cx);
                                    })))
                                    .child(segmented_item("set-fsrs-90", "90d", days == 90, th).on_click(cx.listener(|this, _, _, cx| {
                                        let (mut s, _) = hanstat::anki::Settings::load();
                                        s.mature_stability_days = 90;
                                        let _ = s.save();
                                        crate::sync_backend::touch_sync_settings(&["anki_config"]);
                                        crate::views::vocab_modal::invalidate_anki_view_cache();
                                        this.trigger_library_recompute(cx);
                                    }))),
                            )
                        })
                        .child(
                            toggle_switch("set-anki-fsrs", anki_s.mature_by_stability, th)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    let (mut s, _) = hanstat::anki::Settings::load();
                                    s.mature_by_stability = !s.mature_by_stability;
                                    let _ = s.save();
                                    crate::sync_backend::touch_sync_settings(&["anki_config"]);
                                    crate::views::vocab_modal::invalidate_anki_view_cache();
                                    this.trigger_library_recompute(cx);
                                })),
                        ),
                    th,
                )),
        )
}

/// The language whose Anki choices are shown, for cards and for counting.
pub(super) fn anki_language_track(
    app: &YeduApp,
    lang: hanstat_reading_core::lang::Lang,
    th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> Div {
    use hanstat_reading_core::lang::Lang;
    let anki = &app.dict_engine.config.anki;
    let mut extra: Vec<Lang> = vec![lang];
    for l in Lang::ALL {
        if anki.profile(l).configured() && !extra.contains(&l) {
            extra.push(l);
        }
    }
    let vis = app.visible_languages(&extra);
    let mut track = segmented_track(th);
    for (id, label, l) in [
        ("ac-zh", "中文", Lang::Zh),
        ("ac-ko", "한국어", Lang::Ko),
        ("ac-ja", "日本語", Lang::Ja),
        ("ac-en", "English", Lang::En),
        ("ac-de", "Deutsch", Lang::De),
        ("ac-fr", "Français", Lang::Fr),
        ("ac-es", "Español", Lang::Es),
        ("ac-id", "Indonesia", Lang::Id),
    ] {
        if !vis.contains(&l) {
            continue;
        }
        track = track.child(
            segmented_item(id, label, lang == l, th).on_click(cx.listener(
                move |this, _, _, cx| {
                    if this.anki_card_lang != l {
                        this.anki_card_lang = l;
                        this.sync_anki_card_inputs(cx);
                        cx.notify();
                    }
                },
            )),
        );
    }
    track
}

/// Change the decks or fields that count for the language shown.
pub(super) fn edit_anki_source(
    app: &mut YeduApp,
    cx: &mut Context<YeduApp>,
    edit: impl FnOnce(&mut hanstat::anki::Source),
) {
    let (mut s, _) = hanstat::anki::Settings::load();
    edit(s.source_mut(app.anki_card_lang));
    let _ = s.save();
    crate::sync_backend::touch_sync_settings(&["anki_config"]);
    crate::views::vocab_modal::invalidate_anki_view_cache();
    app.trigger_library_recompute(cx);
}

pub(super) fn render_anki_decks_and_fields(
    app: &YeduApp,
    th: &YeduTheme,
    window: &Window,
    cx: &mut Context<YeduApp>,
) -> Div {
    let Some(info) = &app.anki_info else {
        return crate::components::placeholder_message(
            Icon::Flashcard,
            "No Anki collection connected",
            "Select your Anki profile or collection.anki2 under Vocabulary tracking to choose which decks and fields count as known.",
            Some(
                button(
                    "anki-decks-go-track",
                    "Open Vocabulary tracking",
                    None,
                    ButtonVariant::Primary,
                    false,
                    th,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.settings_anki_tab = AnkiSettingsTab::Tracking;
                    cx.notify();
                }))
                .into_any_element(),
            ),
            th,
        );
    };

    let (anki_s, _) = crate::views::vocab_modal::cached_anki_settings_and_profiles();
    let lang = app.anki_card_lang;
    let source = anki_s.source(lang).cloned().unwrap_or_default();
    let summary = match (
        source.decks.is_empty(),
        source.note_types.is_empty(),
    ) {
        (true, true) => format!(
            "No deck is chosen, so no Anki cards count as known {} words.",
            lang.name()
        ),
        (false, true) => {
            "The first field of every note type in these decks counts. Choose fields below to count others."
                .to_owned()
        }
        (true, false) => "No deck is chosen, so these fields count in every deck.".to_owned(),
        (false, false) => "The chosen fields count in the chosen decks.".to_owned(),
    };
    let deck_q = app.anki_deck_search.read(cx).value.trim().to_lowercase();
    let model_q = app.anki_model_search.read(cx).value.trim().to_lowercase();

    let filtered_decks: Vec<_> = info
        .decks
        .iter()
        .enumerate()
        .filter(|(_, d)| deck_q.is_empty() || d.name.to_lowercase().contains(&deck_q))
        .map(|(i, d)| (i, d.clone(), source.deck_selected(d)))
        .collect();
    let shown_decks = filtered_decks.len();

    let filtered_models: Vec<_> = info
        .note_types
        .iter()
        .enumerate()
        .filter(|(_, nt)| {
            model_q.is_empty()
                || nt.name.to_lowercase().contains(&model_q)
                || nt
                    .fields
                    .iter()
                    .any(|f| f.to_lowercase().contains(&model_q))
        })
        .map(|(ni, nt)| {
            let fields: Vec<(String, bool)> = nt
                .fields
                .iter()
                .map(|f| (f.clone(), source.field_selected(nt, f)))
                .collect();
            (ni, nt.clone(), fields)
        })
        .collect();
    let shown_models = filtered_models.len();

    let ent_decks = cx.entity();
    let th_d = *th;
    let deck_list_el: gpui::AnyElement = if shown_decks == 0 {
        div()
            .text_size(th.sz(12.0))
            .text_color(th.muted)
            .child("No decks match this filter.")
            .into_any_element()
    } else {
        let rows = std::sync::Arc::new(filtered_decks);
        let row_h = 32.0f32;
        let list_h = (shown_decks.min(8) as f32 * row_h).max(row_h);
        div()
            .w_full()
            .h(px(list_h))
            .child(
                crate::components::bind_nested_uniform_list_scroll(
                    gpui::uniform_list(
                        "set-anki-decks-list",
                        shown_decks,
                        move |range, _win, _cx| {
                            range
                                .map(|idx| {
                                    let (i, d, on) = &rows[idx];
                                    let d_clone = d.clone();
                                    let ent = ent_decks.clone();
                                    let th_r = th_d;
                                    let hover_bg = th_r.hover_fill;
                                    div()
                                        .id(("set-anki-deck", *i))
                                        .w_full()
                                        .h(px(row_h))
                                        .px(px(10.0))
                                        .rounded(px(6.0))
                                        .bg(if *on {
                                            with_alpha(
                                                th_r.mauve,
                                                if th_r.dark { 0.14 } else { 0.10 },
                                            )
                                        } else {
                                            gpui::transparent_black()
                                        })
                                        .hover(move |s| s.bg(hover_bg))
                                        .cursor(CursorStyle::PointingHand)
                                        .flex()
                                        .items_center()
                                        .gap(px(8.0))
                                        .on_click(move |_, _, cx| {
                                            let d_c = d_clone.clone();
                                            ent.update(cx, |this, cx| {
                                                edit_anki_source(this, cx, |s| {
                                                    let on = s.deck_selected(&d_c);
                                                    s.set_deck(&d_c, !on);
                                                });
                                            });
                                        })
                                        .child(
                                            div()
                                                .size(px(15.0))
                                                .rounded(px(4.0))
                                                .border_1()
                                                .border_color(if *on {
                                                    th_r.mauve
                                                } else {
                                                    th_r.surface2
                                                })
                                                .bg(if *on {
                                                    th_r.mauve
                                                } else {
                                                    gpui::transparent_black()
                                                })
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .when(*on, |c| {
                                                    c.child(icon(
                                                        Icon::Confirm,
                                                        10.0,
                                                        false,
                                                        th_r.on_accent,
                                                    ))
                                                }),
                                        )
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .text_size(th_r.sz(12.5))
                                                .font_weight(if *on {
                                                    FontWeight::MEDIUM
                                                } else {
                                                    FontWeight::NORMAL
                                                })
                                                .text_color(if *on {
                                                    th_r.text
                                                } else {
                                                    th_r.subtext1
                                                })
                                                .truncate()
                                                .child(d.name.clone()),
                                        )
                                        .into_any_element()
                                })
                                .collect()
                        },
                    ),
                    app.nested_list_scroll("set-anki-decks-list"),
                )
                .size_full(),
            )
            .into_any_element()
    };

    let ent_models = cx.entity();
    let th_m = *th;
    let model_list_el: gpui::AnyElement = if shown_models == 0 {
        div()
            .text_size(th.sz(12.0))
            .text_color(th.muted)
            .child("No note types match this filter.")
            .into_any_element()
    } else {
        let rows = std::sync::Arc::new(filtered_models);
        let row_h = 74.0f32;
        let list_h = (shown_models.min(5) as f32 * row_h).max(row_h);
        div()
            .w_full()
            .h(px(list_h))
            .child(
                crate::components::bind_nested_uniform_list_scroll(
                    gpui::uniform_list(
                        "set-anki-models-list",
                        shown_models,
                        move |range, _win, _cx| {
                            range
                                .map(|idx| {
                                    let (ni, nt, fields) = &rows[idx];
                                    let th_r = th_m;
                                    let mut f_chips = div()
                                        .id(("set-anki-nt-fields", *ni))
                                        .w_full()
                                        .flex()
                                        .items_center()
                                        .gap(px(5.0))
                                        .overflow_x_scroll()
                                        // Sideways only with a sideways wheel (or Shift), and then only this row.
                                        .on_scroll_wheel(|ev, window, cx| {
                                            let by = ev.delta.pixel_delta(window.line_height());
                                            if by.x.abs() > by.y.abs() {
                                                cx.stop_propagation();
                                            }
                                        });
                                    f_chips.style().restrict_scroll_to_axis = Some(true);
                                    for (fi, (field, on)) in fields.iter().enumerate() {
                                        let nt_clone = nt.clone();
                                        let f_clone = field.clone();
                                        let ent = ent_models.clone();
                                        f_chips =
                                            f_chips.child(
                                                button(
                                                    ("set-anki-ntf", (*ni) * 100 + fi),
                                                    field.clone(),
                                                    if *on { Some(Icon::Confirm) } else { None },
                                                    if *on {
                                                        ButtonVariant::Primary
                                                    } else {
                                                        ButtonVariant::Secondary
                                                    },
                                                    false,
                                                    &th_r,
                                                )
                                                .flex_none()
                                                .h(th_r.sz(24.0))
                                                .px(px(8.0))
                                                .text_size(th_r.sz(11.0))
                                                .on_click(move |_, _, cx| {
                                                    let nt_c = nt_clone.clone();
                                                    let f_c = f_clone.clone();
                                                    ent.update(cx, |this, cx| {
                                                        edit_anki_source(this, cx, |s| {
                                                            let on = s.field_selected(&nt_c, &f_c);
                                                            s.set_field(&nt_c, &f_c, !on);
                                                        });
                                                    });
                                                }),
                                            );
                                    }
                                    div()
                                        .w_full()
                                        .h(px(row_h))
                                        .pb(px(8.0))
                                        .child(
                                            div()
                                                .size_full()
                                                .p(px(10.0))
                                                .rounded(px(8.0))
                                                .bg(th_r.mantle)
                                                .flex()
                                                .flex_col()
                                                .justify_between()
                                                .gap(px(4.0))
                                                .child(
                                                    div()
                                                        .text_size(th_r.sz(12.5))
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .text_color(th_r.text)
                                                        .truncate()
                                                        .child(nt.name.clone()),
                                                )
                                                .child(f_chips),
                                        )
                                        .into_any_element()
                                })
                                .collect()
                        },
                    ),
                    app.nested_list_scroll("set-anki-models-list"),
                )
                .size_full(),
            )
            .into_any_element()
    };

    div()
        .flex()
        .flex_col()
        .gap(px(14.0))
        .child(
            card(th)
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
                        .child(kicker("COUNTS AS KNOWN IN", th.mauve_ink))
                        .child(anki_language_track(app, lang, th, cx)),
                )
                .child(
                    div()
                        .text_size(th.sz(12.0))
                        .text_color(th.muted)
                        .child(summary),
                ),
        )
        .child(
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
                        .gap(px(10.0))
                        .child(kicker(
                            format!("DECKS ({shown_decks} / {})", info.decks.len()),
                            th.muted,
                        ))
                        .child(div().w(th.sz(220.0)).child(text_input(
                            &app.anki_deck_search,
                            th,
                            window,
                            cx,
                        ))),
                )
                .child(deck_list_el),
        )
        .child(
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
                        .gap(px(10.0))
                        .child(kicker(
                            format!(
                                "NOTE TYPES & WORD FIELDS ({shown_models} / {})",
                                info.note_types.len()
                            ),
                            th.muted,
                        ))
                        .child(div().w(th.sz(220.0)).child(text_input(
                            &app.anki_model_search,
                            th,
                            window,
                            cx,
                        ))),
                )
                .child(model_list_el),
        )
}

pub(super) fn render_anki_card_preview_modal(
    app: &YeduApp,
    th: &YeduTheme,
    window: &Window,
    cx: &mut Context<YeduApp>,
) -> Div {
    let close_btn = icon_button("anki-prev-close", Icon::Close, false, None, th)
        .on_click(cx.listener(|this, _, window, cx| {
            this.anki_card_preview = None;
            this.close_active_modal(Some(window), cx);
        }))
        .into_any_element();

    let Some(prev) = &app.anki_card_preview else {
        return modal_frame(
            560.0,
            None,
            "Anki card preview",
            None,
            close_btn,
            div().into_any_element(),
            None,
            th,
        );
    };

    let mut fields_col = div().flex().flex_col().gap(px(10.0));
    let mut hidden_empty = 0usize;
    for (fi, (fname, ent)) in prev.fields.iter().enumerate() {
        let is_empty = ent.read(cx).value.trim().is_empty();
        if is_empty && !prev.show_empty && fi > 0 {
            hidden_empty += 1;
            continue;
        }
        let shows = ent.read(cx).value.contains("[picture]");
        let picture = prev.picture_shown.clone().filter(|_| shows);
        fields_col = fields_col.child(
            div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .text_size(th.sz(11.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(th.subtext1)
                        .child(fname.clone())
                        .when(fi == 0, |d| {
                            d.child(pill_badge("Duplicate key", th.mauve, th.mauve_ink, th.dark))
                        }),
                )
                .child(text_input(ent, th, window, cx))
                .when_some(picture, |d, picture| {
                    d.child(
                        gpui::img(picture)
                            .max_w_full()
                            .h(th.sz(180.0))
                            .object_fit(gpui::ObjectFit::Contain),
                    )
                }),
        );
    }

    let dup_badge = match prev.duplicate_status {
        None => pill_badge("Checking duplicates…", th.surface1, th.muted, th.dark),
        Some(true) => pill_badge("Duplicate exists in Anki", th.peach, th.peach_ink, th.dark),
        Some(false) => pill_badge("No duplicate found", th.green, th.green_ink, th.dark),
    };

    let body = div()
        .p(px(20.0))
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
                .child(
                    div()
                        .text_size(th.sz(12.0))
                        .text_color(th.subtext1)
                        .child(format!(
                            "Deck: {} · Note type: {}",
                            if prev.deck.is_empty() {
                                "(default)"
                            } else {
                                &prev.deck
                            },
                            if prev.model.is_empty() {
                                "(default)"
                            } else {
                                &prev.model
                            }
                        )),
                )
                .child(dup_badge),
        )
        .child(fields_col)
        .when(hidden_empty > 0 || prev.show_empty, |d| {
            d.child(
                button(
                    "anki-prev-toggle-empty",
                    if prev.show_empty {
                        "Hide empty fields".to_owned()
                    } else {
                        format!("Show {hidden_empty} empty field(s)")
                    },
                    Some(if prev.show_empty {
                        Icon::Conceal
                    } else {
                        Icon::Reveal
                    }),
                    ButtonVariant::Ghost,
                    false,
                    th,
                )
                .h(th.sz(26.0))
                .px(px(8.0))
                .text_size(th.sz(11.5))
                .on_click(cx.listener(|this, _, _, cx| {
                    if let Some(p) = this.anki_card_preview.as_mut() {
                        p.show_empty = !p.show_empty;
                        cx.notify();
                    }
                })),
            )
        })
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(
                    div()
                        .text_size(th.sz(11.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(th.subtext1)
                        .child("Tags (space-separated)"),
                )
                .child(text_input(&prev.tags_input, th, window, cx)),
        )
        .when(prev.duplicate_status == Some(true), |d| {
            d.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(px(10.0))
                    .py(px(8.0))
                    .rounded(px(8.0))
                    .bg(with_alpha(th.peach, 0.14))
                    .border_1()
                    .border_color(with_alpha(th.peach, 0.40))
                    .child(
                        div()
                            .text_size(th.sz(12.0))
                            .text_color(th.text)
                            .child("Force add even though a duplicate exists"),
                    )
                    .child(
                        toggle_switch("anki-prev-force", prev.force_add, th).on_click(cx.listener(
                            |this, _, _, cx| {
                                if let Some(p) = this.anki_card_preview.as_mut() {
                                    p.force_add = !p.force_add;
                                    cx.notify();
                                }
                            },
                        )),
                    ),
            )
        })
        .when_some(prev.error.clone(), |d, err| {
            d.child(
                div()
                    .px(px(10.0))
                    .py(px(8.0))
                    .rounded(px(8.0))
                    .bg(with_alpha(th.red, 0.14))
                    .text_size(th.sz(12.0))
                    .text_color(th.red_ink)
                    .child(err),
            )
        });

    let blocked = prev.submitting || (prev.duplicate_status == Some(true) && !prev.force_add);
    let footer = div()
        .flex()
        .flex_wrap()
        .items_center()
        .justify_end()
        .gap(px(8.0))
        .child(
            button(
                "anki-prev-cancel",
                "Cancel",
                None,
                ButtonVariant::Secondary,
                prev.submitting,
                th,
            )
            .on_click(cx.listener(|this, _, window, cx| {
                this.anki_card_preview = None;
                this.close_active_modal(Some(window), cx);
            })),
        )
        .child(
            button(
                "anki-prev-add",
                if prev.submitting {
                    "Adding…"
                } else if prev.duplicate_status == Some(true) && prev.force_add {
                    "Force add card"
                } else {
                    "Add card"
                },
                Some(Icon::AddCard),
                ButtonVariant::Primary,
                blocked,
                th,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.submit_anki_card_preview(cx);
            })),
        );

    modal_frame(
        600.0,
        None,
        format!(
            "Anki card preview — {}",
            if prev.headword.is_empty() {
                &prev.book_word
            } else {
                &prev.headword
            }
        ),
        None,
        close_btn,
        crate::views::vocab_modal::minding(body, cx).into_any_element(),
        Some(footer.into_any_element()),
        th,
    )
}

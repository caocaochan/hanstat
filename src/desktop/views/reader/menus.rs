//! The context menu, notes, deleting and translations.

use super::*;

pub(super) fn sentence_and_context_at(
    paragraph: &str,
    byte_idx: Option<usize>,
) -> (String, Option<String>) {
    let fallback = paragraph.trim_matches('　').trim().to_owned();
    let sents = crate::tts_engine::split_sentences(paragraph);
    if sents.is_empty() {
        return (fallback, None);
    }
    let Some(b) = byte_idx else {
        return (fallback, None);
    };
    let idx = sents
        .iter()
        .position(|(r, _)| r.start <= b && b < r.end)
        .or_else(|| sents.iter().rposition(|(r, _)| r.start <= b))
        .unwrap_or(0);
    let target = sents[idx].1.trim_matches('　').trim().to_owned();
    let target = if target.is_empty() { fallback } else { target };
    let context = if idx > 0 {
        let from = idx.saturating_sub(2);
        let joined: String = sents[from..idx]
            .iter()
            .map(|(_, s)| s.trim_matches('　').trim())
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        (!joined.is_empty()).then_some(joined)
    } else {
        None
    };
    (target, context)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_reader_context_menu(
    menu: &ReaderContextMenu,
    open: &crate::store::OpenBook,
    ch_idx: usize,
    viewport: gpui::Size<Pixels>,
    own_cards: bool,
    rth: &ReaderTheme,
    app_th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> Stateful<Div> {
    let make_card = if own_cards {
        "Make a card"
    } else {
        "Create Anki card"
    };
    let mw = (224.0_f32 * app_th.ui_scale).round();
    let mh = ((if menu.saved_item_id.is_some() {
        228.0_f32
    } else {
        196.0_f32
    }) * app_th.ui_scale)
        .round();
    let min_top = (50.0_f32 * app_th.ui_scale).round();
    let vp_w = f32::from(viewport.width).max(mw + 24.0);
    let vp_h = f32::from(viewport.height).max(mh + 24.0);
    let left = f32::from(menu.position.x).clamp(12.0, (vp_w - mw - 12.0).max(12.0));
    let top = f32::from(menu.position.y).clamp(min_top, (vp_h - mh - 12.0).max(min_top));

    let text_copy = menu.text.clone();
    let text_tr = menu.text.clone();
    let ctx_tr = menu.context.clone();
    let anchor_tr = menu.position;
    let text_ps = menu.text.clone();
    let text_qt = menu.text.clone();
    let text_anki = menu.text.clone();
    let ctx_anki = menu.context.clone();
    let para_idx = menu.para_idx;
    let card_chapter = if menu.in_note { NOTE_CHAPTER } else { ch_idx };
    let book_lang = open.lang;
    let book_id = open.id.clone();
    let book_title = open.title.clone();
    let ch_label = open
        .chapters
        .get(ch_idx)
        .map(|c| c.label.clone())
        .unwrap_or_default();

    let row = |id: &'static str, lbl: &'static str, ic: Icon| {
        div()
            .id(id)
            .w_full()
            .px(px(10.0))
            .py(px(7.0))
            .rounded(px(7.0))
            .flex()
            .items_center()
            .gap(px(8.0))
            .cursor(CursorStyle::PointingHand)
            .hover(|s| s.bg(with_alpha(rth.accent(), 0.14)))
            .text_size(gpui::rems(12.5 / 16.0))
            .text_color(rth.text())
            .child(icon(ic, 14.0, false, rth.subtle()))
            .child(lbl)
    };

    div()
        .id("reader-ctx-menu")
        .occlude()
        .absolute()
        .top(px(top))
        .left(px(left))
        .w(px(mw))
        .p(px(6.0))
        .rounded(px(10.0))
        .bg(rth.bar())
        .border_1()
        .border_color(rth.border())
        .shadow(app_th.popover_shadow())
        .font_family(SharedString::from(FONT_UI))
        .flex()
        .flex_col()
        .gap(px(2.0))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
        .child(
            row("rctx-copy", "Copy text", Icon::Copy).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.reader_context_menu = None;
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(text_copy.clone()));
                    this.push_toast("Copied text to clipboard", cx);
                },
            )),
        )
        .when(!menu.in_note, |d| {
            d.child(
                row("rctx-tts", "Read aloud from here", Icon::ReadAloud).on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.reader_context_menu = None;
                        this.start_reader_tts_from_para(para_idx, cx);
                    },
                )),
            )
        })
        .child(
            row("rctx-tr", "Translate passage", Icon::Translate).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.reader_context_menu = None;
                    this.translate_reader_sentence(
                        text_tr.clone(),
                        ctx_tr.clone(),
                        book_lang,
                        Some(anchor_tr),
                        cx,
                    );
                },
            )),
        )
        .when(menu.saved_item_id.is_none() && !menu.in_note, |d| {
            d.child(
                row("rctx-ps", "Save passage", Icon::SavePassage).on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.reader_context_menu = None;
                        let (start_off, end_off) = this
                            .store
                            .open_book
                            .as_ref()
                            .and_then(|b| b.chapters.get(ch_idx))
                            .map(|ch| {
                                let para = ch.paragraphs.get(para_idx);
                                let byte = para.and_then(|p| p.find(text_ps.as_str()));
                                let start = ch.utf16_for_para_byte(para_idx, byte.unwrap_or(0));
                                (start, start + text_ps.encode_utf16().count() as u32)
                            })
                            .unwrap_or((0, 0));
                        this.bookmarks.add_passage_with_offsets(
                            &book_id,
                            ch_idx,
                            start_off,
                            end_off,
                            ch_label.clone(),
                            text_ps.clone(),
                        );
                        this.push_toast("Saved passage to Contents → Passages", cx);
                    },
                )),
            )
        })
        .when_some(menu.saved_item_id.clone(), |d, saved_id| {
            let edit_book = open.id.clone();
            let edit_id = saved_id.clone();
            let del_book = open.id.clone();
            let del_id = saved_id;
            d.child(
                row("rctx-edit-note", "Edit note", Icon::Notes).on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.reader_context_menu = None;
                        this.open_saved_item_note_editor(
                            edit_book.clone(),
                            edit_id.clone(),
                            false,
                            cx,
                        );
                    },
                )),
            )
            .child(
                row("rctx-del-ps", "Delete saved passage", Icon::Delete).on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.reader_context_menu = None;
                        this.request_delete_saved_item(del_book.clone(), del_id.clone(), false, cx);
                    },
                )),
            )
        })
        .child(
            row("rctx-anki", make_card, Icon::AddCard).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.reader_context_menu = None;
                    this.create_anki_card_from_text(
                        text_anki.clone(),
                        ctx_anki.clone(),
                        String::new(),
                        Some(card_chapter),
                        Some(para_idx),
                        cx,
                    );
                },
            )),
        )
        .child(
            row("rctx-qt", "Export Quote Card…", Icon::Export).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.reader_context_menu = None;
                    let cl = this
                        .store
                        .open_book
                        .as_ref()
                        .and_then(|b| b.chapters.get(ch_idx))
                        .map(|c| c.label.clone())
                        .unwrap_or_default();
                    this.open_quote_modal(text_qt.clone(), book_title.clone(), cl, cx);
                },
            )),
        )
}

pub(super) fn render_note_editor_modal(
    app: &YeduApp,
    ed: &crate::app::ReaderNoteEditor,
    rth: &ReaderTheme,
    app_th: &YeduTheme,
    window: &Window,
    cx: &mut Context<YeduApp>,
) -> impl IntoElement {
    let input_el = app.reader_note_input.update(cx, |inp, cx| {
        inp.render_with_theme(app_th, window, cx).into_any_element()
    });
    let del_book = ed.book_id.clone();
    let del_item = ed.item_id.clone();
    let del_is_bm = ed.is_bookmark;
    let raw_panel = div()
        .w(app_th.sz(480.0))
        .max_w_full()
        .max_h_full()
        .rounded(px(12.0))
        .bg(rth.bar())
        .border_1()
        .border_color(rth.border())
        .shadow(app_th.popover_shadow())
        .overflow_hidden()
        .flex()
        .flex_col()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(
            div()
                .flex_none()
                .px(px(18.0))
                .pt(px(16.0))
                .pb(px(10.0))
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
                                .text_size(gpui::rems(14.0 / 16.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rth.text())
                                .truncate()
                                .child(if ed.is_bookmark {
                                    "Bookmark Private Note"
                                } else {
                                    "Passage Private Note"
                                }),
                        )
                        .when(!ed.chapter_label.is_empty(), |d| {
                            d.child(
                                div()
                                    .text_size(gpui::rems(11.0 / 16.0))
                                    .text_color(rth.muted())
                                    .truncate()
                                    .child(ed.chapter_label.clone()),
                            )
                        }),
                )
                .child(
                    div()
                        .id("note-ed-close")
                        .flex_none()
                        .cursor(CursorStyle::PointingHand)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.reader_note_editor = None;
                            this.reset_modal_pos(crate::app::ResizableModal::ReaderNoteEditor);
                            cx.notify();
                        }))
                        .child(icon(Icon::Close, 14.0, false, rth.muted())),
                ),
        )
        .child(
            div()
                .id("note-ed-body-scroll")
                .w_full()
                .flex_auto()
                .min_h_0()
                .overflow_y_scroll()
                .px(px(18.0))
                .py(px(6.0))
                .flex()
                .flex_col()
                .gap(px(12.0))
                .child(
                    div()
                        .p(px(10.0))
                        .rounded(px(8.0))
                        .bg(with_alpha(rth.page(), 0.65))
                        .border_1()
                        .border_color(rth.border())
                        .text_size(gpui::rems(12.0 / 16.0))
                        .line_height(gpui::rems(17.5 / 16.0))
                        .text_color(rth.subtle())
                        .child(ed.excerpt.clone()),
                )
                .child(input_el),
        )
        .child(
            div()
                .flex_none()
                .px(px(18.0))
                .py(px(14.0))
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    button(
                        "note-ed-delete",
                        if del_is_bm {
                            "Delete bookmark"
                        } else {
                            "Delete passage"
                        },
                        Some(Icon::Delete),
                        ButtonVariant::Danger,
                        false,
                        app_th,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.request_delete_saved_item(
                            del_book.clone(),
                            del_item.clone(),
                            del_is_bm,
                            cx,
                        );
                    })),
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
                                "note-ed-cancel",
                                "Cancel",
                                None,
                                ButtonVariant::Ghost,
                                false,
                                app_th,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.reader_note_editor = None;
                                this.reset_modal_pos(crate::app::ResizableModal::ReaderNoteEditor);
                                cx.notify();
                            })),
                        )
                        .child(
                            button(
                                "note-ed-save",
                                "Save note",
                                None,
                                ButtonVariant::Primary,
                                false,
                                app_th,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.save_saved_item_note(cx);
                            })),
                        ),
                ),
        );
    let (panel, anchored_pos) = crate::views::modals::apply_modal_resize(
        raw_panel,
        crate::app::ResizableModal::ReaderNoteEditor,
        app,
        window,
        app_th,
        cx,
    );
    crate::views::modals::bind_modal_resize_scrim(
        div()
            .id("reader-note-editor-backdrop")
            .occlude()
            .absolute()
            .inset_0()
            .p(px(24.0))
            .bg(app_th.scrim)
            .flex()
            .items_center()
            .justify_center(),
        app,
        cx,
    )
    .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
    .on_mouse_down(
        MouseButton::Left,
        cx.listener(|this, _, _, _| {
            this.modal_scrim_down = this.modal_resize_drag.is_none();
        }),
    )
    .on_click(cx.listener(|this, _, _, cx| {
        if std::mem::take(&mut this.modal_scrim_down) {
            this.reader_note_editor = None;
            this.reset_modal_pos(crate::app::ResizableModal::ReaderNoteEditor);
            cx.notify();
        }
    }))
    .child(panel.when_some(anchored_pos, |d, [x, y]| {
        d.absolute().left(app_th.sz(x)).top(app_th.sz(y))
    }))
}

pub(super) fn render_delete_confirm_modal(
    app: &YeduApp,
    del: &crate::app::ReaderDeleteConfirm,
    rth: &ReaderTheme,
    app_th: &YeduTheme,
    window: &Window,
    cx: &mut Context<YeduApp>,
) -> impl IntoElement {
    let has_note = !del.note.trim().is_empty();
    let title = if del.is_bookmark {
        "Delete bookmark?"
    } else {
        "Delete saved passage?"
    };
    let subtitle = match (del.is_bookmark, has_note) {
        (true, true) => {
            "This bookmark has a private note attached. You can clear only the note, or delete the bookmark and its note."
        }
        (false, true) => "The attached note will be deleted too.",
        (_, false) => "",
    };
    let raw_panel = div()
        .w(app_th.sz(440.0))
        .max_w_full()
        .max_h_full()
        .rounded(px(12.0))
        .bg(rth.bar())
        .border_1()
        .border_color(rth.border())
        .shadow(app_th.popover_shadow())
        .overflow_hidden()
        .flex()
        .flex_col()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(
            div()
                .flex_none()
                .px(px(18.0))
                .pt(px(16.0))
                .pb(px(8.0))
                .text_size(gpui::rems(14.0 / 16.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rth.text())
                .child(title),
        )
        .child(
            div()
                .id("del-conf-body-scroll")
                .w_full()
                .flex_auto()
                .min_h_0()
                .overflow_y_scroll()
                .px(px(18.0))
                .py(px(6.0))
                .flex()
                .flex_col()
                .gap(px(10.0))
                .when(!subtitle.is_empty(), |d| {
                    d.child(
                        div()
                            .text_size(gpui::rems(12.0 / 16.0))
                            .text_color(rth.subtle())
                            .child(subtitle),
                    )
                })
                .when(!del.excerpt.trim().is_empty(), |d| {
                    d.child(
                        div()
                            .p(px(8.0))
                            .rounded(px(7.0))
                            .bg(with_alpha(rth.page(), 0.55))
                            .text_size(gpui::rems(11.5 / 16.0))
                            .text_color(rth.subtle())
                            .line_clamp(3)
                            .child(del.excerpt.clone()),
                    )
                })
                .when(has_note, |d| {
                    d.child(
                        div()
                            .p(px(9.0))
                            .rounded(px(7.0))
                            .bg(with_alpha(rth.accent(), 0.10))
                            .text_size(gpui::rems(12.0 / 16.0))
                            .text_color(rth.text())
                            .child(del.note.clone()),
                    )
                }),
        )
        .child(
            div()
                .flex_none()
                .px(px(18.0))
                .py(px(14.0))
                .flex()
                .flex_wrap()
                .items_center()
                .justify_end()
                .gap(px(8.0))
                .child(
                    button(
                        "del-conf-cancel",
                        "Cancel",
                        None,
                        ButtonVariant::Ghost,
                        false,
                        app_th,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.reader_delete_confirm = None;
                        this.reset_modal_pos(crate::app::ResizableModal::ReaderDeleteConfirm);
                        cx.notify();
                    })),
                )
                .when(del.is_bookmark && has_note, |row| {
                    row.child(
                        button(
                            "del-conf-clear-note",
                            "Clear note only",
                            None,
                            ButtonVariant::Secondary,
                            false,
                            app_th,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.clear_note_from_delete_confirm(cx);
                        })),
                    )
                })
                .child(
                    button(
                        "del-conf-ok",
                        if del.is_bookmark {
                            "Delete bookmark"
                        } else {
                            "Delete passage"
                        },
                        Some(Icon::Delete),
                        ButtonVariant::Danger,
                        false,
                        app_th,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.confirm_delete_saved_item(cx);
                    })),
                ),
        );
    let (panel, anchored_pos) = crate::views::modals::apply_modal_resize(
        raw_panel,
        crate::app::ResizableModal::ReaderDeleteConfirm,
        app,
        window,
        app_th,
        cx,
    );
    crate::views::modals::bind_modal_resize_scrim(
        div()
            .id("reader-del-confirm-backdrop")
            .occlude()
            .absolute()
            .inset_0()
            .p(px(24.0))
            .bg(app_th.scrim)
            .flex()
            .items_center()
            .justify_center(),
        app,
        cx,
    )
    .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
    .on_mouse_down(
        MouseButton::Left,
        cx.listener(|this, _, _, _| {
            this.modal_scrim_down = this.modal_resize_drag.is_none();
        }),
    )
    .on_click(cx.listener(|this, _, _, cx| {
        if std::mem::take(&mut this.modal_scrim_down) {
            this.reader_delete_confirm = None;
            this.reset_modal_pos(crate::app::ResizableModal::ReaderDeleteConfirm);
            cx.notify();
        }
    }))
    .child(panel.when_some(anchored_pos, |d, [x, y]| {
        d.absolute().left(app_th.sz(x)).top(app_th.sz(y))
    }))
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_translation_card(
    app: &YeduApp,
    tr: &ReaderTranslation,
    open: &crate::store::OpenBook,
    viewport: gpui::Size<Pixels>,
    rth: &ReaderTheme,
    app_th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> impl IntoElement {
    let vp_w = f32::from(viewport.width).max(360.0);
    let vp_h = f32::from(viewport.height).max(280.0);
    let margin = 16.0_f32;
    let card_w = (430.0_f32 * app_th.ui_scale).min((vp_w - margin * 2.0).max(280.0));
    let max_h = (300.0_f32 * app_th.ui_scale).min((vp_h - 110.0).max(160.0));

    let min_top = (54.0_f32 * app_th.ui_scale).round();
    let (left, top) = if let Some(anchor) = tr.anchor {
        let ax = f32::from(anchor.x);
        let ay = f32::from(anchor.y);
        let l = (ax - card_w * 0.35).clamp(margin, (vp_w - card_w - margin).max(margin));
        let space_below = vp_h - ay - 46.0 * app_th.ui_scale;
        let t = if space_below >= 180.0 {
            (ay + 14.0).min((vp_h - 170.0).max(min_top))
        } else {
            (ay - max_h.min(220.0) - 14.0).max(min_top)
        };
        (l, t)
    } else {
        (
            ((vp_w - card_w) * 0.5).max(margin),
            (vp_h - max_h.min(230.0) - 52.0 * app_th.ui_scale).max(min_top),
        )
    };

    let pop_fs = app
        .dict_engine
        .config
        .font_size
        .unwrap_or(13.5)
        .clamp(11.0, 22.0);
    let body_lh = (pop_fs * 1.50).round();

    let (badge_bg, badge_fg) = if tr.is_error {
        (app_th.red, app_th.red_ink)
    } else if tr.needs_download.is_some() {
        (app_th.peach, app_th.peach_ink)
    } else {
        (app_th.teal, app_th.teal_ink)
    };
    let badge_lbl = if tr.loading && !tr.translated.is_empty() {
        format!("{} · Translating…", tr.status)
    } else {
        tr.status.clone()
    };

    let can_copy = !tr.translated.trim().is_empty() && !tr.is_error && tr.needs_download.is_none();
    let copy_text = tr.translated.clone();

    let mut header_actions = div().flex().items_center().gap(px(4.0));
    if can_copy {
        header_actions = header_actions.child(
            div()
                .id("tr-copy-btn")
                .w(app_th.sz(26.0))
                .h(app_th.sz(26.0))
                .rounded(px(6.0))
                .bg(with_alpha(rth.muted(), 0.14))
                .flex()
                .items_center()
                .justify_center()
                .cursor(CursorStyle::PointingHand)
                .hover(|s| s.bg(with_alpha(rth.muted(), 0.24)))
                .tooltip(tip("Copy translation", rth.dark))
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(copy_text.clone()));
                    this.push_toast("Copied translation to clipboard", cx);
                }))
                .child(icon(Icon::Copy, 13.0, false, rth.subtle())),
        );
    }
    header_actions = header_actions.child(
        div()
            .id("tr-close-btn")
            .w(app_th.sz(26.0))
            .h(app_th.sz(26.0))
            .rounded(px(6.0))
            .flex()
            .items_center()
            .justify_center()
            .cursor(CursorStyle::PointingHand)
            .hover(|s| s.bg(with_alpha(rth.muted(), 0.20)))
            .tooltip(tip("Close translation (Esc)", rth.dark))
            .on_click(cx.listener(|this, _, _, cx| {
                this.dismiss_reader_translation();
                cx.notify();
            }))
            .child(icon(Icon::Close, 13.0, false, rth.subtle())),
    );

    let mut content = div()
        .id("tr-card-scroll")
        .w_full()
        .min_w_0()
        .max_h(px((max_h - 56.0).max(96.0)))
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(
            div()
                .w_full()
                .pl(px(9.0))
                .border_l_2()
                .border_color(with_alpha(rth.accent(), 0.55))
                .text_size(px((pop_fs - 1.0).max(11.0)))
                .line_height(px((pop_fs * 1.42).round()))
                .text_color(rth.subtle())
                .child(tr.source.clone()),
        );

    if let Some(dl_bytes) = tr.needs_download {
        let mb = (dl_bytes as f64 / (1024.0 * 1024.0)).round() as u64;
        content = content
            .child(
                div()
                    .text_size(px(pop_fs))
                    .line_height(px(body_lh))
                    .text_color(rth.text())
                    .child(format!(
                        "Local translation model isn't downloaded yet (~{mb} MB). Download once for offline, private sentence translations."
                    )),
            )
            .child(
                div().flex().items_center().gap(px(8.0)).child(
                    button(
                        "tr-download-now",
                        "Download & Translate",
                        Some(Icon::Download),
                        ButtonVariant::Primary,
                        false,
                        app_th,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.download_and_translate_reader(cx);
                    })),
                ),
            );
    } else {
        let display_text = if tr.translated.is_empty() && tr.loading {
            "Loading local translation model…".to_owned()
        } else {
            tr.translated.clone()
        };
        content = content.child(
            div()
                .w_full()
                .text_size(px(pop_fs))
                .line_height(px(body_lh))
                .text_color(if tr.is_error {
                    app_th.red_ink
                } else if tr.translated.is_empty() && tr.loading {
                    rth.muted()
                } else {
                    rth.text()
                })
                .child(display_text),
        );
    }

    div()
        .id("reader-translation-card")
        .occlude()
        .absolute()
        .top(px(top))
        .left(px(left))
        .w(px(card_w))
        .max_h(px(max_h))
        .p(px(14.0))
        .rounded(px(12.0))
        .bg(rth.bar())
        .border_1()
        .border_color(rth.border())
        .shadow(app_th.popover_shadow())
        .font_family(SharedString::from(FONT_UI))
        .map(|mut el| {
            el.style().text.get_or_insert_default().font_fallbacks =
                Some(crate::icons::cjk_fallbacks(open.lang));
            el
        })
        .flex()
        .flex_col()
        .gap(px(10.0))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
        .child(
            div()
                .w_full()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    div()
                        .min_w_0()
                        .overflow_hidden()
                        .child(pill_badge(badge_lbl, badge_bg, badge_fg, rth.dark)),
                )
                .child(header_actions.flex_none()),
        )
        .child(content)
}

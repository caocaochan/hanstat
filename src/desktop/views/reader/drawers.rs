//! Contents, search and the visual novel backlog.

use super::*;

pub(super) fn chapter_audio_badge(
    index: usize,
    audio: &crate::tts_engine::chapters::ChapterAudio,
    color: Hsla,
    dark: bool,
) -> impl IntoElement {
    div()
        .id(("chapter-audio", index))
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap(px(4.0))
        .text_size(gpui::rems(11.0 / 16.0))
        .text_color(color)
        .tooltip(tip(audio.detail.clone(), dark))
        .child(icon(Icon::Sound, 13.0, true, color))
        .child(
            div()
                .max_w(gpui::rems(6.5))
                .truncate()
                .child(audio.label.clone()),
        )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_contents_drawer(
    app: &YeduApp,
    open: &crate::store::OpenBook,
    active_ch: usize,
    rth: &ReaderTheme,
    app_th: &YeduTheme,
    reduce: bool,
    window: &Window,
    cx: &mut Context<YeduApp>,
) -> impl IntoElement {
    let tab = app.reader_contents_tab;
    let book_id = open.id.clone();
    let saved_filter_q = app
        .reader_saved_search_input
        .read(cx)
        .value
        .trim()
        .to_lowercase();
    let saved_search_el = if tab != ContentsTab::Chapters {
        Some(app.reader_saved_search_input.update(cx, |inp, cx| {
            inp.render_with_theme(app_th, window, cx).into_any_element()
        }))
    } else {
        None
    };

    let list: AnyElement = if tab == ContentsTab::Chapters {
        // Virtualized TOC: renders only visible rows even for 3,000-chapter web novels.
        let toc_arc = Arc::clone(&open.toc);
        let audio = app.chapter_audio.clone();
        let dark = app_th.dark;
        let chapters_arc = Arc::clone(&open.chapters);
        let toc_len = toc_arc.len();
        let active_toc_idx = open.active_toc_index(active_ch);
        let ent = cx.entity().clone();
        let accent = rth.accent();
        let text_col = rth.text();
        let muted_col = rth.muted();
        let bar_col = rth.bar();
        let hover_col = with_alpha(rth.muted(), 0.14);
        let cjk_ui_font = (open.lang.is_zh())
            .then(|| app.chinese_ui_font_family())
            .flatten();
        gpui::uniform_list("reader-toc-chapters", toc_len, move |range, _win, _cx| {
            let mut rows = Vec::with_capacity(range.len());
            for i in range {
                let toc_item = &toc_arc[i];
                let target_ch = toc_item.spine;
                let ch_chars = chapters_arc
                    .get(target_ch)
                    .map(|c| c.char_count)
                    .unwrap_or(0);
                let selected = active_toc_idx == Some(i);
                let bg = if selected {
                    with_alpha(accent, 0.16)
                } else {
                    with_alpha(bar_col, 0.0)
                };
                let indent = (toc_item.depth.min(4) as f32) * 14.0;
                let ent_click = ent.clone();
                let font_row = cjk_ui_font.clone();
                let toc_frag = toc_item.fragment.clone();
                rows.push(
                    div().w_full().px(px(10.0)).py(px(2.0)).child(
                        div()
                            .id(("toc-row", i))
                            .w_full()
                            .pl(px(10.0 + indent))
                            .pr(px(10.0))
                            .py(px(8.0))
                            .rounded(px(7.0))
                            .bg(bg)
                            .cursor(CursorStyle::PointingHand)
                            .hover(move |s| s.bg(hover_col))
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .on_click(move |_, _, cx| {
                                let frag = toc_frag.clone();
                                ent_click.update(cx, |this, cx| {
                                    this.jump_to_toc_item(target_ch, frag.as_deref(), cx);
                                    this.reader_contents_open = false;
                                    cx.notify();
                                });
                            })
                            .child(
                                div()
                                    .when_some(font_row, |d, f| d.font_family(f))
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(gpui::rems(13.0 / 16.0))
                                    .line_height(gpui::rems(19.0 / 16.0))
                                    .font_weight(if selected {
                                        FontWeight::SEMIBOLD
                                    } else {
                                        FontWeight::NORMAL
                                    })
                                    .text_color(if selected { accent } else { text_col })
                                    .truncate()
                                    .child(toc_item.label.clone()),
                            )
                            .when_some(audio.get(target_ch).and_then(Option::as_ref), |d, a| {
                                d.child(chapter_audio_badge(i, a, accent, dark))
                            })
                            .when(ch_chars > 0, |d| {
                                d.child(
                                    div()
                                        .flex_shrink_0()
                                        .text_size(gpui::rems(11.0 / 16.0))
                                        .text_color(muted_col)
                                        .child(fmt_int(ch_chars as u64)),
                                )
                            }),
                    ),
                );
            }
            rows
        })
        .track_scroll(app.nested_list_scroll("reader-toc"))
        .flex_1()
        .min_h_0()
        .w_full()
        .py(px(8.0))
        .into_any_element()
    } else {
        let mut list_inner = div().w_full().p(px(10.0)).flex().flex_col().gap(px(6.0));
        if let Some(search_el) = saved_search_el {
            list_inner = list_inner.child(div().w_full().pb(px(4.0)).child(search_el));
        }
        let matches_filter = |label: &str, excerpt: &str, note: &str| -> bool {
            saved_filter_q.is_empty()
                || label.to_lowercase().contains(&saved_filter_q)
                || excerpt.to_lowercase().contains(&saved_filter_q)
                || note.to_lowercase().contains(&saved_filter_q)
        };
        match tab {
            ContentsTab::Chapters => unreachable!(),
            ContentsTab::Bookmarks => {
                let items = app
                    .bookmarks
                    .bookmarks
                    .get(&open.id)
                    .cloned()
                    .unwrap_or_default();
                let filtered: Vec<_> = items
                    .into_iter()
                    .filter(|bm| {
                        let lbl = open
                            .chapters
                            .get(bm.chapter)
                            .map(|c| c.label.as_str())
                            .unwrap_or(&bm.chapter_label);
                        matches_filter(lbl, &bm.excerpt, &bm.note)
                    })
                    .collect();
                if filtered.is_empty() {
                    list_inner = list_inner.child(
                        div()
                            .flex_none()
                            .p(px(16.0))
                            .text_size(gpui::rems(12.5 / 16.0))
                            .text_color(rth.muted())
                            .child(if saved_filter_q.is_empty() {
                                "No bookmarks yet. Click the bookmark icon in the reader toolbar to save your place."
                            } else {
                                "No bookmarks match that filter."
                            }),
                    );
                } else {
                    for (i, bm) in filtered.iter().enumerate() {
                        let target = bm.chapter;
                        let bm_start = bm.start;
                        let bm_book_del = open.id.clone();
                        let bm_id_del = bm.id.clone();
                        let bm_book_note = open.id.clone();
                        let bm_id_note = bm.id.clone();
                        let bm_excerpt_anki = bm.excerpt.clone();
                        let bm_note_anki = bm.note.clone();
                        let bm_label = open
                            .chapters
                            .get(target)
                            .map(|c| c.label.clone())
                            .unwrap_or_else(|| bm.chapter_label.clone());
                        let has_note = !bm.note.trim().is_empty();
                        let act_hover = with_alpha(rth.muted(), 0.22);
                        list_inner = list_inner.child(
                            div()
                                .id(("bm-row", i))
                                .flex_none()
                                .w_full()
                                .p(px(10.0))
                                .rounded(px(8.0))
                                .bg(with_alpha(rth.page(), 0.55))
                                .border_1()
                                .border_color(rth.border())
                                .cursor(CursorStyle::PointingHand)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.jump_to_saved_item(target, bm_start, true, cx);
                                    this.reader_contents_open = false;
                                    cx.notify();
                                }))
                                .flex()
                                .flex_col()
                                .gap(px(4.0))
                                .child(
                                    div()
                                        .w_full()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap(px(4.0))
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .text_size(gpui::rems(12.5 / 16.0))
                                                .line_height(gpui::rems(18.0 / 16.0))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(rth.accent())
                                                .truncate()
                                                .child(bm_label),
                                        )
                                        .child(
                                            div()
                                                .id(("bm-note", i))
                                                .flex_none()
                                                .w(px(22.0))
                                                .h(px(22.0))
                                                .rounded(px(5.0))
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .cursor(CursorStyle::PointingHand)
                                                .hover(move |s| s.bg(act_hover))
                                                .tooltip(tip(
                                                    if has_note {
                                                        "Edit private note"
                                                    } else {
                                                        "Add private note"
                                                    },
                                                    app_th.dark,
                                                ))
                                                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                                    cx.stop_propagation();
                                                })
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.open_saved_item_note_editor(
                                                        bm_book_note.clone(),
                                                        bm_id_note.clone(),
                                                        true,
                                                        cx,
                                                    );
                                                }))
                                                .child(icon(
                                                    Icon::Notes,
                                                    12.0,
                                                    has_note,
                                                    if has_note {
                                                        rth.accent()
                                                    } else {
                                                        rth.muted()
                                                    },
                                                )),
                                        )
                                        .child(
                                            div()
                                                .id(("bm-anki", i))
                                                .flex_none()
                                                .w(px(22.0))
                                                .h(px(22.0))
                                                .rounded(px(5.0))
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .cursor(CursorStyle::PointingHand)
                                                .hover(move |s| s.bg(act_hover))
                                                .tooltip(tip(
                                                    if app.store.settings.review {
                                                        "Make a card"
                                                    } else {
                                                        "Create Anki card"
                                                    },
                                                    app_th.dark,
                                                ))
                                                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                                    cx.stop_propagation();
                                                })
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.create_anki_card_from_text(
                                                        bm_excerpt_anki.clone(),
                                                        None,
                                                        bm_note_anki.clone(),
                                                        Some(target),
                                                        None,
                                                        cx,
                                                    );
                                                }))
                                                .child(icon(
                                                    Icon::AddCard,
                                                    12.0,
                                                    false,
                                                    rth.muted(),
                                                )),
                                        )
                                        .child(
                                            div()
                                                .id(("bm-del", i))
                                                .flex_none()
                                                .w(px(22.0))
                                                .h(px(22.0))
                                                .rounded(px(5.0))
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .cursor(CursorStyle::PointingHand)
                                                .hover(move |s| s.bg(act_hover))
                                                .tooltip(tip("Delete bookmark", app_th.dark))
                                                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                                    cx.stop_propagation();
                                                })
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.request_delete_saved_item(
                                                        bm_book_del.clone(),
                                                        bm_id_del.clone(),
                                                        true,
                                                        cx,
                                                    );
                                                }))
                                                .child(icon(
                                                    Icon::Delete,
                                                    12.5,
                                                    false,
                                                    rth.muted(),
                                                )),
                                        ),
                                )
                                .child(
                                    div()
                                        .w_full()
                                        .text_size(gpui::rems(12.0 / 16.0))
                                        .line_height(gpui::rems(17.0 / 16.0))
                                        .text_color(rth.subtle())
                                        .truncate()
                                        .child(bm.excerpt.clone()),
                                )
                                .when(has_note, |d| {
                                    d.child(
                                        div()
                                            .w_full()
                                            .px(px(7.0))
                                            .py(px(4.0))
                                            .rounded(px(5.0))
                                            .bg(with_alpha(rth.accent(), 0.10))
                                            .text_size(gpui::rems(11.5 / 16.0))
                                            .line_height(gpui::rems(1.0))
                                            .text_color(rth.text())
                                            .child(bm.note.clone()),
                                    )
                                }),
                        );
                    }
                }
            }
            ContentsTab::Passages => {
                let items = app
                    .bookmarks
                    .passages
                    .get(&open.id)
                    .cloned()
                    .unwrap_or_default();
                let filtered: Vec<_> = items
                    .into_iter()
                    .filter(|ps| {
                        let lbl = open
                            .chapters
                            .get(ps.chapter)
                            .map(|c| c.label.as_str())
                            .unwrap_or(&ps.chapter_label);
                        matches_filter(lbl, &ps.excerpt, &ps.note)
                    })
                    .collect();
                if filtered.is_empty() {
                    list_inner = list_inner.child(
                        div()
                            .flex_none()
                            .p(px(16.0))
                            .text_size(gpui::rems(12.5 / 16.0))
                            .text_color(rth.muted())
                            .child(if saved_filter_q.is_empty() {
                                "No saved passages yet. Right-click a passage in the Reader and choose Save passage."
                            } else {
                                "No passages match that filter."
                            }),
                    );
                } else {
                    for (i, ps) in filtered.iter().enumerate() {
                        let target = ps.chapter;
                        let ps_start = ps.start;
                        let ps_label = open
                            .chapters
                            .get(target)
                            .map(|c| c.label.clone())
                            .unwrap_or_else(|| ps.chapter_label.clone());
                        let bid_del = book_id.clone();
                        let pid_del = ps.id.clone();
                        let bid_note = book_id.clone();
                        let pid_note = ps.id.clone();
                        let ps_excerpt_anki = ps.excerpt.clone();
                        let ps_note_anki = ps.note.clone();
                        let has_note = !ps.note.trim().is_empty();
                        let act_hover = with_alpha(rth.muted(), 0.22);
                        list_inner = list_inner.child(
                            div()
                                .id(("ps-row", i))
                                .flex_none()
                                .w_full()
                                .p(px(10.0))
                                .rounded(px(8.0))
                                .bg(with_alpha(rth.page(), 0.55))
                                .border_1()
                                .border_color(rth.border())
                                .flex()
                                .flex_col()
                                .gap(px(5.0))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap(px(4.0))
                                        .child(
                                            div()
                                                .id(("ps-jump", i))
                                                .flex_1()
                                                .min_w_0()
                                                .cursor(CursorStyle::PointingHand)
                                                .text_size(gpui::rems(11.5 / 16.0))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(rth.accent())
                                                .truncate()
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.jump_to_saved_item(
                                                        target, ps_start, true, cx,
                                                    );
                                                    this.reader_contents_open = false;
                                                    cx.notify();
                                                }))
                                                .child(ps_label),
                                        )
                                        .child(
                                            div()
                                                .id(("ps-note", i))
                                                .flex_none()
                                                .w(px(22.0))
                                                .h(px(22.0))
                                                .rounded(px(5.0))
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .cursor(CursorStyle::PointingHand)
                                                .hover(move |s| s.bg(act_hover))
                                                .tooltip(tip(
                                                    if has_note {
                                                        "Edit private note"
                                                    } else {
                                                        "Add private note"
                                                    },
                                                    app_th.dark,
                                                ))
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.open_saved_item_note_editor(
                                                        bid_note.clone(),
                                                        pid_note.clone(),
                                                        false,
                                                        cx,
                                                    );
                                                }))
                                                .child(icon(
                                                    Icon::Notes,
                                                    12.0,
                                                    has_note,
                                                    if has_note {
                                                        rth.accent()
                                                    } else {
                                                        rth.muted()
                                                    },
                                                )),
                                        )
                                        .child(
                                            div()
                                                .id(("ps-anki", i))
                                                .flex_none()
                                                .w(px(22.0))
                                                .h(px(22.0))
                                                .rounded(px(5.0))
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .cursor(CursorStyle::PointingHand)
                                                .hover(move |s| s.bg(act_hover))
                                                .tooltip(tip(
                                                    if app.store.settings.review {
                                                        "Make a card"
                                                    } else {
                                                        "Create Anki card"
                                                    },
                                                    app_th.dark,
                                                ))
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.create_anki_card_from_text(
                                                        ps_excerpt_anki.clone(),
                                                        None,
                                                        ps_note_anki.clone(),
                                                        Some(target),
                                                        None,
                                                        cx,
                                                    );
                                                }))
                                                .child(icon(
                                                    Icon::AddCard,
                                                    12.0,
                                                    false,
                                                    rth.muted(),
                                                )),
                                        )
                                        .child(
                                            div()
                                                .id(("ps-del", i))
                                                .flex_none()
                                                .w(px(22.0))
                                                .h(px(22.0))
                                                .rounded(px(5.0))
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .cursor(CursorStyle::PointingHand)
                                                .hover(move |s| s.bg(act_hover))
                                                .tooltip(tip("Delete passage", app_th.dark))
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.request_delete_saved_item(
                                                        bid_del.clone(),
                                                        pid_del.clone(),
                                                        false,
                                                        cx,
                                                    );
                                                }))
                                                .child(icon(
                                                    Icon::Delete,
                                                    12.5,
                                                    false,
                                                    rth.muted(),
                                                )),
                                        ),
                                )
                                .child(
                                    div()
                                        .text_size(gpui::rems(12.5 / 16.0))
                                        .line_height(gpui::rems(18.0 / 16.0))
                                        .text_color(rth.text())
                                        .child(ps.excerpt.clone()),
                                )
                                .when(has_note, |d| {
                                    d.child(
                                        div()
                                            .w_full()
                                            .px(px(7.0))
                                            .py(px(4.0))
                                            .rounded(px(5.0))
                                            .bg(with_alpha(rth.accent(), 0.10))
                                            .text_size(gpui::rems(11.5 / 16.0))
                                            .line_height(gpui::rems(1.0))
                                            .text_color(rth.text())
                                            .child(ps.note.clone()),
                                    )
                                }),
                        );
                    }
                }
            }
        }
        div()
            .id("reader-toc-scroll")
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scroll()
            .child(list_inner)
            .into_any_element()
    };

    div()
        .id("reader-drawer")
        .occlude()
        .absolute()
        .top(app_th.sz(44.0))
        .bottom(app_th.sz(32.0))
        .right_0()
        .w(app_th.sz(340.0))
        .max_w_full()
        .bg(rth.bar())
        .border_l_1()
        .border_color(rth.border())
        .flex()
        .flex_col()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
        .child(
            div()
                .flex_none()
                .px(px(14.0))
                .py(px(12.0))
                .border_b_1()
                .border_color(rth.border())
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(gpui::rems(13.5 / 16.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rth.text())
                                .child("Contents"),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .when(tab == ContentsTab::Chapters, |d| {
                                    let copy_hover = with_alpha(rth.muted(), 0.16);
                                    d.child(
                                        div()
                                            .id("drawer-copy-toc")
                                            .h(app_th.sz(24.0))
                                            .px(px(8.0))
                                            .rounded(px(6.0))
                                            .bg(rth.desk())
                                            .border_1()
                                            .border_color(rth.border())
                                            .flex()
                                            .items_center()
                                            .gap(px(5.0))
                                            .cursor(CursorStyle::PointingHand)
                                            .hover(move |s| s.bg(copy_hover))
                                            .text_size(gpui::rems(11.5 / 16.0))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(rth.text())
                                            .tooltip(tip(
                                                "Copy table of contents with character counts",
                                                app_th.dark,
                                            ))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.copy_reader_toc(cx);
                                            }))
                                            .child(icon(Icon::Copy, 12.0, false, rth.subtle()))
                                            .child("Copy"),
                                    )
                                })
                                .child(
                                    div()
                                        .id("drawer-close")
                                        .cursor(CursorStyle::PointingHand)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.reader_contents_open = false;
                                            cx.notify();
                                        }))
                                        .child(icon(Icon::Close, 15.0, false, rth.subtle())),
                                ),
                        ),
                )
                .child(
                    segmented_track(app_th)
                        .child(
                            segmented_item(
                                "ct-ch",
                                "Chapters",
                                tab == ContentsTab::Chapters,
                                app_th,
                            )
                            .flex_1()
                            .on_click(cx.listener(|this, _, _, cx| {
                                if this.reader_contents_tab != ContentsTab::Chapters {
                                    this.reader_contents_tab = ContentsTab::Chapters;
                                    this.scroll_toc_to_current();
                                }
                                cx.notify();
                            })),
                        )
                        .child(
                            segmented_item(
                                "ct-bm",
                                "Bookmarks",
                                tab == ContentsTab::Bookmarks,
                                app_th,
                            )
                            .flex_1()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.reader_contents_tab = ContentsTab::Bookmarks;
                                cx.notify();
                            })),
                        )
                        .child(
                            segmented_item(
                                "ct-ps",
                                "Passages",
                                tab == ContentsTab::Passages,
                                app_th,
                            )
                            .flex_1()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.reader_contents_tab = ContentsTab::Passages;
                                cx.notify();
                            })),
                        ),
                ),
        )
        .child(list)
        .with_animation(
            ("drawer-slide", app.reader_contents_open as usize),
            motion::editorial(reduce),
            move |el, t| {
                let dx = if reduce { 0.0 } else { (1.0 - t) * 24.0 };
                el.opacity(t).mr(px(-dx))
            },
        )
}

/// The width of the search panel at the side of the page.
pub(super) const SEARCH_DRAWER_W: f32 = 380.0;

pub(super) fn render_search_drawer(
    app: &YeduApp,
    open: &crate::store::OpenBook,
    rth: &ReaderTheme,
    app_th: &YeduTheme,
    reduce: bool,
    window: &Window,
    cx: &mut Context<YeduApp>,
) -> AnyElement {
    let input_el = app.reader_search_input.update(cx, |inp, cx| {
        inp.render_with_theme(app_th, window, cx).into_any_element()
    });
    let hits_arc = Arc::clone(&app.reader_search_hits);
    let hit_count = hits_arc.len();
    let active_hit = app.reader_search_active_hit;
    let has_query = !app.reader_search_norm_query.is_empty();
    let searching = app.reader_search_searching;
    let drawer_w = f32::from(app_th.sz(SEARCH_DRAWER_W));
    let panel = app.reader_search_panel;

    let count_label = if searching {
        "Searching…".to_owned()
    } else if !has_query {
        String::new()
    } else if hit_count == 0 {
        "No matches".to_owned()
    } else if let Some(cur) = active_hit.filter(|&i| i < hit_count) {
        format!(
            "{} / {}",
            fmt_int((cur + 1) as u64),
            fmt_int(hit_count as u64)
        )
    } else if hit_count == 1 {
        "1 match".to_owned()
    } else {
        format!("{} matches", fmt_int(hit_count as u64))
    };

    let nav_hover = with_alpha(rth.muted(), 0.16);
    let nav_btn = |id: &'static str, ic: Icon, tip_text: &'static str, delta: isize| {
        div()
            .id(id)
            .w(app_th.sz(26.0))
            .h(app_th.sz(26.0))
            .rounded(px(6.0))
            .bg(rth.desk())
            .border_1()
            .border_color(rth.border())
            .flex()
            .items_center()
            .justify_center()
            .when(hit_count > 0, |d| {
                d.cursor(CursorStyle::PointingHand)
                    .hover(move |s| s.bg(nav_hover))
                    .tooltip(tip(tip_text, app_th.dark))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.step_reader_search_hit(delta, cx);
                    }))
            })
            .when(hit_count == 0, |d| d.opacity(0.35))
            .child(icon(ic, 12.5, false, rth.subtle()))
    };

    let prev_btn = nav_btn(
        "search-hit-prev",
        Icon::Collapse,
        "Previous match (Shift+Enter)",
        -1,
    );
    let next_btn = nav_btn("search-hit-next", Icon::Expand, "Next match (Enter)", 1);
    let close_btn = div()
        .id("search-pop-close")
        .flex_none()
        .w(app_th.sz(26.0))
        .h(app_th.sz(26.0))
        .rounded(px(6.0))
        .flex()
        .items_center()
        .justify_center()
        .cursor(CursorStyle::PointingHand)
        .hover(move |s| s.bg(nav_hover))
        .on_click(cx.listener(|this, _, window, cx| {
            this.reader_search_open = false;
            this.focus_handle.focus(window);
            cx.notify();
        }))
        .child(icon(Icon::Close, 15.0, false, rth.subtle()));
    let count_pill = (!count_label.is_empty()).then(|| {
        div()
            .flex_none()
            .px(px(7.0))
            .py(px(2.0))
            .rounded_full()
            .bg(with_alpha(rth.accent(), 0.14))
            .text_size(gpui::rems(11.0 / 16.0))
            .font_weight(FontWeight::MEDIUM)
            .text_color(rth.accent())
            .child(count_label)
    });

    if panel.is_bar() {
        // Above the Read aloud controls, which sit at the bottom.
        let bottom = if app.tts.is_active() { 82.0 } else { 40.0 };
        return div()
            .id("reader-search-bar")
            .absolute()
            .left_0()
            .right_0()
            .map(|d| match panel {
                SearchPanel::BarTop => d.top(app_th.sz(52.0)),
                _ => d.bottom(app_th.sz(bottom)),
            })
            .px(px(12.0))
            .flex()
            .justify_center()
            .child(
                div()
                    .id("reader-search-bar-box")
                    .occlude()
                    .w_full()
                    .max_w(app_th.sz(520.0))
                    .px(px(10.0))
                    .py(px(8.0))
                    .rounded(px(10.0))
                    .bg(rth.bar())
                    .border_1()
                    .border_color(rth.border())
                    .shadow(vec![gpui::BoxShadow {
                        color: gpui::hsla(0.0, 0.0, 0.0, if rth.dark { 0.42 } else { 0.16 }),
                        offset: gpui::point(px(0.0), px(4.0)),
                        blur_radius: px(20.0),
                        spread_radius: px(0.0),
                    }])
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
                    .child(div().flex_1().min_w_0().child(input_el))
                    .children(count_pill)
                    .child(prev_btn)
                    .child(next_btn)
                    .child(
                        div()
                            .id("search-show-results")
                            .flex_none()
                            .w(app_th.sz(26.0))
                            .h(app_th.sz(26.0))
                            .rounded(px(6.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor(CursorStyle::PointingHand)
                            .hover(move |s| s.bg(nav_hover))
                            .tooltip(tip("Show all results", app_th.dark))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.reader_search_panel = SearchPanel::Right;
                                cx.notify();
                            }))
                            .child(icon(Icon::List, 15.0, false, rth.subtle())),
                    )
                    .child(close_btn),
            )
            .with_animation(
                ("search-bar-fade", panel as usize),
                motion::editorial(reduce),
                |el, t| el.opacity(t),
            )
            .into_any_element();
    }
    let on_left = panel == SearchPanel::Left;

    let cjk_ui_font = (open.lang.is_zh())
        .then(|| app.chinese_ui_font_family())
        .flatten();

    let body: AnyElement = if hit_count > 0 {
        let ent = cx.entity().clone();
        let accent = rth.accent();
        let text_col = rth.text();
        let muted_col = rth.muted();
        let page_col = rth.page();
        let border_col = rth.border();
        let hover_bg = with_alpha(accent, 0.14);
        let active_bg = with_alpha(accent, if rth.dark { 0.20 } else { 0.15 });
        let active_border = with_alpha(accent, 0.55);
        let idle_bg = with_alpha(page_col, 0.58);
        let idle_border = with_alpha(border_col, 0.55);
        let match_hl_bg = with_alpha(hex(rth.orange), if rth.dark { 0.36 } else { 0.34 });
        let font_opt = cjk_ui_font.clone();
        let hit_row_h = (82.0 * app_th.ui_scale).round();

        gpui::uniform_list(
            "reader-search-results",
            hit_count,
            move |range, _win, _cx| {
                let mut rows = Vec::with_capacity(range.len());
                for i in range {
                    let hit = &hits_arc[i];
                    let is_active = active_hit == Some(i);
                    let ent_click = ent.clone();
                    let font_row = font_opt.clone();
                    let snippet_text =
                        if hit.snippet_match_range.start < hit.snippet_match_range.end
                            && hit.snippet_match_range.end <= hit.snippet.len()
                            && hit.snippet.is_char_boundary(hit.snippet_match_range.start)
                            && hit.snippet.is_char_boundary(hit.snippet_match_range.end)
                        {
                            StyledText::new(SharedString::from(hit.snippet.clone()))
                                .with_highlights(vec![(
                                    hit.snippet_match_range.clone(),
                                    HighlightStyle {
                                        background_color: Some(match_hl_bg),
                                        color: Some(text_col),
                                        font_weight: Some(FontWeight::SEMIBOLD),
                                        ..Default::default()
                                    },
                                )])
                        } else {
                            StyledText::new(SharedString::from(hit.snippet.clone()))
                        };

                    rows.push(
                        div()
                            .w_full()
                            .h(px(hit_row_h))
                            .px(px(10.0))
                            .py(px(3.0))
                            .child(
                                div()
                                    .id(("srch-hit", i))
                                    .size_full()
                                    .px(px(10.0))
                                    .py(px(8.0))
                                    .rounded(px(8.0))
                                    .overflow_hidden()
                                    .bg(if is_active { active_bg } else { idle_bg })
                                    .border_1()
                                    .border_color(if is_active {
                                        active_border
                                    } else {
                                        idle_border
                                    })
                                    .cursor(CursorStyle::PointingHand)
                                    .hover(move |s| s.bg(hover_bg))
                                    .on_click(move |_, _, cx| {
                                        ent_click.update(cx, |this, cx| {
                                            this.jump_to_search_hit(i, cx);
                                        });
                                    })
                                    .flex()
                                    .flex_col()
                                    .gap(px(4.0))
                                    .child(
                                        div()
                                            .w_full()
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .gap(px(8.0))
                                            .child(
                                                div()
                                                    .when_some(font_row.clone(), |d, f| {
                                                        d.font_family(f)
                                                    })
                                                    .flex_1()
                                                    .min_w_0()
                                                    .text_size(gpui::rems(11.0 / 16.0))
                                                    .line_height(gpui::rems(14.0 / 16.0))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(accent)
                                                    .truncate()
                                                    .child(hit.chapter_label.clone()),
                                            )
                                            .child(
                                                div()
                                                    .flex_shrink_0()
                                                    .text_size(gpui::rems(10.5 / 16.0))
                                                    .line_height(gpui::rems(14.0 / 16.0))
                                                    .text_color(if is_active {
                                                        accent
                                                    } else {
                                                        muted_col
                                                    })
                                                    .child(format!("#{}", fmt_int((i + 1) as u64))),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .when_some(font_row, |d, f| d.font_family(f))
                                            .w_full()
                                            .flex_1()
                                            .min_h_0()
                                            .overflow_hidden()
                                            .text_size(gpui::rems(12.5 / 16.0))
                                            .line_height(gpui::rems(18.0 / 16.0))
                                            .text_color(text_col)
                                            .child(snippet_text),
                                    ),
                            ),
                    );
                }
                rows
            },
        )
        .track_scroll(app.reader_search_scroll.clone())
        .flex_1()
        .min_h_0()
        .w_full()
        .py(px(8.0))
        .into_any_element()
    } else {
        let msg = if searching {
            "Searching book…"
        } else if has_query {
            "No matches found in this book."
        } else if open.lang.is_zh() {
            "Search across every chapter in this book. Simplified and Traditional characters match automatically."
        } else {
            "Search across every chapter in this book."
        };
        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .px(px(20.0))
            .py(px(28.0))
            .flex()
            .flex_col()
            .items_center()
            .gap(px(8.0))
            .child(icon(Icon::Find, 22.0, false, rth.muted()))
            .child(
                div()
                    .text_center()
                    .text_size(gpui::rems(12.5 / 16.0))
                    .line_height(gpui::rems(19.0 / 16.0))
                    .text_color(rth.muted())
                    .child(msg),
            )
            .into_any_element()
    };

    div()
        .id("reader-search-drawer")
        .occlude()
        .absolute()
        .top(app_th.sz(44.0))
        .bottom(app_th.sz(32.0))
        .map(|d| if on_left { d.left_0() } else { d.right_0() })
        .w(px(drawer_w))
        .max_w_full()
        .bg(rth.bar())
        .map(|d| {
            if on_left {
                d.border_r_1()
            } else {
                d.border_l_1()
            }
        })
        .border_color(rth.border())
        .shadow(vec![gpui::BoxShadow {
            color: gpui::hsla(0.0, 0.0, 0.0, if rth.dark { 0.42 } else { 0.14 }),
            offset: gpui::point(px(if on_left { 6.0 } else { -6.0 }), px(0.0)),
            blur_radius: px(24.0),
            spread_radius: px(0.0),
        }])
        .flex()
        .flex_col()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
        .child(
            div()
                .flex_none()
                .px(px(14.0))
                .py(px(12.0))
                .border_b_1()
                .border_color(rth.border())
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .min_w_0()
                                .child(
                                    div()
                                        .text_size(gpui::rems(13.5 / 16.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rth.text())
                                        .child("Search"),
                                )
                                .children(count_pill),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .child({
                                    let keep_open = app.reader_prefs.search_keep_open;
                                    let pin_fg = if keep_open {
                                        rth.accent()
                                    } else {
                                        rth.subtle()
                                    };
                                    div()
                                        .id("search-keep-open")
                                        .h(app_th.sz(24.0))
                                        .px(px(7.0))
                                        .rounded(px(6.0))
                                        .bg(if keep_open {
                                            with_alpha(rth.accent(), 0.20)
                                        } else {
                                            rth.desk()
                                        })
                                        .border_1()
                                        .border_color(if keep_open {
                                            rth.accent()
                                        } else {
                                            rth.border()
                                        })
                                        .flex()
                                        .items_center()
                                        .gap(px(4.0))
                                        .cursor(CursorStyle::PointingHand)
                                        .text_size(gpui::rems(10.5 / 16.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(pin_fg)
                                        .tooltip(tip(
                                            "Keep search panel open when clicking the page",
                                            app_th.dark,
                                        ))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.reader_prefs.search_keep_open =
                                                !this.reader_prefs.search_keep_open;
                                            this.save_reader_prefs();
                                            cx.notify();
                                        }))
                                        .child(icon(Icon::Pin, 13.0, keep_open, pin_fg))
                                        .child("Pin")
                                })
                                .child(prev_btn)
                                .child(next_btn)
                                .child(close_btn),
                        ),
                )
                .child(div().w_full().min_w_0().child(input_el)),
        )
        .child(body)
        .with_animation(
            ("search-drawer-slide", panel as usize),
            motion::editorial(reduce),
            move |el, t| {
                let dx = if reduce { 0.0 } else { (1.0 - t) * drawer_w };
                let el = el.opacity(t);
                if on_left {
                    el.ml(px(-dx))
                } else {
                    el.mr(px(-dx))
                }
            },
        )
        .into_any_element()
}

/// Visual Novel Backlog overlay drawer: lists all slides read so far in the
/// current chapter (newest first or chronological with current slide highlighted),
/// click any entry to jump directly to it, or click Play to replay its voice.
pub(super) fn render_vn_backlog_drawer(
    app: &YeduApp,
    cur_slide: usize,
    window: &Window,
    rth: &ReaderTheme,
    app_th: &YeduTheme,
    reduce: bool,
    cx: &mut Context<YeduApp>,
) -> impl IntoElement {
    let total_shown = (cur_slide + 1).min(app.vn_slides_cache.len());
    let slides_arc = Arc::clone(&app.vn_slides_cache);
    let ent_bl = cx.entity().clone();
    let rth_bl = *rth;
    // Virtualized VN backlog: renders only visible rows even on huge chapters.
    let rows = gpui::uniform_list("vn-backlog-scroll", total_shown, move |range, _win, _cx| {
        let mut out = Vec::with_capacity(range.len());
        let hover_bg = with_alpha(rth_bl.accent(), 0.12);
        let play_hover = with_alpha(rth_bl.accent(), 0.22);
        for row_i in range {
            // Most-recent entries at the top
            let idx = total_shown - 1 - row_i;
            let slide = &slides_arc[idx];
            let is_cur = idx == cur_slide;
            let is_dlg = slide.is_dialogue();
            let is_head = slide.is_heading();
            let has_text = slide.text().is_some_and(|t| !t.trim().is_empty());
            let preview = slide.preview_text();
            let ent_jump = ent_bl.clone();
            let ent_play = ent_bl.clone();
            out.push(
                div().w_full().px(px(14.0)).py(px(4.0)).child(
                    div()
                        .id(("vn-bl-row", idx))
                        .flex_none()
                        .relative()
                        .w_full()
                        .px(px(14.0))
                        .py(px(10.0))
                        .rounded(px(10.0))
                        .bg(if is_cur {
                            with_alpha(rth_bl.accent(), 0.16)
                        } else {
                            with_alpha(rth_bl.page(), 0.72)
                        })
                        .border_1()
                        .border_color(if is_cur {
                            with_alpha(rth_bl.accent(), 0.48)
                        } else {
                            rth_bl.border()
                        })
                        .cursor(CursorStyle::PointingHand)
                        .hover(move |s| s.bg(hover_bg))
                        .flex()
                        .items_start()
                        .justify_between()
                        .gap(px(10.0))
                        .on_click(move |_, _, cx| {
                            ent_jump.update(cx, |this, cx| {
                                this.vn_jump_slide(idx, cx);
                            });
                        })
                        .when(is_dlg, |d| {
                            d.child(
                                div()
                                    .absolute()
                                    .left_0()
                                    .top(px(8.0))
                                    .bottom(px(8.0))
                                    .w(px(3.0))
                                    .rounded_r_full()
                                    .bg(with_alpha(rth_bl.accent(), 0.75)),
                            )
                        })
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(3.0))
                                .child(
                                    div()
                                        .text_size(gpui::rems(10.5 / 16.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(if is_cur {
                                            rth_bl.accent()
                                        } else {
                                            rth_bl.muted()
                                        })
                                        .child(if is_cur {
                                            format!("#{} · Current", idx + 1)
                                        } else {
                                            format!("#{}", idx + 1)
                                        }),
                                )
                                .child(
                                    div()
                                        .text_size(px(if is_head { 14.5 } else { 13.5 }))
                                        .line_height(px(21.0))
                                        .font_weight(if is_head {
                                            FontWeight::SEMIBOLD
                                        } else {
                                            FontWeight::NORMAL
                                        })
                                        .text_color(rth_bl.text())
                                        .truncate()
                                        .child(preview),
                                ),
                        )
                        .when(has_text, |d| {
                            d.child(
                                div()
                                    .id(("vn-bl-play", idx))
                                    .flex_none()
                                    .w(gpui::rems(26.0 / 16.0))
                                    .h(gpui::rems(26.0 / 16.0))
                                    .rounded(px(6.0))
                                    .bg(with_alpha(rth_bl.desk(), 0.6))
                                    .border_1()
                                    .border_color(rth_bl.border())
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor(CursorStyle::PointingHand)
                                    .hover(move |s| s.bg(play_hover))
                                    .tooltip(tip("Replay voice for this line", rth_bl.dark))
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation()
                                    })
                                    .on_click(move |_, _, cx| {
                                        ent_play.update(cx, |this, cx| {
                                            this.vn_speak_slide_idx(idx, cx);
                                        });
                                    })
                                    .child(icon(Icon::Replay, 12.0, false, rth_bl.accent())),
                            )
                        }),
                ),
            );
        }
        out
    })
    .flex_1()
    .min_h_0()
    .w_full()
    .py(px(10.0));

    let raw_panel = div()
        .w(app_th.sz(640.0))
        .max_w_full()
        .h(app_th.sz(560.0))
        .max_h_full()
        .rounded(px(14.0))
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
                .py(px(12.0))
                .border_b_1()
                .border_color(rth.border())
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .items_baseline()
                        .gap(px(8.0))
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_size(gpui::rems(14.5 / 16.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rth.text())
                                .child("Backlog"),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_size(gpui::rems(11.5 / 16.0))
                                .text_color(rth.muted())
                                .child(format!(
                                    "{total_shown} {} · click any line to jump",
                                    if total_shown == 1 { "line" } else { "lines" }
                                )),
                        ),
                )
                .child(
                    div()
                        .id("vn-bl-close")
                        .flex_shrink_0()
                        .w(app_th.sz(26.0))
                        .h(app_th.sz(26.0))
                        .rounded(px(6.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor(CursorStyle::PointingHand)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.vn_backlog_open = false;
                            this.reset_modal_pos(crate::app::ResizableModal::ReaderVnBacklog);
                            cx.notify();
                        }))
                        .child(icon(Icon::Close, 15.0, false, rth.subtle())),
                ),
        )
        .child(rows);

    let (panel, anchored_pos) = crate::views::modals::apply_modal_resize(
        raw_panel,
        crate::app::ResizableModal::ReaderVnBacklog,
        app,
        window,
        app_th,
        cx,
    );

    crate::views::modals::bind_modal_resize_scrim(
        div()
            .id("vn-backlog-scrim")
            .occlude()
            .absolute()
            .inset_0()
            .bg(app_th.scrim)
            .flex()
            .items_center()
            .justify_center()
            .p(px(28.0)),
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
            this.vn_backlog_open = false;
            this.reset_modal_pos(crate::app::ResizableModal::ReaderVnBacklog);
            cx.notify();
        }
    }))
    .child(
        panel
            .when_some(anchored_pos, |d, [x, y]| {
                d.absolute().left(app_th.sz(x)).top(app_th.sz(y))
            })
            .with_animation("vn-backlog-enter", motion::snappy(reduce), |el, t| {
                el.opacity(t)
            }),
    )
}

//! The page itself: text, images, visual novel and scrolling.

use super::items::{Painter, Shown, follows};
use super::measure::ParaSetter;
use super::*;

#[allow(clippy::too_many_arguments)]
pub(super) fn render_stage(
    app: &YeduApp,
    open: &crate::store::OpenBook,
    chapter: &crate::store::ChapterView,
    pages: &[PageSlice],
    scroll_list_state: Option<gpui::ListState>,
    ch_idx: usize,
    total_chapters: usize,
    page_idx: usize,
    total_pages: usize,
    viewport: gpui::Size<Pixels>,
    rth: &ReaderTheme,
    cx: &mut Context<YeduApp>,
) -> Stateful<Div> {
    let setter = ParaSetter::of(app, open);
    let ParaSetter {
        font_size,
        font: reader_font,
        weight: reader_weight,
        slot_fonts,
        typo_opts,
        ..
    } = &setter;
    let (font_size, reader_weight, typo_opts) = (*font_size, *reader_weight, *typo_opts);
    let para_gap = resolved_paragraph_gap(font_size, app.reader_prefs.paragraph_spacing);
    let show_ruby = app.reader_prefs.show_ruby;
    let subtitles = typo_opts.centered;
    let entity = cx.entity().clone();
    let hover_targets = app.reader_hover_targets.clone();
    let active_lookup = app.active_lookup.clone();
    let highlight_mode = app.reader_word_highlights;
    let knowledge = app.knowledge_of(open.lang).cloned();
    let (marked, highlight_mode) = match then(app, &open.id) {
        Some(t) => (Some(t.knowledge.clone()), WordHighlightMode::UnknownOnly),
        None => (knowledge.clone(), highlight_mode),
    };
    let user_names = &app.reader_names(open.lang);
    let match_forms = app.store.known.match_word_forms;
    let search_norm_q: Arc<Vec<char>> = if app.reader_search_open {
        Arc::clone(&app.reader_search_norm_query)
    } else {
        Arc::new(Vec::new())
    };
    let search_raw_q: SharedString = if app.reader_search_open {
        SharedString::from(app.reader_search_input.read(cx).value.clone())
    } else {
        SharedString::default()
    };
    let furigana_mode = app.reader_furigana;
    let active_search_hit: Option<(usize, Range<usize>)> = if app.reader_search_open {
        app.reader_search_active_hit
            .and_then(|i| app.reader_search_hits.get(i))
            .filter(|h| h.chapter == ch_idx)
            .map(|h| (h.para_idx, h.byte_range.clone()))
    } else {
        None
    };

    let mscale_est = app.reader_prefs.margins.clamp(0.5, 1.8);
    let est_avail_w = match app.reader_layout {
        ReaderLayoutMode::TwoPageSpread => ((f32::from(viewport.width).min(1320.0) - 28.0) * 0.5
            - (38.0 * mscale_est * 2.0))
            .max(200.0),
        _ => (app
            .reader_prefs
            .page_width
            .unwrap_or(780.0)
            .clamp(480.0, 1120.0)
            - (48.0 * mscale_est * 2.0))
            .max(200.0),
    };
    let painter = Rc::new(Painter::new(
        app,
        open,
        Shown {
            setter: setter.clone(),
            ch_idx,
            width: est_avail_w,
            page_h: (f32::from(viewport.height) - 160.0).max(200.0),
            rth,
            marked: marked.clone(),
            highlight_mode,
            user_names,
            search_norm: Arc::clone(&search_norm_q),
            search_raw: search_raw_q.clone(),
            search_hit: active_search_hit.clone(),
        },
        entity.clone(),
    ));
    let nav_arrow = |id: &'static str, ic: Icon, enabled: bool, delta: isize| {
        div()
            .id(id)
            .flex_none()
            .w(px(36.0))
            .h(px(72.0))
            .rounded(px(10.0))
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                cx.stop_propagation();
            })
            .when(enabled, |d| {
                d.cursor(CursorStyle::PointingHand)
                    .hover(|s| s.bg(with_alpha(rth.muted(), 0.14)))
                    .tooltip(tip(
                        if delta < 0 {
                            "Previous page"
                        } else {
                            "Next page"
                        },
                        rth.dark,
                    ))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        if this.reader_layout == ReaderLayoutMode::VisualNovel {
                            if delta > 0 {
                                this.vn_advance(cx);
                            } else {
                                this.vn_card_hidden = false;
                                this.step_reader_page(-1, cx);
                            }
                        } else {
                            this.step_reader_page(delta, cx);
                        }
                    }))
            })
            .when(!enabled, |d| d.opacity(0.20))
            .child(icon(ic, 20.0, false, rth.subtle()))
    };

    let sheet_shadow = vec![gpui::BoxShadow {
        color: gpui::hsla(0.0, 0.0, 0.0, if rth.dark { 0.45 } else { 0.14 }),
        offset: gpui::point(px(0.0), px(8.0)),
        blur_radius: px(28.0),
        spread_radius: px(0.0),
    }];

    let is_vertical = app.reader_layout == ReaderLayoutMode::Vertical;

    let mscale = app.reader_prefs.margins.clamp(0.5, 1.8);
    let pad_single = (48.0 * mscale).round();
    let pad_spread = (38.0 * mscale).round();
    let is_book_end = ch_idx + 1 >= total_chapters
        && (app.reader_layout == ReaderLayoutMode::ContinuousScroll
            || page_idx + 1 >= total_pages
            || (app.reader_layout == ReaderLayoutMode::TwoPageSpread
                && page_idx + 2 >= total_pages));
    let is_chapter_end = ch_idx + 1 < total_chapters
        && (page_idx + 1 >= total_pages
            || (app.reader_layout == ReaderLayoutMode::TwoPageSpread
                && page_idx + 2 >= total_pages));
    let prepare_next_banner = || {
        let next_ch = ch_idx + 1;
        let bid = open.id.clone();
        div()
            .pt(px(12.0))
            .flex()
            .justify_center()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_up(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .id("reader-prepare-next-ch")
                    .px(px(14.0))
                    .py(px(7.0))
                    .rounded(px(999.0))
                    .border_1()
                    .border_color(with_alpha(rth.accent(), 0.4))
                    .bg(with_alpha(rth.accent(), 0.1))
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .cursor(CursorStyle::PointingHand)
                    .hover(|s| s.bg(with_alpha(rth.accent(), 0.18)))
                    .text_size(px(13.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rth.accent())
                    .child(icon(Icon::Review, 14.0, false, rth.accent()))
                    .child("Prepare next chapter")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.open_chapter_prepare(bid.clone(), next_ch, cx);
                    })),
            )
    };
    let book_already_read = app
        .store
        .books
        .iter()
        .any(|b| b.id == open.id && b.marked_read);
    let finish_banner = || {
        render_end_of_book_banner(
            "reader-finish-book-btn",
            book_already_read,
            rth,
            14.0,
            cx.listener(|this, _, _, cx| {
                this.finish_open_book(cx);
            }),
        )
    };

    let sheet: Div = match app.reader_layout {
        ReaderLayoutMode::SinglePage => {
            let mut body = div()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .px(px(pad_single))
                .py(px(26.0))
                .flex()
                .flex_col()
                .gap(px(para_gap))
                .overflow_hidden();
            if let Some(slice) = pages.get(page_idx) {
                for (bi, item) in slice.items.iter().enumerate() {
                    body = body.child(painter.item(bi, item, follows(&slice.items, bi)));
                }
            }
            if is_book_end {
                body = body.child(finish_banner());
            } else if is_chapter_end && app.store.settings.review {
                body = body.child(prepare_next_banner());
            }
            let single_w = app
                .reader_prefs
                .page_width
                .unwrap_or(780.0)
                .clamp(480.0, 1120.0);
            div()
                .w(px(single_w))
                .max_w_full()
                .h_full()
                .rounded(px(12.0))
                .bg(rth.page())
                .border_1()
                .border_color(rth.border())
                .shadow(sheet_shadow)
                .flex()
                .flex_col()
                .overflow_hidden()
                .child(body)
        }
        ReaderLayoutMode::ContinuousScroll => {
            let single_w = app
                .reader_prefs
                .page_width
                .unwrap_or(780.0)
                .clamp(480.0, 1120.0);
            let is_scroll_book_end = is_book_end;
            let book_already_read_c = book_already_read;
            // Virtualized variable-height list: only constructs & typesets the visible paragraphs + 360px overscan.
            let list_state = scroll_list_state.unwrap_or_else(|| {
                gpui::ListState::new(
                    chapter.blocks.len() + 2,
                    gpui::ListAlignment::Top,
                    px(360.0),
                )
            });
            let page_header = chapter
                .page_header
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned);
            let block_count = chapter.blocks.len();
            let rth_c = *rth;
            let reader_font_c = reader_font.clone();
            let entity_c = entity.clone();
            let book_id_c = open.id.clone();
            let app_review_on = app.store.settings.review;
            let list_el = gpui::list(list_state, move |ix, _win, _cx| {
                let item_el: AnyElement = if ix == 0 {
                    if let Some(header) = &page_header {
                        div()
                            .pt(px(28.0))
                            .pb(px(10.0))
                            .mb(px(para_gap))
                            .border_b_1()
                            .border_color(rth_c.border())
                            .font_family(reader_font_c.clone())
                            .text_size(px(font_size + 4.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rth_c.text())
                            .child(header.clone())
                            .into_any_element()
                    } else {
                        div().h(px(28.0)).into_any_element()
                    }
                } else if ix <= block_count {
                    painter.block(ix - 1)
                } else {
                    let ent_prev = entity_c.clone();
                    let ent_next = entity_c.clone();
                    let nav_row = div()
                        .pt(px(22.0))
                        .pb(px(28.0))
                        .mt(px(10.0))
                        .border_t_1()
                        .border_color(rth_c.border())
                        .flex()
                        .items_center()
                        .justify_between()
                        .child({
                            let prev_fg = if ch_idx > 0 {
                                rth_c.text()
                            } else {
                                rth_c.muted()
                            };
                            div()
                                .id("scroll-prev-ch")
                                .px(px(12.0))
                                .py(px(7.0))
                                .rounded(px(8.0))
                                .bg(with_alpha(rth_c.muted(), 0.12))
                                .border_1()
                                .border_color(rth_c.border())
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .text_size(gpui::rems(12.5 / 16.0))
                                .text_color(prev_fg)
                                .when(ch_idx > 0, |d| {
                                    d.cursor(CursorStyle::PointingHand)
                                        .on_click(move |_, _, cx| {
                                            ent_prev.update(cx, |this, cx| {
                                                this.step_reader_page(-1, cx);
                                            });
                                        })
                                })
                                .child(icon(Icon::PrevChapter, 13.5, false, prev_fg))
                                .child("Previous chapter")
                        })
                        .when(app_review_on && ch_idx + 1 < total_chapters, |row| {
                            let ent_prep = entity_c.clone();
                            let prep_book_id = book_id_c.clone();
                            let prep_next = ch_idx + 1;
                            row.child(
                                div()
                                    .id("scroll-prepare-next-ch")
                                    .px(px(12.0))
                                    .py(px(7.0))
                                    .rounded(px(8.0))
                                    .bg(with_alpha(rth_c.accent(), 0.10))
                                    .border_1()
                                    .border_color(with_alpha(rth_c.accent(), 0.35))
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .cursor(CursorStyle::PointingHand)
                                    .text_size(gpui::rems(12.5 / 16.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rth_c.accent())
                                    .on_click(move |_, _, cx| {
                                        ent_prep.update(cx, |this, cx| {
                                            this.open_chapter_prepare(
                                                prep_book_id.clone(),
                                                prep_next,
                                                cx,
                                            );
                                        });
                                    })
                                    .child(icon(Icon::Review, 13.5, false, rth_c.accent()))
                                    .child("Prepare next chapter"),
                            )
                        })
                        .child({
                            let next_fg = if ch_idx + 1 < total_chapters {
                                rth_c.accent()
                            } else {
                                rth_c.muted()
                            };
                            div()
                                .id("scroll-next-ch")
                                .px(px(12.0))
                                .py(px(7.0))
                                .rounded(px(8.0))
                                .bg(if ch_idx + 1 < total_chapters {
                                    with_alpha(rth_c.accent(), 0.18)
                                } else {
                                    with_alpha(rth_c.muted(), 0.12)
                                })
                                .border_1()
                                .border_color(if ch_idx + 1 < total_chapters {
                                    rth_c.accent()
                                } else {
                                    rth_c.border()
                                })
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .text_size(gpui::rems(12.5 / 16.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(next_fg)
                                .when(ch_idx + 1 < total_chapters, |d| {
                                    d.cursor(CursorStyle::PointingHand)
                                        .on_click(move |_, _, cx| {
                                            ent_next.update(cx, |this, cx| {
                                                this.step_reader_page(1, cx);
                                            });
                                        })
                                })
                                .child("Next chapter")
                                .child(icon(Icon::NextChapter, 13.5, false, next_fg))
                        })
                        .into_any_element();
                    if is_scroll_book_end {
                        let ent_fin = entity_c.clone();
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(10.0))
                            .child(render_end_of_book_banner(
                                "reader-finish-book-scroll-btn",
                                book_already_read_c,
                                &rth_c,
                                0.0,
                                move |_, _, cx| {
                                    ent_fin.update(cx, |this, cx| {
                                        this.finish_open_book(cx);
                                    });
                                },
                            ))
                            .child(nav_row)
                            .into_any_element()
                    } else {
                        nav_row
                    }
                };
                div()
                    .w_full()
                    .px(px(pad_single))
                    .child(item_el)
                    .into_any_element()
            })
            .flex_1()
            .min_w_0()
            .min_h_0()
            .size_full();

            div()
                .w(px(single_w))
                .max_w_full()
                .h_full()
                .rounded(px(12.0))
                .bg(rth.page())
                .border_1()
                .border_color(rth.border())
                .shadow(sheet_shadow)
                .flex()
                .flex_col()
                .overflow_hidden()
                .child(list_el)
        }
        ReaderLayoutMode::TwoPageSpread => {
            let mut left_col = div()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .px(px(pad_spread))
                .py(px(24.0))
                .flex()
                .flex_col()
                .gap(px(para_gap))
                .overflow_hidden();
            if let Some(slice) = pages.get(page_idx) {
                for (bi, item) in slice.items.iter().enumerate() {
                    left_col = left_col.child(painter.item(bi, item, follows(&slice.items, bi)));
                }
            }

            let mut right_col = div()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .px(px(pad_spread))
                .py(px(24.0))
                .flex()
                .flex_col()
                .gap(px(para_gap))
                .overflow_hidden();
            if let Some(slice) = pages.get(page_idx + 1) {
                for (bi, item) in slice.items.iter().enumerate() {
                    right_col =
                        right_col.child(painter.item(1000 + bi, item, follows(&slice.items, bi)));
                }
            }
            if is_book_end {
                right_col = right_col.child(finish_banner());
            } else if is_chapter_end && app.store.settings.review {
                right_col = right_col.child(prepare_next_banner());
            }

            div()
                .relative()
                .w_full()
                .max_w(px(1320.0))
                .h_full()
                .rounded(px(12.0))
                .bg(rth.page())
                .border_1()
                .border_color(rth.border())
                .shadow(sheet_shadow)
                .flex()
                .overflow_hidden()
                .child(left_col)
                .child(div().w(px(28.0)).h_full().flex_none().bg(linear_gradient(
                    90.0,
                    linear_color_stop(with_alpha(gpui::black(), 0.0), 0.0),
                    linear_color_stop(
                        with_alpha(gpui::black(), if rth.dark { 0.28 } else { 0.09 }),
                        0.5,
                    ),
                )))
                .child(right_col)
        }
        ReaderLayoutMode::Vertical => {
            let vh = f32::from(viewport.height).max(520.0);
            let mscale = app.reader_prefs.margins.clamp(0.6, 1.6);
            let pad_x = (40.0 * mscale).round();
            let pad_y = (22.0 * mscale).round();
            let col_chars =
                (((vh - 140.0 - pad_y * 2.0) / (font_size * 1.12)).floor() as usize).clamp(3, 48);
            let (cell_w, _, _, col_gap) =
                VerticalPageElement::cell_metrics(font_size, app.reader_line_height);
            let col_step = (cell_w + col_gap).max(16.0);
            let avail_w =
                ((f32::from(viewport.width) - 120.0).min(1220.0) - pad_x * 2.0).max(200.0);
            let cols_per_page = (avail_w / col_step).floor().max(1.0) as usize;
            let all_columns = cached_vertical_columns(
                &open.id,
                ch_idx,
                chapter,
                col_chars,
                cols_per_page,
                marked.as_deref(),
                user_names,
                highlight_mode,
                open.lang,
                match_forms,
                VerticalTypo::of(app),
            );
            let start_col = (page_idx * cols_per_page).min(all_columns.len());
            let end_col = (start_col + cols_per_page).min(all_columns.len());
            // Room left of this page's last column for the End of Book card.
            let end_room = if end_col == start_col {
                Some(avail_w)
            } else if end_col == all_columns.len() {
                vertical_end_room(end_col - start_col, cols_per_page, col_step)
            } else {
                None
            };
            let hl_bg = with_alpha(hex(rth.yellow), if rth.dark { 0.30 } else { 0.38 });
            let active_hl = active_lookup
                .as_ref()
                .filter(|a| a.chapter_idx == ch_idx)
                .map(|a| (a.para_idx, a.highlight_byte_ranges.clone()));
            let mut search_hl: std::collections::HashMap<usize, Vec<Range<usize>>> =
                std::collections::HashMap::new();
            if !search_norm_q.is_empty() && start_col < all_columns.len() {
                for col in &all_columns[start_col..end_col] {
                    for cell in col {
                        if !search_hl.contains_key(&cell.para_idx)
                            && let Some(para_txt) = chapter.paragraphs.get(cell.para_idx)
                        {
                            let ranges = find_search_byte_ranges_for_lang(
                                para_txt,
                                &search_raw_q,
                                &search_norm_q,
                                open.lang,
                            );
                            search_hl.insert(cell.para_idx, ranges);
                        }
                    }
                }
            }
            let word_colors = [
                hex(rth.words[0]),
                hex(rth.words[1]),
                hex(rth.words[2]),
                hex(rth.words[3]),
                hex(rth.words[4]),
            ];
            let marked = chapter.layout.len().min(chapter.paragraphs.len());
            let mut visible_paras = vec![false; chapter.paragraphs.len()];
            if start_col < all_columns.len() {
                for col in &all_columns[start_col..end_col] {
                    for cell in col {
                        if let Some(slot) = visible_paras.get_mut(cell.para_idx) {
                            *slot = true;
                        }
                    }
                }
            }
            let ruby: Arc<Vec<Vec<RubySpan>>> = Arc::new(if show_ruby {
                (0..chapter.paragraphs.len())
                    .map(|p| {
                        if !visible_paras[p] {
                            return Vec::new();
                        }
                        let book_r = chapter.ruby_of(p);
                        if open.lang.is_ja() && furigana_mode != FuriganaMode::Off {
                            compute_para_ruby(
                                &chapter.paragraphs[p],
                                book_r,
                                knowledge.as_deref(),
                                furigana_mode,
                                open.lang,
                            )
                            .as_ref()
                            .clone()
                        } else {
                            book_r.to_vec()
                        }
                    })
                    .collect()
            } else {
                vec![Vec::new(); chapter.paragraphs.len()]
            });
            let emphasis: Arc<Vec<Vec<EmphasisSpan>>> = Arc::new(
                (0..marked)
                    .map(|p| chapter.emphasis_of(p).to_vec())
                    .collect(),
            );
            let css_spans: Arc<Vec<Vec<StyledTextSpan>>> = Arc::new(
                (0..marked)
                    .map(|p| {
                        let plen = chapter.paragraphs.get(p).map_or(0, String::len);
                        css_spans_in_slice(
                            chapter.css_spans_of(p),
                            chapter.links_of(p),
                            0,
                            plen,
                            rth.page,
                            rth.dark,
                            rth.accent(),
                            slot_fonts,
                        )
                    })
                    .collect(),
            );
            let vert_links: Arc<Vec<Vec<ParaLink>>> =
                Arc::new((0..marked).map(|p| chapter.links_of(p).to_vec()).collect());
            let mut vert_saved: std::collections::HashMap<usize, Vec<(String, Range<usize>)>> =
                std::collections::HashMap::new();
            for (p, &vis) in visible_paras
                .iter()
                .enumerate()
                .take(chapter.paragraphs.len())
            {
                if !vis {
                    continue;
                }
                let ranges = app
                    .bookmarks
                    .saved_passage_byte_ranges_for_para(&open.id, ch_idx, chapter, p);
                if !ranges.is_empty() {
                    vert_saved.insert(p, ranges);
                }
            }
            let vert_blocks: Arc<Vec<ChapterBlock>> = Arc::new(chapter.leaves().cloned().collect());
            let vert_images = Arc::clone(&open.images);
            let tts_sent_hl = app.tts.current_sentence();
            let tts_para_hl = tts_sent_hl
                .is_none()
                .then(|| app.tts.current_para())
                .flatten();
            let revealed_spoilers: Arc<std::collections::HashSet<usize>> = Arc::new(
                app.reader_revealed_spoilers
                    .iter()
                    .filter(|&&(c, _)| c == ch_idx)
                    .map(|&(_, p)| p)
                    .collect(),
            );
            let vert_el = VerticalPageElement {
                ruby,
                emphasis,
                css_spans,
                links: vert_links,
                saved_hl: Arc::new(vert_saved),
                saved_bg: with_alpha(hex(rth.yellow), if rth.dark { 0.22 } else { 0.28 }),
                border_color: rth.border(),
                blocks: vert_blocks,
                images: vert_images,
                book_id: open.id.clone(),
                col_chars,
                page_rgb: rth.page,
                blur_rgb: rth.muted,
                dark_theme: rth.dark,
                revealed_spoilers,
                entity: cx.entity().clone(),
                chapter_idx: ch_idx,
                all_columns,
                col_range: start_col..end_col,
                font_family: reader_font.clone(),
                font_weight: reader_weight,
                font_size: px(font_size),
                line_height: app.effective_reader_line_height(),
                margin_scale: mscale,
                lang: open.lang,
                script_lang: open.script_lang(),
                ink: rth.ink(),
                secondary_ink: rth.muted(),
                hl_bg,
                tts_sent_bg: with_alpha(hex(rth.cyan), if rth.dark { 0.28 } else { 0.24 }),
                tts_para_bg: with_alpha(hex(rth.cyan), 0.20),
                tts_sent_hl,
                tts_para_hl,
                search_bg: with_alpha(hex(rth.yellow), if rth.dark { 0.26 } else { 0.36 }),
                search_active_bg: with_alpha(hex(rth.orange), if rth.dark { 0.44 } else { 0.46 }),
                search_hl,
                search_active_hl: active_search_hit.clone(),
                search_rects: Rc::clone(&app.reader_search_rects),
                word_colors,
                highlight_underline: app.reader_prefs.highlight_underline,
                highlight_by_anki: highlight_mode == WordHighlightMode::ByAnkiStatus,
                highlight_statuses: app.reader_prefs.highlight_statuses,
                active_hl,
                modifier: app.dict_engine.modifier,
                hover_targets: hover_targets.clone(),
            };

            div()
                .w_full()
                .max_w(px(1220.0))
                .h_full()
                .rounded(px(12.0))
                .bg(rth.page())
                .border_1()
                .border_color(rth.border())
                .shadow(sheet_shadow)
                .flex()
                .flex_col()
                .overflow_hidden()
                .child(
                    div()
                        .px(px(32.0))
                        .pt(px(12.0))
                        .flex()
                        .justify_end()
                        .text_size(gpui::rems(11.5 / 16.0))
                        .text_color(rth.muted())
                        .child(chapter.label.clone()),
                )
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .relative()
                        .child(vert_el)
                        // Overlaid in the empty space after the text, so the
                        // columns keep their full length.
                        .when_some(end_room.filter(|_| is_book_end), |d, room| {
                            d.child(
                                div()
                                    .absolute()
                                    .left(px(pad_x))
                                    .bottom(px(pad_y + 8.0))
                                    .w(px((room - 24.0).clamp(240.0, 460.0)))
                                    .child(finish_banner()),
                            )
                        }),
                )
        }
        ReaderLayoutMode::VisualNovel => {
            let vn = &app.reader_prefs.vn;
            let slides = &app.vn_slides_cache;
            let cur_slide = slides.get(page_idx).cloned();
            let app_th = YeduTheme::for_dark(rth.dark);
            let framed = vn.style == VnStyle::Wisteria;
            let moon = vn.style == VnStyle::MoonGate;
            let accent = match vn.style {
                VnStyle::Wisteria => app_th.mauve_ink,
                VnStyle::Afterglow => app_th.yellow_ink,
                VnStyle::MoonGate => app_th.teal_ink,
            };
            let width = f32::from(viewport.width);
            let height = f32::from(viewport.height);
            let wide = width >= 820.0;
            let card_w = app
                .reader_prefs
                .page_width
                .unwrap_or((width * 0.87).min(1180.0))
                .clamp(360.0, (width - 72.0).max(360.0));
            let visible_chars = app.vn_visible_chars();
            let is_revealing = visible_chars.is_some();
            let card_hidden = app.vn_card_hidden;
            let background = app.vn_background();
            let solid = match background {
                "page" => rth.page(),
                "bar" => rth.bar(),
                _ => rth.desk(),
            };
            let scene_img = app.vn_art.scene.clone();
            let picture = |scene: Arc<gpui::RenderImage>, fit: ObjectFit, round: bool| {
                let frame = |image| {
                    img(image)
                        .size_full()
                        .when(round, |i| i.rounded_full())
                        .object_fit(if matches!(&fit, ObjectFit::Cover) {
                            ObjectFit::Cover
                        } else {
                            ObjectFit::Contain
                        })
                };
                let mut d = div().relative().size_full().overflow_hidden();
                if let Some(old) = app.vn_art.previous.as_ref() {
                    d = d
                        .child(div().absolute().inset_0().child(frame(old.clone())))
                        .child(
                            div()
                                .absolute()
                                .inset_0()
                                .child(frame(scene))
                                .with_animation(
                                    ("vn-picture", app.vn_art.epoch),
                                    motion::ambient(false),
                                    |el, t| el.opacity(t),
                                ),
                        );
                } else {
                    d = d.child(frame(scene));
                }
                d
            };
            let is_cg_slide = matches!(
                cur_slide.as_ref().map(|s| &s.kind),
                Some(VnSlideKind::Image(_))
            );
            let ch_prog_frac = ((page_idx + 1) as f32 / total_pages.max(1) as f32).clamp(0.0, 1.0);

            let split = moon && wide && scene_img.is_some() && !is_cg_slide && !card_hidden;
            let ring = (width * 0.42).min((height - 210.0).max(156.0)).min(690.0);
            let card_w = if split {
                card_w.min(width * 0.45)
            } else {
                card_w
            };
            let show_labels = !subtitles && card_w > 680.0;
            // Keep the quick menu out of the stage's click-to-advance handler.
            let micro_btn = |id: &'static str, ic: Icon, tip_text: &'static str, active: bool| {
                let fg = if active { rth.accent() } else { rth.muted() };
                let hover_bg = with_alpha(rth.muted(), 0.18);
                div()
                    .id(id)
                    .min_w(px(32.0))
                    .px(px(6.0))
                    .gap(px(6.0))
                    .h(px(32.0))
                    .flex_shrink_0()
                    .rounded(px(7.0))
                    .bg(if active {
                        with_alpha(accent, 0.18)
                    } else {
                        gpui::transparent_black()
                    })
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor(CursorStyle::PointingHand)
                    .hover(move |s| s.bg(hover_bg))
                    .tooltip(tip(tip_text, rth.dark))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_mouse_up(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(icon(ic, 17.0, active, if moon { accent } else { fg }))
                    .when(show_labels, |d| {
                        d.text_size(px(13.0))
                            .text_color(rth.subtle())
                            .child(match (id, ic) {
                                ("vn-auto", Icon::Pause) => "Pause",
                                ("vn-auto", _) => "Auto",
                                (_, Icon::Backlog) => "Backlog",
                                (_, Icon::Replay) => "Replay",
                                (_, Icon::Pause) => "Pause",
                                (_, Icon::Translate) => "Translate",
                                (_, Icon::Hidden) => "Hide",
                                _ => "",
                            })
                    })
            };

            let mut vn_stage = div()
                .id("vn-stage-surface")
                .bg(solid)
                .overflow_hidden()
                .relative()
                .w_full()
                .h_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .when(
                    vn.placement == VnPlacement::Bottom && !card_hidden && !split && !is_cg_slide,
                    |d| d.justify_end().pb(px(25.0)),
                )
                .when(vn.click_to_advance || card_hidden, |d| {
                    d.cursor(CursorStyle::PointingHand)
                })
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, ev: &MouseDownEvent, _, _| {
                        this.vn_click_down_pos =
                            Some((f32::from(ev.position.x), f32::from(ev.position.y)));
                        this.vn_click_had_selection = this
                            .reader_selection
                            .as_ref()
                            .is_some_and(|s| !s.text.is_empty());
                    }),
                )
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(|this, ev: &MouseUpEvent, _, cx| {
                        let down = this.vn_click_down_pos.take();
                        let had_sel = this.vn_click_had_selection;
                        this.vn_click_had_selection = false;
                        if this.dict_engine.modifier.is_modifier_held(&ev.modifiers) {
                            return;
                        }
                        if this.popup_dismissed_at.elapsed() < Duration::from_millis(250) {
                            return;
                        }
                        if this.vn_backlog_open {
                            this.vn_backlog_open = false;
                            cx.notify();
                            return;
                        }
                        if this.vn_card_hidden {
                            this.vn_card_hidden = false;
                            cx.notify();
                            return;
                        }
                        if !this.reader_prefs.vn.click_to_advance {
                            return;
                        }
                        if this.reader_context_menu.is_some()
                            || this.active_lookup.is_some()
                            || this.reader_translation.is_some()
                            || this.reader_footnote.is_some()
                        {
                            return;
                        }
                        if had_sel
                            || this
                                .reader_selection
                                .as_ref()
                                .is_some_and(|s| !s.text.is_empty())
                        {
                            return;
                        }
                        if let Some((dx0, dy0)) = down {
                            let dx = f32::from(ev.position.x) - dx0;
                            let dy = f32::from(ev.position.y) - dy0;
                            if dx * dx + dy * dy > 64.0 {
                                return;
                            }
                        }
                        this.vn_advance(cx);
                    }),
                );

            if let Some(scene) = &scene_img
                && !is_cg_slide
                && (!moon || card_hidden)
            {
                vn_stage =
                    vn_stage.child(div().absolute().inset_0().overflow_hidden().child(picture(
                        scene.clone(),
                        if card_hidden {
                            ObjectFit::Contain
                        } else {
                            ObjectFit::Cover
                        },
                        false,
                    )));
            } else if card_hidden && let Some(scene) = &scene_img {
                vn_stage = vn_stage.child(
                    img(scene.clone())
                        .absolute()
                        .inset_0()
                        .size_full()
                        .object_fit(ObjectFit::Contain),
                );
            }
            if subtitles && !card_hidden && !is_cg_slide && scene_img.is_some() {
                let fade = if vn.placement == VnPlacement::Bottom {
                    div().absolute().inset_0().bg(linear_gradient(
                        180.0,
                        linear_color_stop(with_alpha(rth.page(), 0.0), 0.23),
                        linear_color_stop(rth.page(), 0.90),
                    ))
                } else {
                    div().absolute().inset_0().bg(with_alpha(rth.page(), 0.81))
                };
                vn_stage = vn_stage.child(fade);
            }

            if card_hidden {
                vn_stage = vn_stage.child(
                    div()
                        .absolute()
                        .bottom(px(18.0))
                        .px(px(14.0))
                        .py(px(6.0))
                        .rounded_full()
                        .bg(with_alpha(rth.bar(), 0.84))
                        .border_1()
                        .border_color(rth.border())
                        .text_size(gpui::rems(12.0 / 16.0))
                        .text_color(rth.subtle())
                        .child("Click anywhere or press H to show text"),
                );
            } else {
                let mut col = div()
                    .relative()
                    .w(px(card_w))
                    .max_w_full()
                    .max_h_full()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .when(framed && !is_cg_slide, |d| {
                        d.rounded(px(7.0))
                            .rounded_tr(px(25.0))
                            .rounded_bl(px(25.0))
                            .border_1()
                            .border_color(with_alpha(accent, 0.74))
                            .bg(with_alpha(rth.page(), 0.94))
                            .shadow(sheet_shadow.clone())
                            .px(px(20.0))
                            .pb(px(7.0))
                            .pt(px(24.0))
                            .child(
                                div()
                                    .absolute()
                                    .inset(px(5.0))
                                    .rounded(px(6.0))
                                    .rounded_tr(px(20.0))
                                    .rounded_bl(px(20.0))
                                    .border_1()
                                    .border_color(with_alpha(accent, 0.20)),
                            )
                    })
                    .when(!framed, |d| d.px(px(8.0)).py(px(8.0)));
                let title = div()
                    .flex()
                    .gap(px(12.0))
                    .items_center()
                    .max_w_full()
                    .when(framed, |d| {
                        d.absolute()
                            .top(px(-19.0))
                            .left(px(25.0))
                            .bg(accent)
                            .px(px(19.0))
                            .h(px(38.0))
                            .rounded(px(5.0))
                            .rounded_tr(px(16.0))
                            .rounded_bl(px(16.0))
                    })
                    .when(subtitles, |d| d.justify_center())
                    .when(moon, |d| d.mb(px(14.0)))
                    .text_color(if framed { rth.page() } else { accent })
                    .text_size(px(if moon { 24.0 } else { 17.0 }))
                    .child(if framed {
                        "✿"
                    } else if moon {
                        "◯"
                    } else {
                        "✦"
                    })
                    .child(
                        div()
                            .truncate()
                            .max_w(px((card_w - 130.0).max(120.0)))
                            .child(
                                if vn.nameplates {
                                    cur_slide
                                        .as_ref()
                                        .and_then(|s| s.text())
                                        .filter(|t| !t.contains('\n'))
                                        .and_then(|t| {
                                            crate::vn::speaker(
                                                t,
                                                page_idx
                                                    .checked_sub(1)
                                                    .and_then(|i| slides.get(i))
                                                    .and_then(|s| s.text()),
                                            )
                                        })
                                } else {
                                    None
                                }
                                .unwrap_or_else(|| chapter.label.clone()),
                            ),
                    );
                if subtitles && !is_cg_slide {
                    vn_stage = vn_stage.child(
                        div()
                            .absolute()
                            .top(px(13.0))
                            .left(px(24.0))
                            .px(px(14.0))
                            .py(px(7.0))
                            .rounded(px(12.0))
                            .bg(with_alpha(solid, 0.86))
                            .child(title),
                    );
                } else if !is_cg_slide {
                    col = col.child(title);
                }

                // Ghost context lines (1–2 preceding text slides, softly dimmed & click-to-jump)
                let ctx_n = vn.context_lines.min(2) as usize;
                if ctx_n > 0 && page_idx > 0 {
                    let mut ghosts: Vec<(usize, String)> = Vec::new();
                    let mut back = page_idx;
                    while back > 0 && ghosts.len() < ctx_n {
                        back -= 1;
                        if let Some(s) = slides.get(back)
                            && let Some(t) = s.text()
                            && !t.trim().is_empty()
                        {
                            ghosts.push((back, t.to_owned()));
                        }
                    }
                    ghosts.reverse();
                    if !ghosts.is_empty() {
                        let g_total = ghosts.len();
                        let mut ghost_col = div().flex().flex_col().gap(px(6.0)).px(px(16.0));
                        for (gi, (g_idx, g_txt)) in ghosts.into_iter().enumerate() {
                            let alpha = if g_total == 2 && gi == 0 { 0.34 } else { 0.56 };
                            let hover_bg = with_alpha(rth.page(), 0.45);
                            ghost_col = ghost_col.child(
                                div()
                                    .id(("vn-ghost", g_idx))
                                    .px(px(12.0))
                                    .py(px(6.0))
                                    .rounded(px(8.0))
                                    .cursor(CursorStyle::PointingHand)
                                    .opacity(alpha + 0.19)
                                    .truncate()
                                    .when(subtitles, |d| d.text_center())
                                    .hover(move |s| s.bg(hover_bg).opacity(0.92))
                                    .tooltip(tip("Click to jump back to this line", rth.dark))
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation();
                                    })
                                    .on_mouse_up(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation();
                                    })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.vn_jump_slide(g_idx, cx);
                                    }))
                                    .font_family(reader_font.clone())
                                    .font_weight(reader_weight)
                                    .text_size(px((app.reader_font_size * 0.84).clamp(13.0, 20.0)))
                                    .line_height(px(
                                        (app.reader_font_size * 0.84 * 1.45).clamp(19.0, 30.0)
                                    ))
                                    .text_color(rth.subtle())
                                    .child(g_txt),
                            );
                        }
                        col = col.child(ghost_col);
                    }
                }

                // Scene break ornament (`•  •  •`)
                if cur_slide.as_ref().is_some_and(|s| s.scene_break) {
                    col = col.child(
                        div()
                            .w_full()
                            .text_center()
                            .text_size(gpui::rems(13.0 / 16.0))
                            .text_color(rth.muted())
                            .child("•   •   •"),
                    );
                }

                if subtitles && !is_cg_slide {
                    col = col.child(
                        div()
                            .text_center()
                            .text_color(accent)
                            .text_size(px(14.0))
                            .child("───   ✦   ───"),
                    );
                }
                let has_spoilers = cur_slide.as_ref().is_some_and(|s| !s.spoilers().is_empty());
                let micro_bar = div()
                    .w_full()
                    .flex_shrink_0()
                    .pt(px(6.0))
                    .border_t_1()
                    .border_color(with_alpha(accent, 0.26))
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(3.0))
                            .child(
                                micro_btn(
                                    "vn-btn-backlog",
                                    Icon::Backlog,
                                    "Backlog (L)",
                                    app.vn_backlog_open,
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        let next = !this.vn_backlog_open;
                                        this.close_reader_overlays();
                                        this.vn_backlog_open = next;
                                        cx.notify();
                                    },
                                )),
                            )
                            .child(
                                micro_btn(
                                    "vn-btn-replay",
                                    Icon::Replay,
                                    "Speak / Replay this line (R)",
                                    false,
                                )
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.vn_speak_slide_idx(page_idx, cx);
                                    },
                                )),
                            )
                            .child(
                                micro_btn(
                                    "vn-btn-trans",
                                    Icon::Translate,
                                    if has_spoilers {
                                        "Toggle translation spoiler (T)"
                                    } else {
                                        "Translate this line (T)"
                                    },
                                    false,
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.vn_toggle_spoiler_or_translate(cx);
                                    },
                                )),
                            )
                            .child(
                                micro_btn("vn-btn-hide", Icon::Hidden, "Hide text card (H)", false)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.vn_card_hidden = true;
                                        cx.notify();
                                    })),
                            ),
                    );
                let micro_bar = micro_bar.child(
                    div()
                        .flex()
                        .gap(px(6.0))
                        .items_center()
                        .child(
                            micro_btn(
                                "vn-auto",
                                if app.vn_auto.running {
                                    Icon::Pause
                                } else {
                                    Icon::Play
                                },
                                if app.vn_auto.running {
                                    "Stop auto-advance"
                                } else {
                                    "Start auto-advance"
                                },
                                app.vn_auto.running,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                if this.vn_auto.running {
                                    this.stop_vn_auto();
                                } else {
                                    this.vn_auto.running = true;
                                }
                                cx.notify();
                            })),
                        )
                        .child(
                            micro_btn("vn-prev", Icon::Previous, "Previous slide", false).on_click(
                                cx.listener(|this, _, _, cx| this.step_reader_page(-1, cx)),
                            ),
                        )
                        .child(
                            div()
                                .text_size(px(13.0))
                                .text_color(rth.subtle())
                                .child(format!("{} / {}", page_idx + 1, total_pages)),
                        )
                        .child(
                            micro_btn("vn-next", Icon::Next, "Next slide", false)
                                .on_click(cx.listener(|this, _, _, cx| this.vn_advance(cx))),
                        ),
                );

                // Main VN card (Image CG or Text/Dialogue/Heading)
                match cur_slide.as_ref().map(|s| &s.kind) {
                    Some(VnSlideKind::Image(path)) => {
                        let img_el = if let Some((img_arc, iw, ih)) = open.images.get(path) {
                            let max_w = (card_w - 40.0).max(240.0);
                            let max_h = (f32::from(viewport.height) - 240.0).clamp(200.0, 560.0);
                            let scale = (max_w / iw.max(1.0)).min(max_h / ih.max(1.0)).min(1.0);
                            div().flex().justify_center().child(
                                div()
                                    .w(px((iw * scale).max(64.0)))
                                    .h(px((ih * scale).max(64.0)))
                                    .rounded(px(10.0))
                                    .overflow_hidden()
                                    .child(picture(img_arc.clone(), ObjectFit::Contain, false)),
                            )
                        } else {
                            div()
                                .py(px(40.0))
                                .text_center()
                                .text_size(gpui::rems(13.0 / 16.0))
                                .text_color(rth.muted())
                                .child("[Illustration]")
                        };
                        col = col.child(
                            div()
                                .w_full()
                                .p(px(20.0))
                                .rounded(px(16.0))
                                .bg(rth.page())
                                .border_1()
                                .border_color(rth.border())
                                .shadow(sheet_shadow)
                                .flex()
                                .flex_col()
                                .gap(px(12.0))
                                .child(img_el)
                                .child(
                                    div()
                                        .w_full()
                                        .h(px(2.0))
                                        .rounded_full()
                                        .bg(with_alpha(rth.border(), 0.4))
                                        .child(
                                            div()
                                                .h_full()
                                                .w(gpui::relative(ch_prog_frac))
                                                .rounded_full()
                                                .bg(rth.accent()),
                                        ),
                                ),
                        );
                    }
                    Some(VnSlideKind::Text {
                        text,
                        fragments,
                        is_heading,
                        is_dialogue,
                        spoilers,
                    }) => {
                        let visible_bytes =
                            visible_chars.map(|vis| crate::vn::prefix_chars(text, vis).len());
                        let max_card_h = (height - 310.0 - 38.0 * ctx_n as f32).clamp(88.0, 540.0);

                        let mut card_body = div()
                            .id(("vn-card-scroll", page_idx))
                            .w_full()
                            .max_h(px(max_card_h))
                            .overflow_y_scroll()
                            .min_h_0()
                            .px(px(if moon { 8.0 } else { 26.0 }))
                            .pt(px(5.0))
                            .pb(px(6.0))
                            .flex()
                            .flex_col()
                            .gap(px(14.0));

                        if *is_heading {
                            let mut heading_opts = typo_opts;
                            heading_opts.justify = false;
                            card_body = card_body.child(
                                div()
                                    .w_full()
                                    .pb(px(10.0))
                                    .border_b_1()
                                    .border_color(with_alpha(rth.accent(), 0.35))
                                    .child(VnHeadingText {
                                        text: SharedString::from(text.clone()),
                                        font_family: reader_font.clone(),
                                        font_weight: FontWeight::SEMIBOLD,
                                        font_size: px(app.reader_font_size * 1.18),
                                        line_height: px(app.reader_font_size * 1.6),
                                        typo_opts: heading_opts,
                                        ink: rth.text(),
                                        reveal_bytes: visible_bytes,
                                    }),
                            );
                        } else {
                            for fragment in fragments {
                                let frag_reveal = crate::vn::fragment_reveal_bytes(
                                    visible_bytes,
                                    &fragment.display,
                                );
                                card_body = card_body.child(
                                    painter
                                        .paragraph(
                                            fragment.para,
                                            &text[fragment.display.clone()],
                                            fragment.source_start,
                                            false,
                                            None,
                                        )
                                        .reveal_bytes(frag_reveal),
                                );
                            }
                        }

                        // Attached DuChinese blurred spoilers footer inside card
                        if !spoilers.is_empty() {
                            let mut sp_box = div()
                                .pt(px(12.0))
                                .border_t_1()
                                .border_color(rth.border())
                                .flex()
                                .flex_col()
                                .gap(px(6.0));
                            let trans_size = (font_size * 0.78).clamp(13.5, 18.0);
                            for (sp_pi, sp_txt) in spoilers {
                                let revealed =
                                    app.reader_revealed_spoilers.contains(&(ch_idx, *sp_pi));
                                sp_box = sp_box.child(render_spoiler_translation(
                                    ("vn-spoiler", *sp_pi),
                                    sp_txt,
                                    revealed,
                                    trans_size,
                                    open.lang,
                                    true,
                                    ch_idx,
                                    *sp_pi,
                                    rth,
                                    cx.entity().clone(),
                                ));
                            }
                            card_body = card_body.child(sp_box);
                        }

                        // Calm advance caret once typewriter finishes (always reserve its height
                        // so finishing the reveal never shifts the card layout).
                        card_body = card_body.child(
                            div()
                                .w_full()
                                .flex()
                                .justify_end()
                                .when(is_revealing, |d| d.opacity(0.0))
                                .child(icon(
                                    Icon::Expand,
                                    13.0,
                                    false,
                                    with_alpha(rth.accent(), 0.72),
                                )),
                        );

                        if *is_dialogue && framed {
                            col = col.child(
                                div()
                                    .absolute()
                                    .right(px(24.0))
                                    .top(px(16.0))
                                    .text_size(px(19.0))
                                    .text_color(with_alpha(accent, 0.47))
                                    .child("✧  ✿"),
                            );
                        }
                        col = col.child(card_body);
                    }
                    None => {}
                }

                if is_book_end {
                    col = col.child(
                        div()
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_mouse_up(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .child(finish_banner()),
                    );
                } else if is_chapter_end && app.store.settings.review {
                    col = col.child(prepare_next_banner());
                }

                col = col.child(micro_bar).child(
                    div()
                        .h(px(2.0))
                        .w_full()
                        .rounded_full()
                        .bg(with_alpha(accent, 0.16))
                        .child(
                            div()
                                .h_full()
                                .rounded_full()
                                .w(gpui::relative(ch_prog_frac))
                                .bg(accent),
                        ),
                );
                if moon
                    && !is_cg_slide
                    && let Some(scene) = scene_img
                {
                    let diameter = if split {
                        ring
                    } else {
                        (height * 0.29).min(width * 0.56)
                    };
                    let gate = div()
                        .when(app.vn_art.movable(), |gate| {
                            let release =
                                |this: &mut YeduApp,
                                 ev: &MouseUpEvent,
                                 _: &mut Window,
                                 cx: &mut Context<YeduApp>| {
                                    if this.vn_art.dragging() {
                                        this.vn_art.pan(ev.position);
                                        this.finish_gate_drag(cx);
                                        cx.stop_propagation();
                                    }
                                };
                            gate.cursor(if app.vn_art.dragging() {
                                CursorStyle::ClosedHand
                            } else {
                                CursorStyle::OpenHand
                            })
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                                    this.vn_click_down_pos = None;
                                    this.vn_art.begin_drag(ev.position, diameter - 30.0);
                                    cx.stop_propagation();
                                    cx.notify();
                                }),
                            )
                            .on_mouse_up(MouseButton::Left, cx.listener(release))
                            .on_mouse_up_out(MouseButton::Left, cx.listener(release))
                        })
                        .size(px(diameter))
                        .flex_none()
                        .rounded_full()
                        .border_1()
                        .border_color(with_alpha(accent, 0.65))
                        .p(px(9.0))
                        .child(
                            div()
                                .size_full()
                                .rounded_full()
                                .border_1()
                                .border_color(accent)
                                .p(px(4.0))
                                .child(picture(scene, ObjectFit::Contain, true)),
                        );
                    if split {
                        vn_stage = vn_stage.child(
                            div()
                                .size_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .gap(px(38.0))
                                .child(col)
                                .child(gate),
                        );
                    } else {
                        vn_stage = vn_stage
                            .child(div().flex_1().min_h_0().flex().items_center().child(gate))
                            .child(col);
                    }
                } else {
                    vn_stage = vn_stage.child(col);
                }
            }

            div().w_full().h_full().child(vn_stage)
        }
    };

    let can_prev = ch_idx > 0 || page_idx > 0;
    let can_next = ch_idx + 1 < total_chapters || page_idx + 1 < total_pages;
    let (left_delta, right_delta, left_ok, right_ok) = if is_vertical {
        (1isize, -1isize, can_next, can_prev)
    } else {
        (-1isize, 1isize, can_prev, can_next)
    };

    div()
        .id("reader-stage-wheel")
        .flex_1()
        .min_h_0()
        .w_full()
        .when(app.reader_layout != ReaderLayoutMode::VisualNovel, |d| {
            d.px(px(14.0)).py(px(8.0)).gap(px(8.0))
        })
        .flex()
        .items_center()
        .justify_center()
        .on_scroll_wheel(cx.listener(|this, ev: &ScrollWheelEvent, _, cx| {
            if this.reader_layout == ReaderLayoutMode::ContinuousScroll {
                this.sync_continuous_scroll_chars(true);
                return;
            }
            if !this.reader_prefs.mouse_wheel {
                return;
            }
            let now = Instant::now();
            if now.duration_since(this.reader_last_wheel_turn) < Duration::from_millis(160) {
                return;
            }
            let dy = match ev.delta {
                ScrollDelta::Lines(p) => p.y,
                ScrollDelta::Pixels(p) => f32::from(p.y) / 40.0,
            };
            if dy < -0.2 {
                this.reader_last_wheel_turn = now;
                if this.reader_layout == ReaderLayoutMode::VisualNovel {
                    this.vn_advance(cx);
                } else {
                    this.step_reader_page(1, cx);
                }
            } else if dy > 0.2 {
                this.reader_last_wheel_turn = now;
                if this.reader_layout == ReaderLayoutMode::VisualNovel {
                    this.vn_card_hidden = false;
                }
                this.step_reader_page(-1, cx);
            }
        }))
        .child(
            div()
                .id("reader-left-margin")
                .h_full()
                .flex()
                .items_center()
                .when(
                    matches!(
                        app.reader_layout,
                        ReaderLayoutMode::VisualNovel | ReaderLayoutMode::ContinuousScroll
                    ),
                    |d| d.hidden(),
                )
                .when(
                    app.reader_prefs.click_margins
                        && app.reader_layout != ReaderLayoutMode::ContinuousScroll
                        && left_ok,
                    |d| {
                        d.cursor(CursorStyle::PointingHand).on_click(cx.listener(
                            move |this, _, _, cx| {
                                if this.popup_dismissed_at.elapsed() < Duration::from_millis(250) {
                                    return;
                                }
                                if this.reader_layout == ReaderLayoutMode::VisualNovel {
                                    if left_delta > 0 {
                                        this.vn_advance(cx);
                                    } else {
                                        this.vn_card_hidden = false;
                                        this.step_reader_page(-1, cx);
                                    }
                                } else {
                                    this.step_reader_page(left_delta, cx);
                                }
                            },
                        ))
                    },
                )
                .child(nav_arrow(
                    "reader-left-arrow",
                    Icon::Previous,
                    left_ok,
                    left_delta,
                )),
        )
        .child(
            div()
                .flex_1()
                .h_full()
                .min_h_0()
                .flex()
                .items_center()
                .justify_center()
                .child(sheet),
        )
        .child(
            div()
                .id("reader-right-margin")
                .h_full()
                .flex()
                .items_center()
                .when(
                    matches!(
                        app.reader_layout,
                        ReaderLayoutMode::VisualNovel | ReaderLayoutMode::ContinuousScroll
                    ),
                    |d| d.hidden(),
                )
                .when(
                    app.reader_prefs.click_margins
                        && app.reader_layout != ReaderLayoutMode::ContinuousScroll
                        && right_ok,
                    |d| {
                        d.cursor(CursorStyle::PointingHand).on_click(cx.listener(
                            move |this, _, _, cx| {
                                if this.popup_dismissed_at.elapsed() < Duration::from_millis(250) {
                                    return;
                                }
                                if this.reader_layout == ReaderLayoutMode::VisualNovel {
                                    if right_delta > 0 {
                                        this.vn_advance(cx);
                                    } else {
                                        this.vn_card_hidden = false;
                                        this.step_reader_page(-1, cx);
                                    }
                                } else {
                                    this.step_reader_page(right_delta, cx);
                                }
                            },
                        ))
                    },
                )
                .child(nav_arrow(
                    "reader-right-arrow",
                    Icon::Next,
                    right_ok,
                    right_delta,
                )),
        )
}

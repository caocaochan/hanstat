//! Full GPUI Reader:
//! - Dynamic `ReaderChrome` across 11 built-in palettes
//! - 1-Page, 2-Page Spread (with spine gutter), Traditional `vertical-rl`, and Visual Novel modes
//! - Character-level `WrappedLine` Shift-hover Yomitan lookup anchored above/below the word
//! - Word-status underlines (`Off | Unknown | Anki status`) in the active reader theme's colours
//! - Slide-out `Ctrl+F` in-book search drawer with page highlights & Return-to-reading-place pill
//! - Slide-in Contents Drawer (`Chapters | Bookmarks | Passages`) & live Reading Stats popover

use crate::app::{
    AaTab, AboutTab, ActiveModal, NOTE_CHAPTER, PopupAnkiState, PopupEdges, PopupResizeDrag,
    ReaderContextMenu, ReaderLayoutMode, ReaderSelection, ReaderTranslation, Route, SettingsPage,
    WordKnownState, YeduApp, format_update_tag,
};
use crate::charts::progress_ring;
use crate::components::{
    ButtonVariant, button, divider_h, divider_v, pill_badge, pill_shell, section_bar,
    segmented_item, segmented_track, tip, toggle_switch,
};
use crate::dict_popup::{ActiveLookup, LookupModifier};
use crate::fonts::{
    ReaderFontSlot, active_body_slot, active_reader_font, active_reader_font_for_script,
    active_reader_weight, active_reader_weight_for_script, chosen_slot_font_name,
    default_font_for_slot, font_preview_sample, resolve_slot_gpui_font_for_script,
    slot_pref_for_script, weight_name,
};
use crate::gloss::{GlossLineKind, GlossPill, GlossSpan, GlossTone};
use crate::icons::{FONT_UI, Icon, icon};
use crate::motion;
use crate::popup_select::{PopupPiece, PopupTextHit, PopupTextPos, copied_text, selected_bytes};
use crate::reader_state::{
    ContentsTab, FuriganaMode, PageItem, PageLines, PageSlice, WordHighlightMode, WordMark,
    compute_para_ruby, compute_word_marks, find_search_byte_ranges_for_lang, marks_in_slice,
    range_in_slice, resolved_paragraph_gap,
};
use crate::search_panel::{MatchRects, SearchPanel};
use crate::store::{
    ChapterBlock, EmphasisSpan, InlineCssSpan, ParaAlign, ParaLink, RubySpan, fmt_duration, fmt_int,
};
use crate::theme::{READER_THEMES, ReaderTheme, ReaderThemeGpui, YeduTheme, hex, with_alpha};
use crate::typography::{
    StyledTextSpan, TypesetParagraph, TypographyOpts, typeset_lines_cached,
    typeset_paragraph_cached,
};
use crate::vn::{VnGrouping, VnPlacement, VnSlideKind, VnStyle};
use gpui::{
    AnimationExt, AnyElement, App, AvailableSpace, Bounds, Context, CursorStyle, Decorations, Div,
    Element, ElementId, Entity, FontStyle, FontWeight, GlobalElementId, HighlightStyle, Hitbox,
    HitboxBehavior, Hsla, InspectorElementId, IntoElement, LayoutId, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, ObjectFit, Pixels, ScrollDelta, ScrollWheelEvent, SharedString,
    Stateful, Style, StyledText, TextLayout, Window, WindowControlArea, WindowControls, div, fill,
    font, img, linear_color_stop, linear_gradient, point, prelude::*, px, size,
};
use hanstat::anki::Status;
use hanstat::reading_stats as rs;
use hanstat_reading_core::lang::{CountUnit, Lang};
use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

mod appearance;
mod bars;
mod drawers;
mod items;
mod lookup;
pub(crate) mod measure;
mod menus;
pub(crate) mod paragraph;
mod popovers;
mod popup;
pub(crate) mod popup_row;
mod presets;
mod spoiler;
mod stage;
mod tts;
mod vertical;

use appearance::*;
pub use bars::*;
use drawers::*;
pub use lookup::*;
use menus::*;
use paragraph::*;
use popovers::*;
pub use popup::*;
use popup_row::*;
use presets::*;
use spoiler::*;
use stage::*;
use tts::*;
use vertical::*;

struct ReaderUnitLabels {
    short: &'static str,
    speed: &'static str,
    session_chip: &'static str,
    speed_chip: &'static str,
    chapter_chip: &'static str,
    book_chip: &'static str,
}

fn reader_unit_labels(lang: Lang) -> ReaderUnitLabels {
    match lang.spec().count_unit {
        CountUnit::Words => ReaderUnitLabels {
            short: "w",
            speed: "wpm",
            session_chip: "Session words",
            speed_chip: "Speed (wpm)",
            chapter_chip: "Ch. words",
            book_chip: "Book words",
        },
        CountUnit::Syllables => ReaderUnitLabels {
            short: "syl",
            speed: "spm",
            session_chip: "Session syl",
            speed_chip: "Speed (spm)",
            chapter_chip: "Ch. syl",
            book_chip: "Book syl",
        },
        CountUnit::Han | CountUnit::KanaKanji => ReaderUnitLabels {
            short: "ch",
            speed: "cpm",
            session_chip: "Session chars",
            speed_chip: "Speed (cpm)",
            chapter_chip: "Ch. chars",
            book_chip: "Book chars",
        },
    }
}

/// The earlier vocabulary this book is shown with, if any.
fn then<'a>(app: &'a YeduApp, book: &str) -> Option<&'a crate::reader_state::ReaderThen> {
    app.reader_then.as_ref().filter(|t| t.book == book)
}

pub fn render_reader(app: &mut YeduApp, window: &mut Window, cx: &mut Context<YeduApp>) -> Div {
    let rth_owned = app.effective_reader_theme();
    let rth = &rth_owned;
    let app_th = YeduTheme::for_reader_theme(rth, app.store.settings.text_scale());
    let reduce = app.reduce_motion;

    let viewport = window.viewport_size();
    app.ensure_reader_pages(viewport, window, cx);
    if app.reader_layout == ReaderLayoutMode::VisualNovel {
        app.ensure_vn_slides();
        app.prepare_vn_art(cx);
        if app.reader_aa_open {
            app.prepare_vn_previews(cx);
        }
    }

    let Some(mut open) = app.store.open_book.clone() else {
        return div()
            .flex_1()
            .size_full()
            .bg(rth.desk())
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .p(px(28.0))
                    .rounded(px(14.0))
                    .bg(rth.page())
                    .border_1()
                    .border_color(rth.border())
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(12.0))
                    .child(
                        div()
                            .text_size(gpui::rems(1.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rth.text())
                            .child("No book open in the Reader"),
                    )
                    .child(
                        button(
                            "reader-empty-home",
                            "Return to Home",
                            Some(Icon::Back),
                            ButtonVariant::Primary,
                            false,
                            &app_th,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.navigate(Route::Home, cx);
                        })),
                    ),
            );
    };

    let ch_idx = open
        .current_chapter
        .min(open.chapters.len().saturating_sub(1));
    let total_chapters = open.chapters.len().max(1);
    let pages = Arc::clone(&app.reader_pages_cache);

    let total_pages = match app.reader_layout {
        ReaderLayoutMode::VisualNovel => app.vn_slides_cache.len().max(1),
        ReaderLayoutMode::Vertical => {
            let vh = f32::from(viewport.height).max(520.0);
            let mscale = app.reader_prefs.margins.clamp(0.6, 1.6);
            let pad_x = (40.0 * mscale).round();
            let pad_y = (22.0 * mscale).round();
            let col_chars = (((vh - 140.0 - pad_y * 2.0) / (app.reader_font_size * 1.12)).floor()
                as usize)
                .clamp(3, 48);
            let knowledge = app.knowledge_of(open.lang).map(|k| &**k);
            let (cell_w, _, row_step, col_gap) =
                VerticalPageElement::cell_metrics(app.reader_font_size, app.reader_line_height);
            let (knowledge, highlight_mode) = match then(app, &open.id) {
                Some(t) => (Some(&*t.knowledge), WordHighlightMode::UnknownOnly),
                None => (knowledge, app.reader_word_highlights),
            };
            measure_vertical(
                &SharedString::from(active_reader_font(
                    &app.reader_prefs,
                    &app.reader_fonts,
                    open.lang,
                )),
                FontWeight(
                    active_reader_weight(&app.reader_prefs, &app.reader_fonts, open.lang) as f32,
                ),
                app.reader_font_size,
                row_step,
                open.lang,
                window,
            );
            let col_step = (cell_w + col_gap).max(16.0);
            let avail_w =
                ((f32::from(viewport.width) - 120.0).min(1220.0) - pad_x * 2.0).max(200.0);
            let cols_per_page = (avail_w / col_step).floor().max(1.0) as usize;
            let all_cols = cached_vertical_columns(
                &open.id,
                ch_idx,
                &open.chapters[ch_idx],
                col_chars,
                cols_per_page,
                knowledge,
                &app.reader_names(open.lang),
                highlight_mode,
                open.lang,
                app.store.known.match_word_forms,
                VerticalTypo::of(app),
            );
            let cols = all_cols.len();
            let mut v_total = cols.div_ceil(cols_per_page).max(1);
            // The End of Book card goes left of the last column; with no room
            // there, the book gets an end page of its own.
            if ch_idx + 1 >= total_chapters
                && vertical_end_room(cols, cols_per_page, col_step).is_none()
            {
                v_total += 1;
            }
            app.last_vertical_key = Some((open.id.clone(), ch_idx));
            app.last_vertical_total_pages = v_total;
            app.last_vertical_para_pages.clear();
            app.last_vertical_para_byte_pages.clear();
            let mut seen_para: Option<usize> = None;
            for (ci, col) in all_cols.iter().enumerate() {
                let pg = ci / cols_per_page;
                for cell in col.iter().filter(|c| {
                    c.para_idx != VERT_HEADING
                        && c.para_idx != VERT_RULE
                        && c.para_idx != VERT_IMAGE
                }) {
                    if seen_para != Some(cell.para_idx) {
                        seen_para = Some(cell.para_idx);
                        app.last_vertical_para_pages.push((cell.para_idx, pg));
                    }
                    if let Some(cb) = VerticalPageElement::cell_byte_range(cell) {
                        if let Some((lp, lr, lpg)) = app.last_vertical_para_byte_pages.last_mut()
                            && *lp == cell.para_idx
                            && *lpg == pg
                        {
                            lr.start = lr.start.min(cb.start);
                            lr.end = lr.end.max(cb.end);
                        } else {
                            app.last_vertical_para_byte_pages
                                .push((cell.para_idx, cb, pg));
                        }
                    }
                }
            }
            if let Some(source) = open.pending_place
                && app.reader_pending_search_jump.is_none()
            {
                let (p_idx, b_off) = open.chapters[ch_idx].para_and_byte_for_source(source);
                app.reader_pending_search_jump = Some(crate::app::PendingSearchJump {
                    chapter: ch_idx,
                    para_idx: p_idx,
                    byte_offset: b_off,
                });
                if let Some(ob) = &mut app.store.open_book {
                    ob.take_pending_place();
                }
                open.pending_place = None;
            }
            // The pages have another size now: stay at the same words.
            let measure = [cols, cols_per_page, col_chars];
            let mut kept = app.page_place.take().filter(|p| {
                p.is_shown(
                    &open.id,
                    ch_idx,
                    ReaderLayoutMode::Vertical,
                    open.current_page,
                )
            });
            if app.reader_pending_search_jump.is_some() {
                kept = None;
            } else if let Some(place) = &kept
                && place.measure != measure
            {
                app.reader_pending_search_jump = Some(crate::app::PendingSearchJump {
                    chapter: ch_idx,
                    para_idx: place.at.0,
                    byte_offset: place.at.1,
                });
            }
            if let Some(jump) = app.reader_pending_search_jump
                && jump.chapter == ch_idx
            {
                app.reader_pending_search_jump = None;
                let mut fallback_col: Option<usize> = None;
                let mut exact_col: Option<usize> = None;
                for (ci, col) in all_cols.iter().enumerate() {
                    for cell in col {
                        if cell.para_idx == jump.para_idx {
                            if fallback_col.is_none() {
                                fallback_col = Some(ci);
                            }
                            if cell.byte_off.is_some_and(|b| b >= jump.byte_offset) {
                                exact_col = Some(ci);
                                break;
                            }
                        }
                    }
                    if exact_col.is_some() {
                        break;
                    }
                }
                let target_page = exact_col.or(fallback_col).unwrap_or(0) / cols_per_page;
                if let Some(ob) = &mut app.store.open_book {
                    ob.current_page = target_page;
                }
                open.current_page = target_page;
            }
            let page = open.current_page;
            let at = kept.map(|p| p.at).or_else(|| {
                app.last_vertical_para_byte_pages
                    .iter()
                    .find(|(_, _, pg)| *pg == page)
                    .map(|(para, bytes, _)| (*para, bytes.start))
            });
            app.page_place = at.map(|at| crate::reader_state::PagePlace {
                book: open.id.clone(),
                chapter: ch_idx,
                layout: ReaderLayoutMode::Vertical,
                page,
                at,
                measure,
            });
            v_total
        }
        ReaderLayoutMode::ContinuousScroll => 1,
        ReaderLayoutMode::SinglePage | ReaderLayoutMode::TwoPageSpread => pages.len().max(1),
    };

    let page_idx = if open.current_page >= total_pages {
        let last = if app.reader_layout == ReaderLayoutMode::TwoPageSpread && total_pages >= 2 {
            total_pages - 1 - ((total_pages - 1) % 2)
        } else {
            total_pages - 1
        };
        if let Some(ob) = &mut app.store.open_book {
            ob.current_page = last;
        }
        open.current_page = last;
        app.save_reading_position();
        last
    } else {
        open.current_page
    };

    let chapter = &open.chapters[ch_idx];
    let is_bookmarked = app.bookmarks.is_bookmarked(&open.id, ch_idx);

    let book_total_chars: u64 = open.book_total_chars().max(1);
    let chars_before_chapter: u64 = open.chars_before_chapter(ch_idx);
    let ch_total_chars: u64 = match app.reader_layout {
        ReaderLayoutMode::VisualNovel => app
            .vn_slides_cache
            .last()
            .map(|s| s.chars_before + s.chars_on_slide)
            .filter(|&n| n > 0)
            .unwrap_or(chapter.char_count as u64),
        ReaderLayoutMode::SinglePage | ReaderLayoutMode::TwoPageSpread => pages
            .last()
            .map(|p| p.chars_before + p.chars_on_page)
            .filter(|&n| n > 0)
            .unwrap_or(chapter.char_count as u64),
        _ => chapter.char_count as u64,
    }
    .max(1);
    let last_visible_page = if app.reader_layout == ReaderLayoutMode::TwoPageSpread {
        (page_idx + 1).min(total_pages - 1)
    } else {
        page_idx
    };
    let ch_through_chars: u64 = match app.reader_layout {
        ReaderLayoutMode::SinglePage | ReaderLayoutMode::TwoPageSpread => pages
            .get(last_visible_page)
            .map(|p| p.chars_before + p.chars_on_page)
            .unwrap_or(ch_total_chars),
        ReaderLayoutMode::VisualNovel => app
            .vn_slides_cache
            .get(last_visible_page)
            .map(|s| s.chars_before + s.chars_on_slide)
            .unwrap_or(ch_total_chars),
        ReaderLayoutMode::ContinuousScroll => {
            if let Some((_, ls)) = &app.reader_scroll_list {
                let top_item = ls.logical_scroll_top().item_ix;
                let block_ix = top_item.saturating_sub(1);
                let through = chapter.counted_through_blocks(block_ix + 6);
                if top_item + 2 >= ls.item_count() {
                    ch_total_chars
                } else {
                    through.min(ch_total_chars)
                }
            } else {
                0
            }
        }
        ReaderLayoutMode::Vertical => crate::place::vertical_through(
            chapter,
            &app.last_vertical_para_byte_pages,
            page_idx,
            total_pages,
        ),
    }
    .min(ch_total_chars);

    let ch_rem_chars = ch_total_chars.saturating_sub(ch_through_chars);
    let book_through_chars = (chars_before_chapter + ch_through_chars).min(book_total_chars);
    let book_rem_chars = book_total_chars.saturating_sub(book_through_chars);
    let book_pct = (book_through_chars as f64 / book_total_chars as f64) * 100.0;
    let ch_pct = (ch_through_chars as f64 / ch_total_chars as f64) * 100.0;

    let cpm = app
        .store
        .settings
        .effective_cpm_of(open.lang, rs::measured_now_of(open.lang));
    let ch_secs_left = (ch_rem_chars as f64 / cpm) * 60.0;
    let book_secs_left = (book_rem_chars as f64 / cpm) * 60.0;

    let linux_csd = cfg!(target_os = "linux")
        && matches!(window.window_decorations(), Decorations::Client { .. });
    let any_reader_overlay = app.reader_contents_open
        || app.reader_search_open
        || app.reader_stats_open
        || app.reader_aa_open
        || app.reader_tts_open
        || app.reader_more_open;
    let show_top_bar =
        !app.reader_prefs.autohide_bar || app.reader_bar_hovered || any_reader_overlay;

    let top_bar = show_top_bar.then(|| {
        render_reader_bar(
            app,
            &open.title,
            window.viewport_size().width,
            book_pct as f32,
            is_bookmarked,
            window.is_fullscreen(),
            window.is_maximized(),
            linux_csd,
            window.window_controls(),
            rth,
            &app_th,
            cx,
        )
    });
    let scroll_list_state = if app.reader_layout == ReaderLayoutMode::ContinuousScroll {
        let item_count = chapter.blocks.len() + 2; // 0: chapter title, 1..=N: blocks, N+1: prev/next footer
        let key = (open.id.clone(), ch_idx, item_count);
        let needs_new = app
            .reader_scroll_list
            .as_ref()
            .is_none_or(|(k, _)| *k != key);
        if needs_new {
            let state = gpui::ListState::new(item_count, gpui::ListAlignment::Top, px(360.0));
            app.reader_scroll_list = Some((key, state));
        }
        if let Some(source) = open.pending_place
            && app.reader_pending_search_jump.is_none()
        {
            let (p_idx, b_off) = chapter.para_and_byte_for_source(source);
            if source > 0 {
                app.reader_pending_search_jump = Some(crate::app::PendingSearchJump {
                    chapter: ch_idx,
                    para_idx: p_idx,
                    byte_offset: b_off,
                });
            } else if let Some((_, state)) = &app.reader_scroll_list {
                // With the title and the headings above the first paragraph.
                state.scroll_to(gpui::ListOffset::default());
            }
            if let Some(ob) = &mut app.store.open_book {
                ob.take_pending_place();
            }
            open.pending_place = None;
        }
        if let Some(jump) = app.reader_pending_search_jump
            && jump.chapter == ch_idx
        {
            app.reader_pending_search_jump = None;
            if let Some(block_ix) = chapter.block_of_para(jump.para_idx)
                && let Some((_, state)) = app.reader_scroll_list.as_ref()
            {
                let target_ix = block_ix + 1;
                if app.reader_peek_return.is_none() {
                    app.reader_timer.seek_scroll(ch_idx, block_ix);
                }
                state.scroll_to(gpui::ListOffset {
                    item_ix: target_ix,
                    offset_in_item: px(0.0),
                });
            }
        }
        app.reader_scroll_list.as_ref().map(|(_, s)| s.clone())
    } else {
        None
    };

    if app.reader_layout == ReaderLayoutMode::VisualNovel {
        let scene = app
            .vn_slides_cache
            .get(page_idx)
            .and_then(|slide| {
                let path = match &slide.kind {
                    VnSlideKind::Image(path) => Some(path.as_str()),
                    _ if app.vn_background() == "chapter" => slide.scene_image.as_deref(),
                    _ => None,
                };
                path.and_then(|p| open.images.get(p)).map(|a| a.0.clone())
            })
            .or_else(|| app.vn_art.image.clone());
        let gate = app
            .vn_slides_cache
            .get(page_idx)
            .filter(|s| {
                scene.is_some()
                    && app.reader_prefs.vn.style == VnStyle::MoonGate
                    && !app.vn_card_hidden
                    && s.text().is_some()
            })
            .map(|slide| {
                let key = match (app.vn_background(), slide.scene_image.as_deref()) {
                    ("chapter", Some(path)) if open.images.contains_key(path) => {
                        format!("{}:chapter:{path}", open.id)
                    }
                    ("chapter", _) => format!("{}:moon", open.id),
                    (id, _) => format!("{}:{id}", open.id),
                };
                let position = app
                    .reader_prefs
                    .vn
                    .gate_positions
                    .get(&key)
                    .copied()
                    .unwrap_or(0.5);
                (key, position)
            });
        if let Some(retired) = app.vn_art.switch(
            &open.id,
            ch_idx,
            scene,
            gate,
            app.reader_prefs.vn.transitions && !reduce,
        ) {
            let _ = window.drop_image(retired);
        }
    }
    app.reader_search_rects.borrow_mut().clear();
    let stage = render_stage(
        app,
        &open,
        chapter,
        &pages,
        scroll_list_state,
        ch_idx,
        total_chapters,
        page_idx,
        total_pages,
        viewport,
        rth,
        cx,
    );

    let footer = render_reader_footer(
        app,
        ch_idx,
        total_chapters,
        page_idx,
        last_visible_page,
        total_pages,
        ch_pct,
        book_pct,
        ch_through_chars,
        ch_total_chars,
        book_through_chars,
        book_total_chars,
        ch_secs_left,
        book_secs_left,
        rth,
        &app_th,
        cx,
    );

    let mut root = div()
        .relative()
        .flex_1()
        .size_full()
        .flex()
        .flex_col()
        .bg(rth.desk())
        .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _, cx| {
            if this.vn_art.dragging() {
                if ev.pressed_button == Some(MouseButton::Left) {
                    this.vn_art.pan(ev.position);
                    cx.notify();
                } else {
                    this.finish_gate_drag(cx);
                }
            }
        }))
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(|this, _, _, cx| {
                if this.reader_selecting {
                    this.reader_selecting = false;
                    cx.notify();
                }
            }),
        )
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, _, cx| {
                let mut changed = false;
                if this.reader_context_menu.take().is_some() {
                    changed = true;
                }
                if this.close_all_popups() {
                    this.popup_dismissed_at = Instant::now();
                    changed = true;
                }
                let had_overlay = this.reader_aa_open
                    || this.reader_more_open
                    || this.reader_stats_open
                    || this.reader_tts_open
                    || this.reader_contents_open
                    || this.reader_translation.is_some()
                    || this.reader_footnote.is_some()
                    || (this.reader_search_open && !this.reader_prefs.search_keep_open);
                if had_overlay {
                    this.reader_aa_open = false;
                    this.reader_more_open = false;
                    this.reader_stats_open = false;
                    this.reader_tts_open = false;
                    this.reader_contents_open = false;
                    this.reader_font_dropdown = None;
                    this.reader_translation = None;
                    this.reader_footnote = None;
                    if !this.reader_prefs.search_keep_open {
                        this.reader_search_open = false;
                    }
                    changed = true;
                }
                if changed {
                    cx.notify();
                }
            }),
        )
        // Painted first, so its bubble-phase listener runs after the text's own
        // handlers have recorded whether the pointer is on text.
        .child({
            let ent = cx.entity();
            gpui::canvas(
                |_, _, _| (),
                move |_, _, window: &mut Window, _| {
                    let ent = ent.clone();
                    window.on_mouse_event(move |ev: &MouseMoveEvent, phase, _, cx| {
                        if phase != gpui::DispatchPhase::Bubble {
                            return;
                        }
                        ent.update(cx, |this, cx| this.reader_pointer_moved(ev.position, cx));
                    });
                },
            )
            .absolute()
            .size_0()
        })
        .when_some(top_bar, |d, bar| d.child(bar))
        .when_some(app.tts.last_error(), |d, err| {
            d.child(
                div()
                    .w_full()
                    .px(px(18.0))
                    .py(px(7.0))
                    .bg(with_alpha(app_th.red, 0.16))
                    .border_b_1()
                    .border_color(with_alpha(app_th.red, 0.35))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .text_size(gpui::rems(12.0 / 16.0))
                            .text_color(app_th.red_ink)
                            .child(icon(Icon::Error, 14.0, false, app_th.red_ink))
                            .child(err),
                    )
                    .child(
                        div()
                            .id("tts-err-dismiss")
                            .cursor(CursorStyle::PointingHand)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.tts.clear_error();
                                cx.notify();
                            }))
                            .child(icon(Icon::Close, 13.0, false, app_th.red_ink)),
                    ),
            )
        })
        .child(stage)
        .child(footer);

    if let Some(fn_card) = app.reader_footnote.clone() {
        let fn_spine = fn_card.spine;
        let fn_frag = fn_card.fragment.clone();
        let can_jump = fn_card.can_jump;
        let text = items::Painter::of_note(
            app,
            &open,
            rth,
            Arc::clone(&fn_card.view),
            NOTE_CARD_W - 34.0,
            cx.entity(),
        );
        root = root.child(
            div()
                .id("reader-footnote-card")
                .occlude()
                .absolute()
                .bottom(px(28.0))
                .left(px(0.0))
                .right(px(0.0))
                .flex()
                .justify_center()
                .px(px(20.0))
                .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.reader_context_menu = None;
                        this.close_all_popups();
                        cx.notify();
                    }),
                )
                .child(
                    div()
                        .w(app_th.sz(NOTE_CARD_W))
                        .max_w_full()
                        .max_h(app_th.sz(320.0))
                        .p(px(16.0))
                        .rounded(px(14.0))
                        .bg(rth.page())
                        .border_1()
                        .border_color(rth.border())
                        .shadow(app_th.popover_shadow())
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
                                        .text_size(gpui::rems(12.5 / 16.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rth.muted())
                                        .child("Note"),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(8.0))
                                        .when(can_jump, |d| {
                                            let frag = fn_frag.clone();
                                            d.child(
                                                div()
                                                    .id("reader-footnote-jump")
                                                    .px(px(10.0))
                                                    .py(px(4.0))
                                                    .rounded(px(6.0))
                                                    .bg(with_alpha(rth.accent(), 0.14))
                                                    .text_size(gpui::rems(12.0 / 16.0))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(rth.accent())
                                                    .cursor(CursorStyle::PointingHand)
                                                    .hover(|s| s.bg(with_alpha(rth.accent(), 0.22)))
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.jump_to_epub_link(
                                                            Some(fn_spine),
                                                            frag.as_deref(),
                                                            None,
                                                            cx,
                                                        );
                                                    }))
                                                    .child("Go to note"),
                                            )
                                        })
                                        .child(
                                            div()
                                                .id("reader-footnote-close")
                                                .p(px(4.0))
                                                .rounded(px(6.0))
                                                .cursor(CursorStyle::PointingHand)
                                                .hover(|s| s.bg(with_alpha(rth.muted(), 0.14)))
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.reader_footnote = None;
                                                    cx.notify();
                                                }))
                                                .child(icon(Icon::Close, 14.0, false, rth.muted())),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .id("reader-footnote-body")
                                .flex_1()
                                .min_h_0()
                                .overflow_y_scroll()
                                .children((0..fn_card.view.blocks.len()).map(|i| text.block(i))),
                        ),
                ),
        );
    }

    // Below every panel and menu: the popup belongs to the text of the page or a note and
    // must not cover the right-click menu or the panels opened over the page.
    if app.active_lookup.is_some() {
        root = root.child(app.dict_popup_view.clone());
    }

    if app.reader_contents_open {
        root = root.child(render_contents_drawer(
            app, &open, ch_idx, rth, &app_th, reduce, window, cx,
        ));
    }

    if app.reader_search_open {
        // After the page, which says where it painted the match.
        let ent = cx.entity();
        let drawer = app_th.sz(SEARCH_DRAWER_W);
        root = root.child(
            gpui::canvas(
                |_, _, _| (),
                move |page, _, _, cx| crate::search_panel::place(&ent, page, drawer, cx),
            )
            .absolute()
            .top(app_th.sz(44.0))
            .bottom(app_th.sz(32.0))
            .left_0()
            .right_0(),
        );
        root = root.child(render_search_drawer(
            app, &open, rth, &app_th, reduce, window, cx,
        ));
    }

    if app.reader_stats_open {
        root = root.child(render_stats_popover(
            app, &open, window, linux_csd, rth, &app_th, reduce, cx,
        ));
    }

    if app.reader_aa_open {
        root = root.child(render_aa_popover(
            app,
            window,
            window.viewport_size(),
            linux_csd,
            rth,
            &app_th,
            reduce,
            cx,
        ));
    }

    if app.reader_tts_open {
        root = root.child(render_tts_popover(
            app, window, linux_csd, rth, &app_th, reduce, cx,
        ));
    }

    if app.tts.is_active() {
        root = root.child(render_tts_mini_bar(app, rth, &app_th, cx));
    }

    if let Some(ret) = app.review.return_to.clone() {
        root = root.child(render_review_return_bar(&ret, rth, &app_th, cx));
    }

    if app.reader_more_open {
        root = root.child(render_more_popover(
            app,
            &open,
            &chapter.label,
            chapter.paragraphs.first().map(String::as_str).unwrap_or(""),
            ch_idx,
            is_bookmarked,
            linux_csd,
            rth,
            &app_th,
            reduce,
            cx,
        ));
    }

    if app.reader_layout == ReaderLayoutMode::VisualNovel && app.vn_backlog_open {
        root = root.child(render_vn_backlog_drawer(
            app, page_idx, window, rth, &app_th, reduce, cx,
        ));
    }

    if let Some(ctx_menu) = app.reader_context_menu.clone() {
        root = root.child(render_reader_context_menu(
            &ctx_menu,
            &open,
            ch_idx,
            window.viewport_size(),
            app.store.settings.review,
            rth,
            &app_th,
            cx,
        ));
    }

    if let Some(tr) = app.reader_translation.clone() {
        root = root.child(render_translation_card(
            app,
            &tr,
            &open,
            window.viewport_size(),
            rth,
            &app_th,
            cx,
        ));
    }

    if let Some(ed) = app.reader_note_editor.clone() {
        root = root.child(render_note_editor_modal(app, &ed, rth, &app_th, window, cx));
    }

    if let Some(del) = app.reader_delete_confirm.clone() {
        root = root.child(render_delete_confirm_modal(
            app, &del, rth, &app_th, window, cx,
        ));
    }

    root
}

/// How wide the card with a note is, px.
const NOTE_CARD_W: f32 = 540.0;

use hanstat_reading_core::typeset::{RubyRun, place_ruby, ruby_size, split_ruby};

fn render_review_return_bar(
    ret: &crate::review_link::ReviewReturn,
    rth: &ReaderTheme,
    app_th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> impl IntoElement {
    let title = if ret.word.trim().is_empty() {
        "Card source".to_owned()
    } else {
        format!("Card: {}", ret.word)
    };
    div()
        .id("reader-review-return-bar")
        .occlude()
        .absolute()
        .bottom(px(20.0))
        .left(px(0.0))
        .right(px(0.0))
        .flex()
        .justify_center()
        .px(px(20.0))
        .child(
            div()
                .w(app_th.sz(540.0))
                .max_w_full()
                .px(px(18.0))
                .py(px(12.0))
                .rounded(px(14.0))
                .bg(rth.page())
                .border_1()
                .border_color(with_alpha(rth.accent(), 0.45))
                .shadow(app_th.popover_shadow())
                .flex()
                .items_center()
                .justify_between()
                .gap(px(14.0))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap(px(12.0))
                        .child(icon(Icon::Review, 20.0, false, rth.accent()))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .text_size(gpui::rems(14.5 / 16.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rth.text())
                                        .truncate()
                                        .child(title),
                                )
                                .child(
                                    div()
                                        .text_size(gpui::rems(12.5 / 16.0))
                                        .text_color(rth.subtle())
                                        .truncate()
                                        .child("You are looking at where it came from."),
                                ),
                        ),
                )
                .child(
                    button(
                        "reader-back-to-review",
                        "Back to review",
                        Some(Icon::Back),
                        ButtonVariant::Primary,
                        false,
                        app_th,
                    )
                    .h(app_th.sz(36.0))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.return_to_review(cx);
                    })),
                ),
        )
}

fn render_end_of_book_banner(
    btn_id: &'static str,
    book_already_read: bool,
    rth: &ReaderTheme,
    top_margin: f32,
    on_finish: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> Div {
    div()
        .when(top_margin > 0.0, |d| d.mt(px(top_margin)))
        .p(px(14.0))
        .rounded(px(10.0))
        .bg(with_alpha(rth.accent(), if rth.dark { 0.14 } else { 0.10 }))
        .border_1()
        .border_color(with_alpha(rth.accent(), 0.35))
        .flex()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(
                    div()
                        .text_size(gpui::rems(13.0 / 16.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rth.text())
                        .child("End of Book"),
                )
                .child(
                    div()
                        .text_size(gpui::rems(11.5 / 16.0))
                        .text_color(rth.subtle())
                        .child(if book_already_read {
                            "Marked finished in your reading history."
                        } else {
                            "Record completion and update your reading stats."
                        }),
                ),
        )
        .child({
            let btn_fg = if rth.dark {
                hex(0x11111b)
            } else {
                hex(0xffffff)
            };
            div()
                .id(btn_id)
                .px(px(12.0))
                .py(px(6.0))
                .rounded(px(7.0))
                .bg(rth.accent())
                .cursor(CursorStyle::PointingHand)
                .flex()
                .items_center()
                .gap(px(5.0))
                .text_size(gpui::rems(12.0 / 16.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(btn_fg)
                .on_click(on_finish)
                .child(icon(
                    if book_already_read {
                        Icon::Complete
                    } else {
                        Icon::Confirm
                    },
                    13.0,
                    book_already_read,
                    btn_fg,
                ))
                .child(if book_already_read {
                    "Finished"
                } else {
                    "Mark Finished"
                })
        })
}

#[cfg(test)]
mod ruby_tests;

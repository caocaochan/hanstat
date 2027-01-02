//! Full Book Analysis view backed by the real `hanstat::analyze` pipeline
//! (LTP / Kiwi / Jieba + Anki coverage + Writing style + `discover` Name
//! Suggestions), live Words search & filter, 1-click `+ Mark known`, interactive
//! section checkboxes, and GPU charts.

use crate::app::{BookTab, Route, WordFilter, YeduApp};
use crate::charts::{
    BarChartScale, BarItem, CoverageCurveProps, bar_chart_interactive, coverage_curve, stacked_bar,
};
use crate::components::{
    ButtonVariant, CARD_INNER_RADIUS, book_cover, button, card, difficulty_pill, divider_h,
    icon_button, inline_banner, kicker, pill_badge, placeholder_message, popover_surface,
    progress_bar, rich_tip, segmented_item, segmented_track, sub_tab, tip, top_light,
};
use crate::icons::{Icon, icon};
use crate::stats_engine::FullBookAnalysis;
use crate::store::{book_fallback_accent, fmt_duration, fmt_int};
use crate::theme::{YeduTheme, with_alpha};
use crate::views::edit_book::{Whose, drop_label, pencil, takes_cover};
use gpui::{
    AnyElement, Context, CursorStyle, Div, FontWeight, SharedString, Window, div, prelude::*, px,
};
use hanstat::anki::{Difficulty, Status};

pub fn render_book(
    app: &mut YeduApp,
    window: &mut Window,
    cx: &mut Context<YeduApp>,
) -> AnyElement {
    let th = app.theme();
    let Some(open) = app.store.open_book.clone() else {
        let add_btn = button(
            "book-empty-open",
            "Add book from files…",
            Some(Icon::AddBooks),
            ButtonVariant::Primary,
            false,
            &th,
        )
        .on_click(cx.listener(|this, _, _, cx| {
            this.pick_and_open_book(cx);
        }))
        .into_any_element();
        return div()
            .flex_1()
            .size_full()
            .bg(th.mantle)
            .p(px(32.0))
            .flex()
            .items_center()
            .justify_center()
            .child(
                div().w_full().max_w(th.sz(540.0)).child(placeholder_message(
                    Icon::Reader,
                    "No book selected",
                    "Pick a book from Home or Library, or add an EPUB or TXT file to inspect its vocabulary.",
                    Some(add_btn),
                    &th,
                )),
            )
            .into_any_element();
    };

    let full = app
        .full_analysis
        .as_ref()
        .filter(|a| a.id == open.id)
        .cloned();
    let row = app.store.books.iter().find(|b| b.id == open.id).cloned();
    let cover_img = app.store.cover_for(&open.id).map(|c| c.image.clone());
    let author = app.store.author(&open.id).to_owned();
    let accent = book_fallback_accent(&open.id, &th);

    let known_pct = full
        .as_ref()
        .and_then(|a| a.report.anki.as_ref().map(|k| k.running_words.percent()))
        .or_else(|| row.as_ref().and_then(|r| r.known_pct));
    let style_score = full.as_ref().and_then(|a| a.style_score);
    let diff = known_pct.map(|p| {
        let off = if app.store.settings.writing_style {
            style_score
                .map(|sc| hanstat::style::target_offset(sc, app.store.settings.style_weight))
                .unwrap_or(0.0)
        } else {
            0.0
        };
        Difficulty::from_percent(p - off)
    });
    let seg_label = full
        .as_ref()
        .map(|a| a.report.segmenter.label().to_owned())
        .unwrap_or_else(|| {
            if app.book_analyzing {
                "Analysing…".to_owned()
            } else {
                "Preview".to_owned()
            }
        });
    let mut sub_parts = vec![open.lang.name().to_owned(), seg_label];
    if let Some(score) = full.as_ref().and_then(|a| a.style_score) {
        sub_parts.push(format!("Style {score:.1}"));
    }
    let subtitle_str = sub_parts.join(" · ");

    let latin = open.lang.is_latin();
    let vp_h = f32::from(window.viewport_size().height);
    let vp_w = f32::from(window.viewport_size().width);
    let pop_max_h = (vp_h - 210.0 * th.ui_scale).min(vp_h * 0.52).max(160.0);
    let pop_max_w = (vp_w - 32.0).max(200.0);
    let export_menu = app.book_export_open.then(|| {
        let mut menu = popover_surface(&th)
            .id("book-export-popover")
            .occlude()
            .absolute()
            .right(px(0.0))
            .top(th.sz(40.0))
            .min_w(th.sz(244.0))
            .max_w(px(pop_max_w))
            .max_h(px(pop_max_h))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(2.0))
            .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation());
        let item = |id: &'static str,
                    label: &'static str,
                    ic: Icon,
                    action: fn(&mut YeduApp, &mut Context<YeduApp>)| {
            button(id, label, Some(ic), ButtonVariant::Ghost, false, &th)
                .w_full()
                .justify_start()
                .h(th.sz(30.0))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.book_export_open = false;
                    action(this, cx);
                }))
        };
        if full.is_some() {
            menu = menu
                .child(item(
                    "bexp-png",
                    "Report PNG…",
                    Icon::Picture,
                    YeduApp::export_book_report_png,
                ))
                .child(item(
                    "bexp-wcsv",
                    "Words CSV…",
                    Icon::Words,
                    YeduApp::export_book_words_csv,
                ));
        }
        menu = menu
            .child(item(
                "bexp-saved-words",
                "Saved words CSV…",
                Icon::SaveWord,
                |app, cx| app.export_saved_words_csv(false, cx),
            ))
            .child(item(
                "bexp-master-words",
                "Master word list CSV…",
                Icon::WordList,
                |app, cx| app.export_saved_words_csv(true, cx),
            ));
        if full.is_some() {
            menu = menu
                .when(!latin, |menu| {
                    menu.child(item(
                        "bexp-ccsv",
                        "Characters CSV…",
                        Icon::Hanzi,
                        YeduApp::export_book_chars_csv,
                    ))
                })
                .child(item(
                    "bexp-json",
                    "Full JSON…",
                    Icon::Export,
                    YeduApp::export_book_json,
                ))
                .child(item(
                    "bexp-hbook",
                    "Audio Package (.hbook)…",
                    Icon::Audiobook,
                    |app, cx| app.export_book_hbook(true, cx),
                ))
                .child(item(
                    "bexp-mp3",
                    "Audiobook (.mp3 / .opus + .srt/.vtt)…",
                    Icon::Audiobook,
                    YeduApp::export_book_audiobook_mp3,
                ))
                .child(item(
                    "bexp-unk",
                    "Unknown words TXT…",
                    Icon::MarkUnknown,
                    YeduApp::export_book_unknown_txt,
                ))
                .child(item(
                    "bexp-tsv",
                    "Study list TSV…",
                    Icon::WordList,
                    YeduApp::export_book_study_list_tsv,
                ))
                .child(item(
                    "bexp-cpy",
                    "Copy unique words",
                    Icon::Copy,
                    YeduApp::copy_book_unique_words,
                ))
                .when(!latin, |menu| {
                    menu.child(item(
                        "bexp-cpy-chars",
                        "Copy unique characters",
                        Icon::Copy,
                        YeduApp::copy_book_unique_chars,
                    ))
                })
                .child(item(
                    "bexp-epub-copy",
                    "Save book copy (.epub/.txt)…",
                    Icon::SaveFile,
                    YeduApp::export_book_epub_copy,
                ));
        }
        menu
    });

    let more_menu = app.book_more_open.then(|| {
        let is_marked = row.as_ref().is_some_and(|r| r.marked_read);
        let mark_id = open.id.clone();
        let id_del = open.id.clone();
        let cur_seg = app.default_segmenter;
        let mut menu = popover_surface(&th)
            .id("book-more-popover")
            .occlude()
            .absolute()
            .right(px(0.0))
            .top(th.sz(40.0))
            .min_w(th.sz(246.0))
            .max_w(px(pop_max_w))
            .max_h(px(pop_max_h))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(3.0))
            .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                button(
                    "book-reanalyse-btn",
                    if app.book_analyzing {
                        "Analysing…"
                    } else {
                        "Reanalyse book"
                    },
                    Some(Icon::Refresh),
                    ButtonVariant::Ghost,
                    app.book_analyzing,
                    &th,
                )
                .w_full()
                .justify_start()
                .h(th.sz(30.0))
                .when(!app.book_analyzing, |b| {
                    b.on_click(cx.listener(|this, _, _, cx| {
                        this.book_more_open = false;
                        this.trigger_book_analysis(cx);
                    }))
                }),
            )
            .child(
                button(
                    "book-analysis-opts",
                    "Analysis options…",
                    Some(Icon::Settings),
                    ButtonVariant::Ghost,
                    false,
                    &th,
                )
                .w_full()
                .justify_start()
                .h(th.sz(30.0))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.book_more_open = false;
                    this.open_book_analysis_options(cx);
                })),
            )
            .child({
                let id = open.id.clone();
                let lang = open.lang;
                button(
                    "book-progress-goal",
                    "Set a reading goal…",
                    Some(Icon::Goal),
                    ButtonVariant::Ghost,
                    false,
                    &th,
                )
                .w_full()
                .justify_start()
                .h(th.sz(30.))
                .on_click(cx.listener(move |app, _, _, cx| {
                    app.book_more_open = false;
                    crate::views::progress::goals::book(app, id.clone(), lang, cx);
                }))
            })
            .child(
                button(
                    "book-vocab-history",
                    "Vocabulary history",
                    Some(Icon::WordHistory),
                    ButtonVariant::Ghost,
                    false,
                    &th,
                )
                .w_full()
                .justify_start()
                .h(th.sz(30.))
                .on_click(cx.listener(|app, _, _, cx| {
                    app.book_more_open = false;
                    if let Some(book) = &app.store.open_book {
                        crate::views::progress::vocabulary::open(app, book.lang, None, cx);
                    }
                })),
            )
            .children(
                [
                    ("Prepare to read", "Prepare", Icon::Goal),
                    ("Words from this book", "Transfer", Icon::Learned),
                    ("Compare rereads", "Rereads", Icon::Reread),
                ]
                .map(|(label, tab, symbol)| {
                    let (id, lang) = (open.id.clone(), open.lang);
                    button(tab, label, Some(symbol), ButtonVariant::Ghost, false, &th)
                        .w_full()
                        .justify_start()
                        .h(th.sz(30.))
                        .on_click(cx.listener(move |app, _, _, cx| {
                            app.book_more_open = false;
                            crate::views::progress::vocabulary::book(app, lang, tab, &id, cx);
                        }))
                }),
            )
            .child(
                button(
                    "book-mark-read",
                    if is_marked {
                        "Edit reading dates / Unmark…"
                    } else {
                        "Mark as read or started…"
                    },
                    Some(Icon::Complete),
                    ButtonVariant::Ghost,
                    false,
                    &th,
                )
                .w_full()
                .justify_start()
                .h(th.sz(30.0))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.book_more_open = false;
                    this.edit_reading_dates(&mark_id, cx);
                })),
            )
            .child({
                let id = open.id.clone();
                button(
                    "book-edit",
                    "Edit book…",
                    Some(Icon::Edit),
                    ButtonVariant::Ghost,
                    false,
                    &th,
                )
                .w_full()
                .justify_start()
                .h(th.sz(30.0))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.edit_book(&id, None, cx);
                }))
            })
            .child({
                let id = open.id.clone();
                button(
                    "book-replace",
                    "Replace file…",
                    Some(Icon::Refresh),
                    ButtonVariant::Ghost,
                    false,
                    &th,
                )
                .w_full()
                .justify_start()
                .h(th.sz(30.0))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.pick_replacement(&id, cx);
                }))
            });

        #[cfg(feature = "lastingtales")]
        {
            let lt_id = open.id.clone();
            let lt_path = open.path.clone();
            let summary = app.lt_book_summary(&lt_id);
            let lt_label = match summary {
                Some(s) => format!("LastingTales ({s})"),
                None => "LastingTales…".to_owned(),
            };
            menu = menu.child(
                button(
                    "book-lastingtales-btn",
                    "",
                    None,
                    ButtonVariant::Ghost,
                    false,
                    &th,
                )
                .w_full()
                .justify_start()
                .h(th.sz(30.0))
                .child(crate::lastingtales::lt_icon(14.5, th.subtext1))
                .child(lt_label)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.book_more_open = false;
                    this.lt_open_book(&lt_id, &lt_path, None, cx);
                })),
            );
        }

        if open.lang.is_zh() {
            menu = menu.child(divider_h(&th)).child(
                div()
                    .px(px(8.0))
                    .py(px(4.0))
                    .flex()
                    .flex_col()
                    .gap(px(5.0))
                    .child(kicker("SEGMENTER (GLOBAL DEFAULT)", th.muted))
                    .child(
                        segmented_track(&th)
                            .w_full()
                            .child(
                                segmented_item(
                                    "book-seg-auto",
                                    "Auto",
                                    cur_seg == hanstat::segment::SegmenterKind::Auto,
                                    &th,
                                )
                                .flex_1()
                                .justify_center()
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        if this.default_segmenter
                                            != hanstat::segment::SegmenterKind::Auto
                                        {
                                            this.default_segmenter =
                                                hanstat::segment::SegmenterKind::Auto;
                                            this.store
                                                .settings
                                                .set_segmenter_kind(this.default_segmenter);
                                            let _ = this.store.settings.save();
                                            this.book_more_open = false;
                                            this.trigger_book_analysis(cx);
                                        }
                                    },
                                )),
                            )
                            .child(
                                segmented_item(
                                    "book-seg-ltp",
                                    "LTP",
                                    cur_seg == hanstat::segment::SegmenterKind::Ltp,
                                    &th,
                                )
                                .flex_1()
                                .justify_center()
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        if this.default_segmenter
                                            != hanstat::segment::SegmenterKind::Ltp
                                        {
                                            this.default_segmenter =
                                                hanstat::segment::SegmenterKind::Ltp;
                                            this.store
                                                .settings
                                                .set_segmenter_kind(this.default_segmenter);
                                            let _ = this.store.settings.save();
                                            this.book_more_open = false;
                                            this.trigger_book_analysis(cx);
                                        }
                                    },
                                )),
                            )
                            .child(
                                segmented_item(
                                    "book-seg-jieba",
                                    "Jieba",
                                    cur_seg == hanstat::segment::SegmenterKind::Jieba,
                                    &th,
                                )
                                .flex_1()
                                .justify_center()
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        if this.default_segmenter
                                            != hanstat::segment::SegmenterKind::Jieba
                                        {
                                            this.default_segmenter =
                                                hanstat::segment::SegmenterKind::Jieba;
                                            this.store
                                                .settings
                                                .set_segmenter_kind(this.default_segmenter);
                                            let _ = this.store.settings.save();
                                            this.book_more_open = false;
                                            this.trigger_book_analysis(cx);
                                        }
                                    },
                                )),
                            ),
                    ),
            );
        }

        menu.child(divider_h(&th)).child(
            button(
                "book-delete-btn",
                "Delete from Library",
                Some(Icon::Delete),
                ButtonVariant::Danger,
                false,
                &th,
            )
            .w_full()
            .justify_start()
            .h(th.sz(30.0))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.book_more_open = false;
                this.request_remove_book_from_library(&id_del, cx);
            })),
        )
    });

    let header = div()
        .relative()
        .bg(th.card_bg)
        .border_1()
        .border_color(th.card_border)
        .rounded(px(14.0))
        .shadow(th.card_shadow())
        .child(top_light(CARD_INNER_RADIUS, th.card_top_highlight))
        .p(px(20.0))
        .flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(th.sz(16.0))
        .child(
            div()
                .flex_1()
                .min_w(th.sz(240.0))
                .overflow_hidden()
                .flex()
                .items_center()
                .gap(px(16.0))
                .child({
                    let group = gpui::SharedString::from("book-page-cover");
                    let id = open.id.clone();
                    div()
                        .id("book-page-cover")
                        .group(group.clone())
                        .relative()
                        .flex_none()
                        .cursor(CursorStyle::PointingHand)
                        .tooltip(tip("Edit book", th.dark))
                        .on_click(cx.listener(move |app, _, _, cx| app.edit_book(&id, None, cx)))
                        .child(book_cover(
                            &open.title,
                            cover_img,
                            accent,
                            56.0,
                            80.0,
                            false,
                            &th,
                        ))
                        .child(pencil(group, &th))
                        .child(drop_label("book-page".into(), "Set as cover", &th))
                })
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .min_w_0()
                        .child(
                            div()
                                .id("book-page-title")
                                .cursor(CursorStyle::PointingHand)
                                .tooltip(tip("Edit book", th.dark))
                                .on_click(cx.listener({
                                    let id = open.id.clone();
                                    move |app, _, _, cx| app.edit_book(&id, None, cx)
                                }))
                                .when_some(
                                    (open.lang.is_zh())
                                        .then(|| app.chinese_ui_font_family())
                                        .flatten(),
                                    |d, f| d.font_family(f),
                                )
                                .text_size(gpui::rems(20.0 / 16.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(th.text)
                                .truncate()
                                .child(open.title.clone()),
                        )
                        .when(!author.is_empty(), |d| {
                            d.child(
                                div()
                                    .text_size(gpui::rems(13.0 / 16.0))
                                    .text_color(th.subtext1)
                                    .truncate()
                                    .child(author),
                            )
                        })
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .text_size(gpui::rems(12.5 / 16.0))
                                        .text_color(th.muted)
                                        .child(subtitle_str),
                                )
                                .when_some(diff, |d, dv| d.child(difficulty_pill(dv, &th))),
                        ),
                ),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(th.sz(8.0))
                .child(
                    button(
                        "book-open-reader",
                        "Read",
                        Some(Icon::Reader),
                        ButtonVariant::Primary,
                        false,
                        &th,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.navigate(Route::Reader, cx);
                    })),
                )
                .when(app.store.settings.review, |row| {
                    let prep_id = open.id.clone();
                    let prep_ch = open.current_chapter;
                    row.child(
                        button(
                            "book-prepare-chapter",
                            "Prepare chapter",
                            Some(Icon::Review),
                            ButtonVariant::Secondary,
                            false,
                            &th,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.open_chapter_prepare(prep_id.clone(), prep_ch, cx);
                        })),
                    )
                })
                .child(
                    div()
                        .relative()
                        .child(
                            button(
                                "book-export-menu",
                                "Export",
                                Some(Icon::Export),
                                if app.book_export_open {
                                    ButtonVariant::Primary
                                } else {
                                    ButtonVariant::Secondary
                                },
                                false,
                                &th,
                            )
                            .child(icon(
                                if app.book_export_open {
                                    Icon::Collapse
                                } else {
                                    Icon::Expand
                                },
                                11.5,
                                false,
                                if app.book_export_open {
                                    th.on_accent
                                } else {
                                    th.text
                                },
                            ))
                            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                                cx.stop_propagation()
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                let next = !this.book_export_open;
                                this.book_more_open = false;
                                this.book_export_open = next;
                                cx.notify();
                            })),
                        )
                        .when_some(export_menu, |d, m| {
                            d.child(gpui::deferred(m).with_priority(2))
                        }),
                )
                .child(
                    div()
                        .relative()
                        .child(
                            icon_button("book-more-btn", Icon::More, app.book_more_open, None, &th)
                                .w(th.sz(34.0))
                                .h(th.sz(34.0))
                                .tooltip(tip(
                                    "More options (Reanalyse, Mark read, Segmenter, Delete…)",
                                    th.dark,
                                ))
                                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                                    cx.stop_propagation()
                                })
                                .on_click(cx.listener(|this, _, _, cx| {
                                    let next = !this.book_more_open;
                                    this.book_export_open = false;
                                    this.book_more_open = next;
                                    cx.notify();
                                })),
                        )
                        .when_some(more_menu, |d, m| {
                            d.child(gpui::deferred(m).with_priority(2))
                        }),
                ),
        );

    let words_count = full
        .as_ref()
        .map(|a| a.report.word_freq.len())
        .unwrap_or(open.word_freq.len());
    let chars_count = full
        .as_ref()
        .map(|a| a.report.char_freq.len())
        .unwrap_or(open.char_freq.len());
    let sec_count = full
        .as_ref()
        .map(|a| a.book.sections.len())
        .unwrap_or(open.chapters.len());
    let sug_count = full.as_ref().map(|a| a.suggestions.len()).unwrap_or(0);
    let grammar_count = full.as_ref().map(|a| a.report.grammar.len()).unwrap_or(0);
    let notes_count = full.as_ref().map(|a| a.report.notes.len()).unwrap_or(0);
    let from_reading_count = app
        .store
        .known
        .read_book(&open.id)
        .map(|rb| rb.words.len())
        .unwrap_or(0);

    let tabs = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(4.0))
        .border_b_1()
        .border_color(th.hairline)
        .child(
            sub_tab(
                "btab-overview",
                "Overview",
                None,
                app.book_tab == BookTab::Overview,
                &th,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.book_tab = BookTab::Overview;
                cx.notify();
            })),
        )
        .child(
            sub_tab(
                "btab-words",
                "Words",
                Some(fmt_int(words_count as u64)),
                app.book_tab == BookTab::Words,
                &th,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.book_tab = BookTab::Words;
                cx.notify();
            })),
        )
        // The letters of an alphabet say nothing about a book.
        .when(!open.lang.is_latin(), |d| {
            d.child(
                sub_tab(
                    "btab-chars",
                    open.lang.spec().count_unit.plural_title(),
                    Some(fmt_int(chars_count as u64)),
                    app.book_tab == BookTab::Characters,
                    &th,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.book_tab = BookTab::Characters;
                    cx.notify();
                })),
            )
        })
        .when(open.lang.is_ko() || grammar_count > 0, |d| {
            d.child(
                sub_tab(
                    "btab-grammar",
                    "Grammar",
                    (grammar_count > 0).then(|| fmt_int(grammar_count as u64)),
                    app.book_tab == BookTab::Grammar,
                    &th,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.book_tab = BookTab::Grammar;
                    cx.notify();
                })),
            )
        })
        .child(
            sub_tab(
                "btab-from-reading",
                "From reading",
                (from_reading_count > 0).then(|| fmt_int(from_reading_count as u64)),
                app.book_tab == BookTab::FromReading,
                &th,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.book_tab = BookTab::FromReading;
                cx.notify();
            })),
        )
        .when(notes_count > 0, |d| {
            d.child(
                sub_tab(
                    "btab-notes",
                    "Notes",
                    Some(notes_count.to_string()),
                    app.book_tab == BookTab::Notes,
                    &th,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.book_tab = BookTab::Notes;
                    cx.notify();
                })),
            )
        })
        .child(
            sub_tab(
                "btab-sections",
                "Sections",
                Some(sec_count.to_string()),
                app.book_tab == BookTab::Sections,
                &th,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.book_tab = BookTab::Sections;
                cx.notify();
            })),
        )
        .child(
            sub_tab(
                "btab-names",
                "Name suggestions",
                (sug_count > 0).then(|| sug_count.to_string()),
                app.book_tab == BookTab::Suggestions,
                &th,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.book_tab = BookTab::Suggestions;
                cx.notify();
            })),
        );

    let body = if let Some(analysis) = full {
        match app.book_tab {
            BookTab::Overview => render_full_overview(app, &analysis, &th, window, cx),
            BookTab::Words => render_full_words(app, &analysis, &th, window, cx),
            BookTab::Characters => render_full_chars(app, &analysis, &th, window, cx),
            BookTab::Grammar => render_korean_grammar(&analysis, &th),
            BookTab::FromReading => render_from_reading(app, &analysis, &th, cx),
            BookTab::Notes => render_analysis_notes(&analysis, &th),
            BookTab::Sections => render_full_sections(&analysis, &th, cx),
            BookTab::Suggestions => render_name_suggestions(app, &analysis, &th, window, cx),
        }
    } else {
        card(&th)
            .p(px(28.0))
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(
                div()
                    .text_size(gpui::rems(15.0 / 16.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(th.text)
                    .child(if app.book_analyzing {
                        "Running full segmentation & vocabulary analysis…"
                    } else {
                        "Analysis not loaded yet"
                    }),
            )
            .child(
                div()
                    .text_size(gpui::rems(13.0 / 16.0))
                    .text_color(th.muted)
                    .child("Using your cached LTP / Kiwi / Sudachi / Jieba segmentation and Anki + HSK/TOCFL/NIKL/JLPT vocabulary."),
            )
    };

    // Inline KDE HIG banner when this book's language has an optional analysis model
    // (LTP, Kiwi, Sudachi) that hasn't been downloaded yet.
    let missing_model_banner = hanstat::models::analysis_model_for(open.lang)
        .filter(|m| !m.is_cached())
        .map(|model| {
            let mb = model.total_bytes() as f64 / 1_000_000.0;
            let downloading = app.model_downloading.as_deref() == Some(model.title);
            let fallback_desc = match open.lang {
                hanstat_reading_core::lang::Lang::Zh => format!(
                    "Using built-in Jieba segmentation. Download {} ({mb:.0} MB) for higher-accuracy Chinese word segmentation.",
                    model.title
                ),
                hanstat_reading_core::lang::Lang::Ko => format!(
                    "Using built-in lightweight Hangul analysis. Download {} ({mb:.0} MB) for Korean lemma & grammar analysis.",
                    model.title
                ),
                hanstat_reading_core::lang::Lang::Ja => format!(
                    "Using built-in lightweight Japanese analysis. Download {} ({mb:.0} MB) for Sudachi word lemmas and generated furigana.",
                    model.title
                ),
                _ => String::new(),
            };
            let btn_label = if downloading {
                "Downloading…".to_owned()
            } else {
                format!("Download ({mb:.0} MB)")
            };
            let act = button(
                "book-download-model-btn",
                btn_label,
                Some(Icon::Download),
                ButtonVariant::Primary,
                downloading || app.model_downloading.is_some(),
                &th,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.download_model_bg(model, cx);
            }))
            .into_any_element();
            inline_banner(
                Icon::Info,
                th.blue,
                th.blue_ink,
                format!("{} not downloaded", model.title),
                fallback_desc,
                Some(act),
                &th,
            )
        });

    let whose = Whose::Book(open.id.clone());
    takes_cover(div().id("book-view-scroll"), whose, &th, cx)
        .group("book-page")
        .relative()
        .flex_1()
        .min_h_0()
        .size_full()
        .overflow_y_scroll()
        .bg(th.mantle)
        .px(px(28.0))
        .py(px(22.0))
        .when(app.book_export_open || app.book_more_open, |d| {
            d.on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.book_export_open = false;
                    this.book_more_open = false;
                    cx.notify();
                }),
            )
        })
        .child(
            div()
                .relative()
                .w_full()
                .max_w(th.sz(1180.0))
                .mx_auto()
                .flex()
                .flex_col()
                .gap(px(20.0))
                .child(header)
                .when_some(missing_model_banner, |d, b| d.child(b))
                .child(tabs)
                .child(body),
        )
        .into_any_element()
}

fn render_full_overview(
    app: &YeduApp,
    a: &FullBookAnalysis,
    th: &YeduTheme,
    window: &mut Window,
    cx: &mut Context<YeduApp>,
) -> Div {
    let r = &a.report;
    let cpm = app.store.settings.effective_cpm_of(
        a.book.lang,
        hanstat::reading_stats::measured_now_of(a.book.lang),
    );
    let est_mins = r.han_total as f64 / cpm;

    let kpi = |label: &'static str, val: String, sub: String, col: gpui::Hsla| {
        card(th)
            .flex_1()
            .min_w(th.sz(180.0))
            .p(px(18.0))
            .flex()
            .flex_col()
            .gap(px(5.0))
            .child(kicker(label, th.muted))
            .child(
                div()
                    .text_size(gpui::rems(22.0 / 16.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(col)
                    .child(val),
            )
            .child(
                div()
                    .text_size(gpui::rems(12.0 / 16.0))
                    .text_color(th.muted)
                    .child(sub),
            )
    };

    // Precomputed cumulative word coverage curve
    let curve_pts = &a.overview.curve_pts;
    let total_w = r.words_total.max(1) as f64;

    // Word length distribution bar chart (5 buckets: 1/2/3/4/5+ by running tokens + unique count tooltip)
    let latin = a.book.lang.is_latin();
    let wl_unit = if latin { "letters" } else { "ch" };
    let wl_bars: Vec<BarItem> = a
        .book
        .lang
        .word_length_labels()
        .iter()
        .enumerate()
        .map(|(i, lbl)| {
            let lbl = format!("{lbl} {wl_unit}");
            let count = r.word_length_tokens[i];
            let uniq = a.overview.word_length_unique[i];
            let pct = (count as f64 / total_w) * 100.0;
            BarItem {
                tooltip_title: Some(if latin {
                    format!("Words of {lbl}")
                } else {
                    format!("{lbl} words")
                }),
                label: SharedString::from(lbl),
                value: count as f32,
                color: th.blue,
                tooltip_detail: Some(format!(
                    "{} tokens ({pct:.1}%) · {} unique",
                    fmt_int(count),
                    fmt_int(uniq)
                )),
                book_id: None,
                drill_day: None,
            }
        })
        .collect();

    let mut out = div().flex().flex_col().gap(px(18.0)).child(
        div()
            .flex()
            .flex_wrap()
            .gap(px(14.0))
            .child(kpi(
                "RUNNING WORDS KNOWN",
                r.anki
                    .as_ref()
                    .map(|k| format!("{:.1}%", k.running_words.percent()))
                    .unwrap_or_else(|| "—".to_owned()),
                if app.store.settings.skip_hapax {
                    "names & 1× words excluded".to_owned()
                } else {
                    "names excluded".to_owned()
                },
                th.mauve_ink,
            ))
            .when(!latin, |d| {
                d.child(kpi(
                    match a.book.lang.spec().count_unit {
                        hanstat_reading_core::lang::CountUnit::Syllables => "SYLLABLES",
                        _ => "CHARACTERS",
                    },
                    fmt_int(r.han_total),
                    format!("{} unique", fmt_int(r.han_unique as u64)),
                    th.text,
                ))
            })
            .child(kpi(
                "WORDS",
                fmt_int(r.words_total),
                format!(
                    "{} unique · avg {:.1} {}",
                    fmt_int(r.words_unique as u64),
                    r.avg_word_len,
                    if latin { "letters" } else { "chars" }
                ),
                th.text,
            ))
            .when(latin, |d| {
                d.child(kpi(
                    "SENTENCES",
                    fmt_int(r.sentences),
                    format!("avg {:.1} words", r.avg_sentence_han),
                    th.text,
                ))
            })
            .child(kpi(
                "EST. READING TIME",
                fmt_duration(est_mins * 60.0),
                if latin {
                    format!("at {cpm:.0} words a minute")
                } else {
                    format!(
                        "{} sentences · avg {:.0} ch",
                        fmt_int(r.sentences),
                        r.avg_sentence_han
                    )
                },
                th.blue_ink,
            )),
    );

    let book_title = a
        .book
        .title
        .as_deref()
        .filter(|t| !t.trim().is_empty())
        .or_else(|| app.store.open_book.as_ref().map(|b| b.title.as_str()))
        .or_else(|| a.report.title.as_deref())
        .unwrap_or("");
    let book_total_units = r.han_total;
    if let Some(sessions_card) = super::session_summary::render_book_sessions_card(
        app,
        &a.id,
        book_title,
        a.book.lang,
        book_total_units,
        th,
        cx,
    ) {
        out = out.child(sessions_card);
    }

    // Anki / Known breakdown stacked bar when coverage exists
    if let (Some(cov), Some([mature, young, listed, learning, new_c, unknown])) =
        (&r.anki, a.overview.status_counts)
    {
        let segs = vec![
            ("Mature".to_owned(), mature, th.green),
            ("Young".to_owned(), young, th.teal),
            // In Yedu Night the accent is the yellow of "Learning".
            (
                "Listed / Known".to_owned(),
                listed,
                if th.mauve == th.yellow {
                    th.pink
                } else {
                    th.mauve
                },
            ),
            ("Learning".to_owned(), learning, th.yellow),
            ("New".to_owned(), new_c, th.blue),
            ("Unknown".to_owned(), unknown, th.red),
        ];
        out = out.child(
            card(th)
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
                        .child(kicker("KNOWN WORD BREAKDOWN (RUNNING WORDS)", th.subtext1))
                        .child(
                            div()
                                .text_size(gpui::rems(12.0 / 16.0))
                                .text_color(th.muted)
                                .child(format!(
                                    "Unique words known: {:.1}% ({} of {})",
                                    cov.unique_words.percent(),
                                    fmt_int(cov.unique_words.known),
                                    fmt_int(cov.unique_words.total)
                                )),
                        ),
                )
                .child(stacked_bar(&segs, th)),
        );
    }

    // Japanese: running words by JLPT level and running kanji by school grade.
    if let Some(c) = a.overview.jlpt {
        let segs: Vec<(String, u64, gpui::Hsla)> = vec![
            ("N5".to_owned(), c[1], th.green),
            ("N4".to_owned(), c[2], th.teal),
            ("N3".to_owned(), c[3], th.blue),
            ("N2".to_owned(), c[4], th.mauve),
            ("N1".to_owned(), c[5], th.peach),
            ("Not in the JLPT lists".to_owned(), c[0], th.overlay0),
        ];
        out = out.child(level_card(
            "JLPT LEVELS (RUNNING WORDS)",
            "Unofficial lists by Jonathan Waller",
            &segs,
            th,
        ));
    }
    if let Some(c) = a.overview.jlpt_approx
        && c.iter().sum::<u64>() > 0
    {
        let segs: Vec<(String, u64, gpui::Hsla)> = vec![
            ("≈ N5 (≤1.5k)".to_owned(), c[1], th.green),
            ("≈ N4 (≤3.5k)".to_owned(), c[2], th.teal),
            ("≈ N3 (≤8k)".to_owned(), c[3], th.blue),
            ("≈ N2 (≤18k)".to_owned(), c[4], th.mauve),
            ("≈ N1 (≤35k)".to_owned(), c[5], th.peach),
            ("Rare / unranked".to_owned(), c[0], th.overlay0),
        ];
        out = out.child(level_card(
            "NOT IN JLPT (≈ BY FREQUENCY)",
            "Estimated from Jiten Novel frequency rank",
            &segs,
            th,
        ));
    }
    if let Some(c) = a.overview.kanji_grades {
        let segs: Vec<(String, u64, gpui::Hsla)> = vec![
            ("School grades 1–6".to_owned(), c[0], th.green),
            ("Other jōyō".to_owned(), c[1], th.blue),
            ("Name kanji (jinmeiyō)".to_owned(), c[2], th.mauve),
            ("Other kanji".to_owned(), c[3], th.peach),
        ];
        out = out.child(level_card(
            "KANJI BY GRADE (RUNNING KANJI)",
            "Grades from KANJIDIC2",
            &segs,
            th,
        ));
    }

    // English / German / French: CEFR frequency bands & readability summary.
    if let Some(c) = a.overview.cefr {
        let segs: Vec<(String, u64, gpui::Hsla)> = vec![
            ("A1".to_owned(), c[1], th.green),
            ("A2".to_owned(), c[2], th.teal),
            ("B1".to_owned(), c[3], th.blue),
            ("B2".to_owned(), c[4], th.mauve),
            ("C1".to_owned(), c[5], th.peach),
            ("C2".to_owned(), c[6], th.red),
            ("Rare / beyond C2".to_owned(), c[0], th.overlay0),
        ];
        let subtitle = if a.book.lang.is_fr() {
            "Frequency-calibrated from Lexique 3.83 book corpus (CC BY-SA 4.0)"
        } else {
            "Frequency-calibrated from wordfreq + Wiktionary lemmas (CC BY-SA 4.0)"
        };
        out = out.child(level_card(
            "CEFR BANDS (RUNNING WORDS, ≈ BY FREQUENCY)",
            subtitle,
            &segs,
            th,
        ));
    }
    if let Some(r) = &a.overview.readability {
        out = out.child(
            card(th)
                .p(px(16.0))
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(kicker("READABILITY", th.subtext1))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_baseline()
                        .gap(px(16.0))
                        .child(
                            div()
                                .text_size(gpui::rems(1.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(th.text)
                                .child(format!("{}: {:.1}", r.primary_name, r.primary_score)),
                        )
                        .when(
                            !r.secondary_name.is_empty() && r.secondary_name != "LIX",
                            |d| {
                                d.child(
                                    div()
                                        .text_size(gpui::rems(13.0 / 16.0))
                                        .text_color(th.subtext1)
                                        .child(format!(
                                            "{}: {:.1}",
                                            r.secondary_name, r.secondary_score
                                        )),
                                )
                            },
                        )
                        .child(
                            div()
                                .text_size(gpui::rems(13.0 / 16.0))
                                .text_color(th.muted)
                                .child(format!(
                                    "{}{:.1} words/sentence · {:.2} syllables/word",
                                    if r.primary_name == "LIX" {
                                        String::new()
                                    } else {
                                        format!("LIX {:.1} · ", r.lix)
                                    },
                                    r.avg_sentence_len,
                                    r.avg_syllables_per_word
                                )),
                        ),
                ),
        );
    }

    // Precomputed coverage milestones (top book words + unknown remaining for 80 / 90 / 95 / 98 / 99%)
    let mut ms_row = div().flex().flex_wrap().items_start().gap(px(4.0));
    for (idx, (pct, words_needed)) in a.overview.milestones.into_iter().enumerate() {
        let rem_unknown = a.overview.unknown_milestones.map(|u| u[idx].1);
        let tip_lines = match rem_unknown {
            Some(0) => vec![
                format!(
                    "Top {} most frequent words in this book cover {pct}%.",
                    fmt_int(words_needed)
                ),
                format!("Already reached ({pct}%+ known)."),
            ],
            Some(u) => vec![
                format!(
                    "Top {} most frequent words in this book cover {pct}%.",
                    fmt_int(words_needed)
                ),
                format!(
                    "Learn +{} more frequent unknown words to reach {pct}%.",
                    fmt_int(u)
                ),
            ],
            None => vec![format!(
                "Knowing the top {} most frequent unique words in this book covers {pct}% of all word occurrences.",
                fmt_int(words_needed)
            )],
        };
        ms_row = ms_row.child(
            div()
                .id(("book-ms", pct as usize))
                .flex_1()
                .min_w(th.sz(116.0))
                .px(px(12.0))
                .py(px(6.0))
                .when(idx > 0, |d| d.border_l_1().border_color(th.hairline))
                .tooltip(rich_tip(
                    format!("{pct}% cumulative word coverage"),
                    tip_lines,
                    None,
                    th.dark,
                ))
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(
                    div()
                        .text_size(gpui::rems(10.5 / 16.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(th.muted)
                        .child(format!("{pct}% COVERAGE")),
                )
                .child(
                    div()
                        .text_size(gpui::rems(15.0 / 16.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(th.mauve_ink)
                        .child(format!("{} words", fmt_int(words_needed))),
                )
                .when_some(rem_unknown, |d, u| {
                    if u == 0 {
                        d.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(4.0))
                                .text_size(gpui::rems(11.0 / 16.0))
                                .text_color(th.green_ink)
                                .child(icon(Icon::Complete, 12.5, true, th.green_ink))
                                .child("Reached"),
                        )
                    } else {
                        d.child(
                            div()
                                .text_size(gpui::rems(11.0 / 16.0))
                                .text_color(th.subtext1)
                                .child(format!("+{} unknown", fmt_int(u))),
                        )
                    }
                }),
        );
    }

    out = out.child(
        card(th)
            .p(px(18.0))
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
                    .child(kicker(
                        "COVERAGE MILESTONES (MOST FREQUENT WORDS)",
                        th.subtext1,
                    ))
                    .when_some(r.anki.as_ref().filter(|_| !latin), |d, cov| {
                        d.child(
                            div()
                                .text_size(gpui::rems(12.0 / 16.0))
                                .text_color(th.muted)
                                .child(format!(
                                    "Unique chars known: {:.1}% ({} / {})",
                                    cov.unique_chars.percent(),
                                    fmt_int(cov.unique_chars.known),
                                    fmt_int(cov.unique_chars.total)
                                )),
                        )
                    }),
            )
            .child(ms_row),
    );

    out.child(
        div()
            .flex()
            .flex_wrap()
            .gap(px(18.0))
            .child(
                card(th)
                    .flex_1()
                    .min_w(th.sz(420.0))
                    .p(px(20.0))
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .child(kicker("CUMULATIVE WORD COVERAGE", th.subtext1))
                    .child(coverage_curve(
                        CoverageCurveProps {
                            chart_id: "book-cov",
                            points: curve_pts.clone(),
                            total_unique_words: r.word_freq.len() as u64,
                            words_for_95: Some(a.overview.milestones[2].1).filter(|&w| w > 0),
                            words_for_98: Some(a.overview.milestones[3].1).filter(|&w| w > 0),
                            scope_label: "this book",
                            height_px: 210.0,
                            line_color: th.mauve,
                        },
                        app.chart_hovered_cov
                            .and_then(|(cid, idx)| (cid == "book-cov").then_some(idx)),
                        th,
                        cx,
                    )),
            )
            .child(
                card(th)
                    .w(th.sz(340.0))
                    .max_w_full()
                    .flex_none()
                    .p(px(20.0))
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .child(kicker("WORD LENGTHS (TOKENS)", th.subtext1))
                    .child(bar_chart_interactive(
                        "book-wl",
                        &wl_bars,
                        BarChartScale::CompactCount,
                        210.0,
                        app.chart_hovered_bar
                            .and_then(|(cid, idx)| (cid == "book-wl").then_some(idx)),
                        th,
                        cx,
                    )),
            ),
    )
    .child({
        let book_id = a.id.clone();
        let series_label = app.series_line(&book_id);
        let series_label = series_label.unwrap_or_else(|| "Not in a series".to_owned());
        let bid_ser = book_id.clone();
        let mut cf_rows = div().flex().flex_wrap().items_center().gap(px(10.0));
        for (fi, f) in app.store.columns.fields.iter().enumerate() {
            let fid = f.id;
            let fty = f.ty;
            let val = app.store.columns.value(&book_id, fid).cloned();
            let editing = app
                .lib_editing_cell
                .as_ref()
                .is_some_and(|(bid, id)| bid == &book_id && *id == fid);
            let bid_c = book_id.clone();
            let control = if editing {
                let inp = app.lib_cell_input.update(cx, |i, cx| {
                    i.render_with_theme(th, window, cx).into_any_element()
                });
                let bid_save = book_id.clone();
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .child(div().w(th.sz(140.0)).child(inp))
                    .child(
                        button(("ov-cf-save", fi), "Save", None, ButtonVariant::Primary, false, th)
                            .h(th.sz(24.0))
                            .px(px(7.0))
                            .text_size(th.sz(11.0))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let raw = this.lib_cell_input.read(cx).value.clone();
                                let parsed = hanstat_stats::columns::parse_value(fty, &raw);
                                this.store.columns.set_value(&bid_save, fid, parsed);
                                this.store.columns_rev = this.store.columns_rev.wrapping_add(1);
                                let _ = this.store.columns.save();
                                this.lib_editing_cell = None;
                                cx.notify();
                            })),
                    )
                    .into_any_element()
            } else {
                match fty {
                    hanstat::library_columns::FieldType::YesNo => {
                        let yes = matches!(val, Some(hanstat::library_columns::Value::Yes(true)));
                        button(
                            ("ov-cf-yn", fi),
                            if yes { "Yes" } else { "No" },
                            if yes { Some(Icon::Confirm) } else { None },
                            if yes {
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
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let cur = matches!(
                                this.store.columns.value(&bid_c, fid),
                                Some(hanstat::library_columns::Value::Yes(true))
                            );
                            this.store.columns.set_value(
                                &bid_c,
                                fid,
                                Some(hanstat::library_columns::Value::Yes(!cur)),
                            );
                            this.store.columns_rev = this.store.columns_rev.wrapping_add(1);
                            let _ = this.store.columns.save();
                            cx.notify();
                        }))
                        .into_any_element()
                    }
                    hanstat::library_columns::FieldType::Rating => {
                        let cur_stars = match val {
                            Some(hanstat::library_columns::Value::Stars(n)) => n,
                            _ => 0,
                        };
                        div()
                            .flex()
                            .items_center()
                            .gap(px(2.0))
                            .children((1u8..=5).map(|st| {
                                let bid_s = bid_c.clone();
                                div()
                                    .id(("ov-cf-star", fi * 10 + st as usize))
                                    .cursor(CursorStyle::PointingHand)
                                    .text_size(th.sz(13.0))
                                    .text_color(if st <= cur_stars { th.yellow } else { th.muted })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        let next = if cur_stars == st {
                                            None
                                        } else {
                                            Some(hanstat::library_columns::Value::Stars(st))
                                        };
                                        this.store.columns.set_value(&bid_s, fid, next);
                                        this.store.columns_rev =
                                            this.store.columns_rev.wrapping_add(1);
                                        let _ = this.store.columns.save();
                                        cx.notify();
                                    }))
                                    .child(icon(Icon::Rating, 13., st <= cur_stars,
                                        if st <= cur_stars { th.yellow } else { th.muted }))
                            }))
                            .into_any_element()
                    }
                    _ => {
                        let shown = val
                            .as_ref()
                            .map(hanstat_stats::columns::format_value)
                            .unwrap_or_else(|| "Set…".to_owned());
                        let cur_str = val
                            .as_ref()
                            .map(hanstat_stats::columns::format_value)
                            .unwrap_or_default();
                        button(("ov-cf-ed", fi), shown, None, ButtonVariant::Secondary, false, th)
                            .h(th.sz(24.0))
                            .px(px(8.0))
                            .text_size(th.sz(11.0))
                            .on_click(cx.listener(move |this, _, win, cx| {
                                this.lib_editing_cell = Some((bid_c.clone(), fid));
                                let init = cur_str.clone();
                                this.lib_cell_input.update(cx, |i, _cx| {
                                    i.set_value(init);
                                    i.focus(win);
                                });
                                cx.notify();
                            }))
                            .into_any_element()
                    }
                }
            };
            cf_rows = cf_rows.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .px(px(10.0))
                    .py(px(6.0))
                    .rounded(px(8.0))
                    .bg(th.mantle)
                    .border_1()
                    .border_color(th.hairline)
                    .child(
                        div()
                            .text_size(th.sz(11.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(th.muted)
                            .child(format!("{}:", f.name)),
                    )
                    .child(control),
            );
        }
        card(th)
            .p(px(18.0))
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
                    .child(kicker("SERIES & CUSTOM FIELDS", th.subtext1))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .text_size(th.sz(12.5))
                                    .text_color(th.text)
                                    .child(series_label),
                            )
                            .child(
                                button(
                                    "ov-edit-book",
                                    "Edit book…",
                                    Some(Icon::Edit),
                                    ButtonVariant::Secondary,
                                    false,
                                    th,
                                )
                                .h(th.sz(26.0))
                                .px(px(9.0))
                                .text_size(th.sz(11.5))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.edit_book(&bid_ser, None, cx);
                                })),
                            ),
                    ),
            )
            .when(!app.store.columns.fields.is_empty(), |d| d.child(cf_rows))
    })
    .when(!a.suggestions.is_empty(), |d| {
        let n_sug = a.suggestions.len();
        d.child(
            card(th)
                .p(px(16.0))
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(10.0))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(kicker("NAME SUGGESTIONS DETECTED", th.peach_ink))
                        .child(
                            div()
                                .text_size(th.sz(12.5))
                                .text_color(th.subtext1)
                                .child(format!(
                                    "{n_sug} likely proper name(s) were split or flagged — adding them improves coverage accuracy."
                                )),
                        ),
                )
                .child(
                    button(
                        "ov-review-names",
                        format!("Review {n_sug} suggestions"),
                        Some(Icon::ProperName),
                        ButtonVariant::Secondary,
                        false,
                        th,
                    )
                    .child(icon(Icon::Next, 11.5, false, th.text))
                    .h(th.sz(28.0))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.book_tab = BookTab::Suggestions;
                        cx.notify();
                    })),
                ),
        )
    })
    .when(!a.report.grammar.is_empty(), |d| {
        let top_g: Vec<(String, u32)> = a.report.grammar.iter().take(8).cloned().collect();
        let total_g = a.report.grammar.len();
        d.child(
            card(th)
                .p(px(18.0))
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(kicker(
                            if latin {
                                "GRAMMAR WORDS"
                            } else {
                                "GRAMMAR PATTERNS"
                            },
                            th.subtext1,
                        ))
                        .child(
                            button(
                                "ov-view-grammar",
                                format!("View all {total_g}"),
                                None,
                                ButtonVariant::Ghost,
                                false,
                                th,
                            )
                            .child(icon(Icon::Next, 11.5, false, th.subtext1))
                            .h(th.sz(24.0))
                            .px(px(8.0))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.book_tab = BookTab::Grammar;
                                cx.notify();
                            })),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(6.0))
                        .children(top_g.into_iter().map(|(pat, cnt)| {
                            pill_badge(
                                format!("{pat} · {cnt}×"),
                                th.blue,
                                th.blue_ink,
                                th.dark,
                            )
                        })),
                ),
        )
    })
    .child({
        let total_units = a.report.han_total.max(1) as f64;
        let base_cpm = app
            .store
            .settings
            .effective_cpm_of(a.book.lang, None)
            .max(30.0) as u32;
        let sim_cpm = app.book_sim_cpm.unwrap_or(base_cpm).clamp(30, 1500);
        let prog = app
            .store
            .books
            .iter()
            .find(|b| b.id == a.id)
            .map(|b| b.progress.clamp(0.0, 1.0))
            .unwrap_or(0.0);
        let total_secs = (total_units / sim_cpm as f64) * 60.0;
        let rem_secs = total_secs * (1.0 - prog as f64);
        let unit_rate = match a.book.lang.spec().count_unit {
            hanstat_reading_core::lang::CountUnit::Syllables => "syl/min",
            hanstat_reading_core::lang::CountUnit::Words => "wpm",
            _ => "chars/min",
        };
        card(th)
            .p(px(18.0))
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(3.0))
                    .child(kicker("READING SPEED SIMULATOR", th.subtext1))
                    .child(
                        div()
                            .text_size(th.sz(13.0))
                            .text_color(th.text)
                            .child(format!(
                                "At {sim_cpm} {unit_rate}: {} total · {} remaining",
                                fmt_duration(total_secs),
                                fmt_duration(rem_secs)
                            )),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(5.0))
                    .child(
                        button("sim-m50", "−50", None, ButtonVariant::Secondary, sim_cpm <= 50, th)
                            .h(th.sz(26.0))
                            .px(px(7.0))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.book_sim_cpm = Some(sim_cpm.saturating_sub(50).max(30));
                                cx.notify();
                            })),
                    )
                    .child(
                        button("sim-m10", "−10", None, ButtonVariant::Secondary, sim_cpm <= 30, th)
                            .h(th.sz(26.0))
                            .px(px(7.0))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.book_sim_cpm = Some(sim_cpm.saturating_sub(10).max(30));
                                cx.notify();
                            })),
                    )
                    .child(
                        button("sim-p10", "+10", None, ButtonVariant::Secondary, sim_cpm >= 1500, th)
                            .h(th.sz(26.0))
                            .px(px(7.0))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.book_sim_cpm = Some((sim_cpm + 10).min(1500));
                                cx.notify();
                            })),
                    )
                    .child(
                        button("sim-p50", "+50", None, ButtonVariant::Secondary, sim_cpm >= 1500, th)
                            .h(th.sz(26.0))
                            .px(px(7.0))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.book_sim_cpm = Some((sim_cpm + 50).min(1500));
                                cx.notify();
                            })),
                    )
                    .when(app.book_sim_cpm.is_some(), |row| {
                        row.child(
                            button("sim-rst", "Reset", None, ButtonVariant::Ghost, false, th)
                                .h(th.sz(26.0))
                                .px(px(7.0))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.book_sim_cpm = None;
                                    cx.notify();
                                })),
                        )
                    }),
            )
    })
    .when(
        a.path.to_string_lossy().to_lowercase().contains("duru")
            || a.report
                .title
                .as_deref()
                .is_some_and(|t| t.contains("두루") || t.to_lowercase().contains("duru")),
        |d| {
            d.child(
                card(th)
                    .p(px(14.0))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(10.0))
                    .child(
                        div()
                            .text_size(th.sz(12.0))
                            .text_color(th.muted)
                            .child("두루책방 (Duru Library) — free leveled Korean picture books published by Enuma & Duru."),
                    )
                    .child(
                        button("ov-duru-link", "duru.or.kr", None, ButtonVariant::Ghost, false, th)
                            .child(icon(Icon::GoToSource, 11.5, false, th.subtext1))
                            .h(th.sz(26.0))
                            .on_click(cx.listener(|_, _, _, cx| {
                                cx.open_url("https://duru.or.kr");
                            })),
                    ),
            )
        },
    )
}

/// A card with a kicker, a muted note on the right and a stacked bar.
fn level_card(
    title: &'static str,
    note: &'static str,
    segs: &[(String, u64, gpui::Hsla)],
    th: &YeduTheme,
) -> Div {
    card(th)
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
                .child(kicker(title, th.subtext1))
                .child(
                    div()
                        .text_size(gpui::rems(12.0 / 16.0))
                        .text_color(th.muted)
                        .child(note),
                ),
        )
        .child(stacked_bar(segs, th))
}

fn render_full_words(
    app: &YeduApp,
    a: &FullBookAnalysis,
    th: &YeduTheme,
    window: &Window,
    cx: &mut Context<YeduApp>,
) -> Div {
    let raw_q = app.book_word_search.read(cx).value.trim().to_lowercase();
    let fold_q = hanstat::anki::fold(&raw_q, app.fold_trad_simp);
    let filter = app.book_word_filter;
    let book_lang = a.book.lang;
    let search_bar = app.book_word_search.update(cx, |input, cx| {
        input.render_with_theme(th, window, cx).into_any_element()
    });

    let total_tokens = a.report.words_total.max(1) as f64;
    type BookWordsCacheKey = (usize, usize, u64, String, bool, WordFilter);
    type BookWordsCacheVal = std::sync::Arc<Vec<(usize, u32, f64, f64, Status)>>;
    thread_local! {
        static BOOK_WORDS_CACHE: std::cell::RefCell<Option<(BookWordsCacheKey, BookWordsCacheVal)>> =
            const { std::cell::RefCell::new(None) };
    }
    let cache_key: BookWordsCacheKey = (
        std::sync::Arc::as_ptr(&a.report) as usize,
        std::sync::Arc::as_ptr(&a.knowledge) as usize,
        crate::reader_state::word_mark_cache_rev(),
        raw_q.clone(),
        app.fold_trad_simp,
        filter,
    );
    let rows: BookWordsCacheVal = BOOK_WORDS_CACHE.with(|c| {
        if let Some((k, v)) = c.borrow().as_ref()
            && *k == cache_key
        {
            return std::sync::Arc::clone(v);
        }
        let mut cum_all = 0u64;
        let built: Vec<(usize, u32, f64, f64, Status)> = a
            .report
            .word_freq
            .iter()
            .enumerate()
            .filter_map(|(idx, (w, c))| {
                let c = *c;
                cum_all += c as u64;
                let pct = (c as f64 / total_tokens) * 100.0;
                let cum_pct = (cum_all as f64 / total_tokens) * 100.0;
                if !raw_q.is_empty() {
                    let lw = w.to_lowercase();
                    let fw = hanstat::anki::fold(&lw, app.fold_trad_simp);
                    if !lw.contains(&raw_q) && !fw.contains(&fold_q) {
                        return None;
                    }
                }
                let st = a.knowledge.word(w);
                let keep = match filter {
                    WordFilter::All => true,
                    WordFilter::Unknown => !st.is_known(),
                    WordFilter::Learning => st == Status::Learning,
                    WordFilter::Young => st == Status::Young,
                    WordFilter::Mature => st == Status::Mature,
                    WordFilter::Listed => st == Status::Listed,
                    WordFilter::Known => st.is_known(),
                };
                keep.then_some((idx, c, pct, cum_pct, st))
            })
            .collect();
        let arc = std::sync::Arc::new(built);
        *c.borrow_mut() = Some((cache_key, std::sync::Arc::clone(&arc)));
        arc
    });

    let anki_on = super::vocab_modal::cached_anki_settings_and_profiles()
        .0
        .enabled;
    let filters: &[(WordFilter, &str, &str, &str)] = if anki_on {
        &[
            (
                WordFilter::All,
                "wf-all",
                "All",
                "Show all words in the book by frequency",
            ),
            (
                WordFilter::Unknown,
                "wf-unk",
                "Unknown",
                "Words not yet known in Anki, levels, or manual lists",
            ),
            (
                WordFilter::Learning,
                "wf-lrn",
                "Learning",
                "Anki cards currently in learning steps",
            ),
            (
                WordFilter::Young,
                "wf-yng",
                "Young",
                "Anki review cards with interval < 21 days",
            ),
            (
                WordFilter::Mature,
                "wf-mat",
                "Mature",
                "Anki review cards with interval ≥ 21 days",
            ),
            (
                WordFilter::Listed,
                "wf-lst",
                "Listed",
                "Known from HSK/TOCFL/NIKL/JLPT levels, imported lists, manual words, or books read",
            ),
            (
                WordFilter::Known,
                "wf-kno",
                "Known",
                "All known words combined (Mature + Young + Listed)",
            ),
        ]
    } else {
        &[
            (
                WordFilter::All,
                "wf-all",
                "All",
                "Show all words in the book by frequency",
            ),
            (
                WordFilter::Unknown,
                "wf-unk",
                "Unknown",
                "Words not yet in your known vocabulary",
            ),
            (
                WordFilter::Known,
                "wf-kno",
                "Known",
                "Words known from levels, imported lists, manual words, or books read",
            ),
        ]
    };
    let mut fseg = segmented_track(th);
    for &(wf, id, lbl, desc) in filters {
        fseg = fseg.child(
            segmented_item(id, lbl, filter == wf, th)
                .tooltip(tip(desc, th.dark))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.book_word_filter = wf;
                    this.book_words_limit = 250;
                    cx.notify();
                })),
        );
    }

    let controls = div()
        .flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .pb(px(12.0))
        .child(div().w(th.sz(240.0)).child(search_bar))
        .child(fseg);

    let mut table = div().min_w(th.sz(720.0)).w_full().flex().flex_col().child(
        div()
            .rounded_t(px(CARD_INNER_RADIUS))
            .flex()
            .items_center()
            .px(th.sz(16.0))
            .py(th.sz(10.0))
            .bg(with_alpha(th.mantle, 0.72))
            .border_b_1()
            .border_color(th.hairline)
            .text_size(gpui::rems(11.0 / 16.0))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(th.muted)
            .child(div().w(th.sz(52.0)).flex_shrink_0().child("#"))
            .child(div().flex_1().min_w_0().child("WORD"))
            .child(
                div()
                    .w(th.sz(80.0))
                    .flex_shrink_0()
                    .text_right()
                    .child("COUNT"),
            )
            .child(div().w(th.sz(68.0)).flex_shrink_0().text_right().child("%"))
            .child(
                div()
                    .w(th.sz(74.0))
                    .flex_shrink_0()
                    .text_right()
                    .child("CUM %"),
            )
            .child(
                div()
                    .w(th.sz(116.0))
                    .flex_shrink_0()
                    .pl(th.sz(14.0))
                    .child("STATUS"),
            )
            .child(
                div()
                    .w(th.sz(192.0))
                    .flex_shrink_0()
                    .text_right()
                    .child("ACTION"),
            ),
    );

    let limit = app.book_words_limit.max(250);
    let max_c = rows.first().map(|x| x.1).unwrap_or(1).max(1) as f32;
    for (i, &(wf_idx, count, pct, cum_pct, st)) in rows.iter().take(limit).enumerate() {
        let word = &a.report.word_freq[wf_idx].0;
        let (badge_tint, badge_ink, badge_lbl) = match st {
            Status::Mature => (th.green, th.green_ink, "Mature"),
            Status::Young => (th.teal, th.teal_ink, "Young"),
            Status::Listed => (th.mauve, th.mauve_ink, "Listed"),
            Status::Learning => (th.yellow, th.yellow_ink, "Learning"),
            Status::New => (th.blue, th.blue_ink, "New"),
            Status::NotInAnki => (th.red, th.red_ink, "Unknown"),
        };
        let word_mark = word.clone();
        let word_unmark = word.clone();
        let word_lookup = word.clone();
        let word_name = word.clone();
        let level_badges = hanstat_reading_core::vocab::word_level_badges(word, book_lang);

        table = table.child(
            div()
                .flex()
                .items_center()
                .px(th.sz(16.0))
                .py(th.sz(7.0))
                .border_b_1()
                .border_color(with_alpha(th.hairline, 0.45))
                .child(
                    div()
                        .w(th.sz(52.0))
                        .flex_shrink_0()
                        .text_size(gpui::rems(12.0 / 16.0))
                        .text_color(th.muted)
                        .child(format!("{}", i + 1)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .flex()
                        .items_center()
                        .gap(th.sz(8.0))
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_size(gpui::rems(15.0 / 16.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(th.text)
                                .child(word.clone()),
                        )
                        .children(
                            level_badges
                                .into_iter()
                                .take(2)
                                .map(|lvl| pill_badge(lvl, th.blue, th.blue_ink, th.dark)),
                        )
                        .child(div().w(th.sz(72.0)).flex_shrink_0().child(progress_bar(
                            count as f32 / max_c,
                            4.0,
                            th.blue,
                            th.mauve,
                            th,
                        ))),
                )
                .child(
                    div()
                        .w(th.sz(80.0))
                        .flex_shrink_0()
                        .overflow_hidden()
                        .text_right()
                        .text_size(gpui::rems(12.5 / 16.0))
                        .text_color(th.subtext1)
                        .truncate()
                        .child(fmt_int(count as u64)),
                )
                .child(
                    div()
                        .w(th.sz(68.0))
                        .flex_shrink_0()
                        .overflow_hidden()
                        .text_right()
                        .text_size(gpui::rems(11.5 / 16.0))
                        .text_color(th.muted)
                        .truncate()
                        .child(format!("{pct:.2}%")),
                )
                .child(
                    div()
                        .w(th.sz(74.0))
                        .flex_shrink_0()
                        .overflow_hidden()
                        .text_right()
                        .text_size(gpui::rems(11.5 / 16.0))
                        .text_color(th.muted)
                        .truncate()
                        .child(format!("{cum_pct:.1}%")),
                )
                .child(
                    div()
                        .w(th.sz(116.0))
                        .flex_shrink_0()
                        .pl(th.sz(14.0))
                        .flex()
                        .items_center()
                        .child(pill_badge(badge_lbl, badge_tint, badge_ink, th.dark)),
                )
                .child(
                    div()
                        .w(th.sz(192.0))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_end()
                        .gap(th.sz(5.0))
                        .child(
                            button(
                                ("bw-lu", i),
                                "",
                                Some(Icon::Find),
                                ButtonVariant::Ghost,
                                false,
                                th,
                            )
                            .w(th.sz(26.0))
                            .h(th.sz(26.0))
                            .px(px(0.0))
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.lookup_book_word(word_lookup.clone(), cx);
                                },
                            )),
                        )
                        .when(!st.is_known(), |row| {
                            row.child(
                                button(
                                    ("bw-name", i),
                                    "Name",
                                    Some(Icon::ProperName),
                                    ButtonVariant::Ghost,
                                    false,
                                    th,
                                )
                                .h(th.sz(26.0))
                                .px(th.sz(6.0))
                                .text_size(gpui::rems(11.0 / 16.0))
                                .tooltip(tip(
                                    "Treat as a proper name (exclude from unknown words)",
                                    th.dark,
                                ))
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.add_user_name(&word_name, cx);
                                    },
                                )),
                            )
                        })
                        .child(if !st.is_known() {
                            button(
                                ("bw-mark", i),
                                "Known",
                                Some(Icon::KnownWord),
                                ButtonVariant::Secondary,
                                false,
                                th,
                            )
                            .h(th.sz(26.0))
                            .px(th.sz(9.0))
                            .text_size(gpui::rems(11.5 / 16.0))
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.mark_word_known_for(&word_mark, book_lang, cx);
                                },
                            ))
                        } else {
                            button(
                                ("bw-unmark", i),
                                "Unknown",
                                Some(Icon::MarkUnknown),
                                ButtonVariant::Ghost,
                                false,
                                th,
                            )
                            .h(th.sz(26.0))
                            .px(th.sz(8.0))
                            .text_size(gpui::rems(11.0 / 16.0))
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.mark_word_unknown(&word_unmark, book_lang, cx);
                                },
                            ))
                        }),
                ),
        );
    }

    if rows.len() > limit {
        let rem = rows.len() - limit;
        table = table.child(
            div()
                .p(px(12.0))
                .flex()
                .items_center()
                .justify_center()
                .gap(px(10.0))
                .child(
                    button(
                        "bw-load-more",
                        format!("Show more (+250 · {} remaining)", fmt_int(rem as u64)),
                        None,
                        ButtonVariant::Secondary,
                        false,
                        th,
                    )
                    .h(th.sz(30.0))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.book_words_limit += 250;
                        cx.notify();
                    })),
                ),
        );
    }

    let table = card(th).child(
        div()
            .id("book-words-xscroll")
            .w_full()
            .overflow_x_scroll()
            .child(table),
    );
    let mut out = div().flex().flex_col().gap(px(12.0)).child(controls);
    if let Some((ref lw, ref groups)) = app.book_lookup {
        let mut lcard = card(th).p(px(16.0)).flex().flex_col().gap(px(8.0)).child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .flex()
                        .items_baseline()
                        .gap(px(8.0))
                        .child(
                            div()
                                .text_size(gpui::rems(18.0 / 16.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(th.text)
                                .child(lw.clone()),
                        )
                        .child(kicker("DICTIONARY LOOKUP", th.mauve_ink)),
                )
                .child(
                    button(
                        "bw-lu-close",
                        "Close",
                        Some(Icon::Close),
                        ButtonVariant::Ghost,
                        false,
                        th,
                    )
                    .h(th.sz(26.0))
                    .px(th.sz(8.0))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.book_lookup = None;
                        cx.notify();
                    })),
                ),
        );
        if groups.is_empty() {
            lcard = lcard.child(
                div()
                    .text_size(gpui::rems(12.5 / 16.0))
                    .text_color(th.muted)
                    .child("No dictionary entry found for this word."),
            );
        } else {
            for g in groups.iter().take(2) {
                let r_str: String = g
                    .reading_tones
                    .iter()
                    .map(|(s, _)| s.as_str())
                    .collect::<Vec<_>>()
                    .join(" ");
                let mut gcol = div().flex().flex_col().gap(px(4.0));
                if !r_str.is_empty() {
                    gcol = gcol.child(
                        div()
                            .text_size(gpui::rems(13.0 / 16.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(th.blue_ink)
                            .child(r_str),
                    );
                }
                for e in g.entries.iter().take(3) {
                    gcol = gcol.child(
                        div()
                            .text_size(gpui::rems(12.5 / 16.0))
                            .text_color(th.subtext1)
                            .child(format!("{} — {}", e.dict_title, e.definitions.join(" · "))),
                    );
                }
                lcard = lcard.child(gcol);
            }
        }
        out = out.child(lcard);
    }
    if rows.is_empty() {
        let clear_btn = button(
            "bw-clear-filter",
            "Clear filter",
            Some(Icon::Undo),
            ButtonVariant::Primary,
            false,
            th,
        )
        .on_click(cx.listener(|this, _, win, cx| {
            this.book_word_filter = WordFilter::All;
            this.book_word_search.update(cx, |i, cx| i.clear(win, cx));
            cx.notify();
        }))
        .into_any_element();
        out.child(placeholder_message(
            Icon::Find,
            "No words match this filter",
            "Try clearing your search query or switching the vocabulary status filter.",
            Some(clear_btn),
            th,
        ))
    } else {
        out.child(table)
    }
}

fn render_full_chars(
    app: &YeduApp,
    a: &FullBookAnalysis,
    th: &YeduTheme,
    window: &Window,
    cx: &mut Context<YeduApp>,
) -> Div {
    let raw_q = app.book_char_search.read(cx).value.trim().to_lowercase();
    let fold_q = hanstat::anki::fold(&raw_q, app.fold_trad_simp);
    let search_bar = app.book_char_search.update(cx, |input, cx| {
        input.render_with_theme(th, window, cx).into_any_element()
    });
    let total_chars = a.report.han_total.max(1) as f64;
    let limit = app.book_chars_limit.max(250);
    let col_label = match a.book.lang.spec().count_unit {
        hanstat_reading_core::lang::CountUnit::Syllables => "SYLLABLE",
        hanstat_reading_core::lang::CountUnit::Words => "LETTER",
        _ => "CHARACTER",
    };

    let mut cum_all = 0u64;
    let filtered: Vec<(usize, char, u32, f64, f64)> = a
        .report
        .char_freq
        .iter()
        .enumerate()
        .filter_map(|(i, &(ch, count))| {
            cum_all += count as u64;
            let pct = (count as f64 / total_chars) * 100.0;
            let cum_pct = (cum_all as f64 / total_chars) * 100.0;
            if !raw_q.is_empty() {
                let s = ch.to_string().to_lowercase();
                let fs = hanstat::anki::fold(&s, app.fold_trad_simp);
                if !s.contains(&raw_q) && !fs.contains(&fold_q) {
                    return None;
                }
            }
            Some((i + 1, ch, count, pct, cum_pct))
        })
        .collect();

    let controls = div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .pb(px(12.0))
        .child(div().w(th.sz(240.0)).child(search_bar))
        .child(
            div()
                .text_size(gpui::rems(12.0 / 16.0))
                .text_color(th.muted)
                .child(format!(
                    "{} unique {}",
                    fmt_int(filtered.len() as u64),
                    a.book.lang.spec().count_unit.plural()
                )),
        );

    if filtered.is_empty() {
        let clear_btn = button(
            "bc-clear-search",
            "Clear search",
            Some(Icon::Undo),
            ButtonVariant::Primary,
            false,
            th,
        )
        .on_click(cx.listener(|this, _, win, cx| {
            this.book_char_search.update(cx, |i, cx| i.clear(win, cx));
            cx.notify();
        }))
        .into_any_element();
        return div()
            .flex()
            .flex_col()
            .child(controls)
            .child(placeholder_message(
                Icon::Find,
                "No matching characters",
                "Clear the search filter to see all characters in this book.",
                Some(clear_btn),
                th,
            ));
    }

    let mut table = card(th).flex().flex_col().child(
        div()
            .rounded_t(px(CARD_INNER_RADIUS))
            .flex()
            .items_center()
            .px(th.sz(16.0))
            .py(px(10.0))
            .bg(with_alpha(th.mantle, 0.72))
            .border_b_1()
            .border_color(th.hairline)
            .text_size(gpui::rems(11.0 / 16.0))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(th.muted)
            .child(div().w(th.sz(52.0)).flex_shrink_0().child("#"))
            .child(div().flex_1().min_w_0().child(col_label))
            .child(
                div()
                    .w(th.sz(90.0))
                    .flex_shrink_0()
                    .text_right()
                    .child("COUNT"),
            )
            .child(div().w(th.sz(68.0)).flex_shrink_0().text_right().child("%"))
            .child(
                div()
                    .w(th.sz(76.0))
                    .flex_shrink_0()
                    .text_right()
                    .child("CUM %"),
            )
            .child(
                div()
                    .w(th.sz(120.0))
                    .flex_shrink_0()
                    .pl(th.sz(16.0))
                    .child("STATUS"),
            ),
    );

    for (rank, ch, count, pct, cum_pct) in filtered.iter().copied().take(limit) {
        let known = a.knowledge.char(ch).is_known();
        table = table.child(
            div()
                .flex()
                .items_center()
                .px(th.sz(16.0))
                .py(th.sz(7.0))
                .border_b_1()
                .border_color(with_alpha(th.hairline, 0.45))
                .child(
                    div()
                        .w(th.sz(52.0))
                        .flex_shrink_0()
                        .text_size(gpui::rems(12.0 / 16.0))
                        .text_color(th.muted)
                        .child(format!("{rank}")),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .items_baseline()
                        .gap(px(8.0))
                        .child(
                            div()
                                .text_size(gpui::rems(1.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(th.text)
                                .child(ch.to_string()),
                        )
                        .child(
                            div()
                                .text_size(gpui::rems(11.0 / 16.0))
                                .text_color(th.muted)
                                .child(format!("U+{:04X}", ch as u32)),
                        ),
                )
                .child(
                    div()
                        .w(th.sz(90.0))
                        .flex_shrink_0()
                        .text_right()
                        .text_size(gpui::rems(12.5 / 16.0))
                        .text_color(th.subtext1)
                        .child(fmt_int(count as u64)),
                )
                .child(
                    div()
                        .w(th.sz(68.0))
                        .flex_shrink_0()
                        .text_right()
                        .text_size(gpui::rems(11.5 / 16.0))
                        .text_color(th.muted)
                        .child(format!("{pct:.2}%")),
                )
                .child(
                    div()
                        .w(th.sz(76.0))
                        .flex_shrink_0()
                        .text_right()
                        .text_size(gpui::rems(11.5 / 16.0))
                        .text_color(th.muted)
                        .child(format!("{cum_pct:.1}%")),
                )
                .child(
                    div()
                        .w(th.sz(120.0))
                        .flex_shrink_0()
                        .pl(th.sz(16.0))
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(div().w(px(7.0)).h(px(7.0)).rounded_full().bg(if known {
                            th.green
                        } else {
                            th.red
                        }))
                        .child(
                            div()
                                .text_size(gpui::rems(12.0 / 16.0))
                                .text_color(if known { th.subtext1 } else { th.muted })
                                .child(if known { "Known" } else { "Unknown" }),
                        ),
                ),
        );
    }

    if filtered.len() > limit {
        let rem = filtered.len() - limit;
        table = table.child(
            div().p(px(12.0)).flex().justify_center().child(
                button(
                    "bc-load-more",
                    format!("Show more (+250 · {} remaining)", fmt_int(rem as u64)),
                    None,
                    ButtonVariant::Secondary,
                    false,
                    th,
                )
                .h(th.sz(30.0))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.book_chars_limit += 250;
                    cx.notify();
                })),
            ),
        );
    }
    div().flex().flex_col().child(controls).child(table)
}

fn render_full_sections(a: &FullBookAnalysis, th: &YeduTheme, cx: &mut Context<YeduApp>) -> Div {
    let unit_col = match a.book.lang.spec().count_unit {
        hanstat_reading_core::lang::CountUnit::Syllables => "SYLLABLES",
        hanstat_reading_core::lang::CountUnit::Words => "WORDS",
        _ => "CHARACTERS",
    };
    let mut table = card(th).flex().flex_col().child(
        div()
            .rounded_t(px(CARD_INNER_RADIUS))
            .flex()
            .items_center()
            .px(th.sz(16.0))
            .py(px(10.0))
            .bg(with_alpha(th.mantle, 0.72))
            .border_b_1()
            .border_color(th.hairline)
            .text_size(gpui::rems(11.0 / 16.0))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(th.muted)
            .child(
                div()
                    .id("sec-hdr-inc")
                    .w(th.sz(44.0))
                    .flex_shrink_0()
                    .tooltip(tip(
                        "Include this section in book statistics and word counts",
                        th.dark,
                    ))
                    .child("INC"),
            )
            .child(div().w(th.sz(48.0)).flex_shrink_0().child("#"))
            .child(div().flex_1().min_w_0().child("SECTION"))
            .child(
                div()
                    .w(th.sz(118.0))
                    .flex_shrink_0()
                    .text_right()
                    .child(unit_col),
            )
            .child(
                div()
                    .w(th.sz(90.0))
                    .flex_shrink_0()
                    .text_right()
                    .child("OPEN"),
            ),
    );

    for (i, sec) in a.book.sections.iter().enumerate() {
        let inc = a.included.get(i).copied().unwrap_or(true);
        let chars: usize = a.overview.section_char_counts.get(i).copied().unwrap_or(0);
        let label = if sec.label.trim().is_empty() {
            format!("Section {}", i + 1)
        } else {
            sec.label.clone()
        };

        table = table.child(
            div()
                .flex()
                .items_center()
                .px(th.sz(16.0))
                .py(th.sz(8.0))
                .border_b_1()
                .border_color(with_alpha(th.hairline, 0.45))
                .child(
                    div().w(th.sz(44.0)).flex_shrink_0().child(
                        div()
                            .id(("sec-inc", i))
                            .w(th.sz(20.0))
                            .h(th.sz(20.0))
                            .rounded(px(5.0))
                            .bg(if inc { th.mauve } else { th.surface0 })
                            .border_1()
                            .border_color(if inc { th.mauve } else { th.surface2 })
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor(CursorStyle::PointingHand)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.toggle_book_section(i, cx);
                            }))
                            .when(inc, |d| {
                                d.child(icon(Icon::Confirm, 12.0, true, th.on_accent))
                            }),
                    ),
                )
                .child(
                    div()
                        .w(th.sz(48.0))
                        .flex_shrink_0()
                        .text_size(gpui::rems(12.0 / 16.0))
                        .text_color(th.muted)
                        .child(format!("{}", i + 1)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(gpui::rems(13.5 / 16.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(if inc { th.text } else { th.muted })
                        .truncate()
                        .child(label),
                )
                .child(
                    div()
                        .w(th.sz(118.0))
                        .flex_shrink_0()
                        .text_right()
                        .text_size(gpui::rems(12.5 / 16.0))
                        .text_color(th.subtext1)
                        .child(fmt_int(chars as u64)),
                )
                .child(
                    div()
                        .w(th.sz(90.0))
                        .flex_shrink_0()
                        .flex()
                        .justify_end()
                        .child(
                            button(
                                ("sec-read", i),
                                "Read",
                                Some(Icon::Reader),
                                ButtonVariant::Ghost,
                                false,
                                th,
                            )
                            .h(th.sz(26.0))
                            .px(th.sz(10.0))
                            .text_size(gpui::rems(12.0 / 16.0))
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    let target = this
                                        .store
                                        .open_book
                                        .as_ref()
                                        .and_then(|ob| {
                                            ob.chapters.iter().position(|c| c.spine_idx == i)
                                        })
                                        .unwrap_or(i);
                                    this.jump_reader_chapter(target, false, cx);
                                    this.navigate(Route::Reader, cx);
                                },
                            )),
                        ),
                ),
        );
    }
    table
}

fn render_korean_grammar(a: &FullBookAnalysis, th: &YeduTheme) -> Div {
    if a.report.grammar.is_empty() {
        return placeholder_message(
            Icon::Grammar,
            "No grammar patterns recorded",
            "Reanalyse this Korean book with Kiwi enabled to extract particle and ending grammar patterns.",
            None,
            th,
        );
    }
    let total_hits: u64 = a
        .report
        .grammar
        .iter()
        .map(|(_, c)| *c as u64)
        .sum::<u64>()
        .max(1);
    let mut table = card(th).flex().flex_col().child(
        div()
            .rounded_t(px(CARD_INNER_RADIUS))
            .flex()
            .items_center()
            .px(px(16.0))
            .py(px(10.0))
            .bg(with_alpha(th.mantle, 0.72))
            .border_b_1()
            .border_color(th.hairline)
            .text_size(gpui::rems(11.0 / 16.0))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(th.muted)
            .child(div().w(th.sz(52.0)).flex_shrink_0().child("#"))
            .child(div().flex_1().min_w_0().child(if a.book.lang.is_latin() {
                "GRAMMAR WORD"
            } else {
                "GRAMMAR PATTERN"
            }))
            .child(
                div()
                    .w(th.sz(100.0))
                    .flex_shrink_0()
                    .text_right()
                    .child("COUNT"),
            )
            .child(
                div()
                    .w(th.sz(80.0))
                    .flex_shrink_0()
                    .text_right()
                    .child("SHARE"),
            ),
    );
    for (i, (pat, cnt)) in a.report.grammar.iter().take(250).enumerate() {
        let pct = (*cnt as f64 / total_hits as f64) * 100.0;
        table = table.child(
            div()
                .flex()
                .items_center()
                .px(px(16.0))
                .py(px(7.0))
                .border_b_1()
                .border_color(with_alpha(th.hairline, 0.45))
                .child(
                    div()
                        .w(th.sz(52.0))
                        .text_size(th.sz(12.0))
                        .text_color(th.muted)
                        .child(format!("{}", i + 1)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(th.sz(14.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(th.text)
                        .child(pat.clone()),
                )
                .child(
                    div()
                        .w(th.sz(100.0))
                        .flex_shrink_0()
                        .text_right()
                        .text_size(th.sz(12.5))
                        .text_color(th.subtext1)
                        .child(fmt_int(*cnt as u64)),
                )
                .child(
                    div()
                        .w(th.sz(80.0))
                        .flex_shrink_0()
                        .text_right()
                        .text_size(th.sz(11.5))
                        .text_color(th.muted)
                        .child(format!("{pct:.2}%")),
                ),
        );
    }
    table
}

fn render_from_reading(
    app: &YeduApp,
    a: &FullBookAnalysis,
    th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> Div {
    let rb = app.store.known.read_book(&a.id);
    let min_c = app.plan_settings.read_min_count.max(1);
    let pct = app.plan_settings.read_percent.clamp(1, 100);
    let book_lang = a.book.lang;
    let words: Vec<(String, u32)> = if let Some(mark) = rb
        && !mark.words.is_empty()
    {
        let freq: std::collections::HashMap<&str, u32> = a
            .report
            .word_freq
            .iter()
            .map(|(w, c)| (w.as_str(), *c))
            .collect();
        mark.words
            .iter()
            .map(|w| (w.clone(), freq.get(w.as_str()).copied().unwrap_or(0)))
            .collect()
    } else {
        let mut eligible: Vec<(String, u32)> = a
            .report
            .word_freq
            .iter()
            .filter(|(w, c)| *c >= min_c && !a.knowledge.word(w).is_known())
            .map(|(w, c)| (w.clone(), *c))
            .collect();
        let take_n =
            ((eligible.len() as f64 * (pct as f64 / 100.0)).round() as usize).min(eligible.len());
        eligible.truncate(take_n);
        eligible
    };
    let banner = card(th)
        .p(px(14.0))
        .mb(px(10.0))
        .flex()
        .items_center()
        .justify_between()
        .gap(px(10.0))
        .child(
            div()
                .text_size(th.sz(12.5))
                .text_color(th.subtext1)
                .child(if rb.is_some() {
                    format!("Marked read — {} words credited from reading this book.", fmt_int(words.len() as u64))
                } else {
                    format!("Preview: marking this book read (≥{min_c}× · top {pct}%) would credit {} words.", fmt_int(words.len() as u64))
                }),
        );
    if words.is_empty() {
        return div()
            .flex()
            .flex_col()
            .child(banner)
            .child(placeholder_message(
                Icon::Reader,
                "No words from reading yet",
                "Mark this book as read or adjust the read-mark threshold in Vocabulary settings.",
                None,
                th,
            ));
    }
    let mut table = card(th).flex().flex_col();
    for (i, (w, c)) in words.iter().take(200).enumerate() {
        let wm = w.clone();
        let known = a.knowledge.word(w).is_known();
        table = table.child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .px(px(16.0))
                .py(px(7.0))
                .border_b_1()
                .border_color(with_alpha(th.hairline, 0.45))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.0))
                        .child(
                            div()
                                .w(th.sz(40.0))
                                .text_size(th.sz(11.5))
                                .text_color(th.muted)
                                .child(format!("{}", i + 1)),
                        )
                        .child(
                            div()
                                .text_size(th.sz(14.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(th.text)
                                .child(w.clone()),
                        )
                        .when(*c > 0, |d| {
                            d.child(
                                div()
                                    .text_size(th.sz(11.5))
                                    .text_color(th.muted)
                                    .child(format!("{c}×")),
                            )
                        }),
                )
                .child(if known {
                    pill_badge("Known", th.green, th.green_ink, th.dark).into_any_element()
                } else {
                    button(
                        ("fr-mk", i),
                        "Known",
                        Some(Icon::KnownWord),
                        ButtonVariant::Secondary,
                        false,
                        th,
                    )
                    .h(th.sz(24.0))
                    .px(px(8.0))
                    .text_size(th.sz(11.0))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.mark_word_known_for(&wm, book_lang, cx);
                    }))
                    .into_any_element()
                }),
        );
    }
    div().flex().flex_col().child(banner).child(table)
}

fn render_analysis_notes(a: &FullBookAnalysis, th: &YeduTheme) -> Div {
    if a.report.notes.is_empty() {
        return placeholder_message(
            Icon::Info,
            "No analysis notes",
            "No special notes or warnings were emitted while analysing this book.",
            None,
            th,
        );
    }
    let mut box_el = card(th)
        .p(px(18.0))
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(kicker("ANALYSIS NOTES", th.subtext1));
    for note in &a.report.notes {
        box_el = box_el.child(
            div()
                .px(px(12.0))
                .py(px(9.0))
                .rounded(px(8.0))
                .bg(th.mantle)
                .border_1()
                .border_color(th.hairline)
                .text_size(th.sz(12.5))
                .text_color(th.subtext1)
                .child(note.clone()),
        );
    }
    box_el
}

fn render_name_suggestions(
    app: &YeduApp,
    a: &FullBookAnalysis,
    th: &YeduTheme,
    window: &Window,
    cx: &mut Context<YeduApp>,
) -> Div {
    if a.suggestions.is_empty() {
        return placeholder_message(
            Icon::ProperName,
            "No split names suggested",
            "No split character names or custom book terms were detected for this book.",
            None,
            th,
        );
    }

    let raw_q = app.book_sug_search.read(cx).value.trim().to_lowercase();
    let search_bar = app.book_sug_search.update(cx, |i, cx| {
        i.render_with_theme(th, window, cx).into_any_element()
    });
    let filtered: Vec<&hanstat::discover::Candidate> = a
        .suggestions
        .iter()
        .filter(|c| raw_q.is_empty() || c.word.to_lowercase().contains(&raw_q))
        .collect();
    let sel_words: Vec<String> = a
        .suggestions
        .iter()
        .filter(|c| app.book_sug_selected.contains(&c.word))
        .map(|c| c.word.clone())
        .collect();
    let sel_occ: u64 = a
        .suggestions
        .iter()
        .filter(|c| app.book_sug_selected.contains(&c.word))
        .map(|c| c.occurrences as u64)
        .sum();
    let lift_pct = (sel_occ as f64 / a.report.words_total.max(1) as f64) * 100.0;
    let rec_words: Vec<String> = a
        .suggestions
        .iter()
        .filter(|c| c.recommended)
        .map(|c| c.word.clone())
        .collect();
    let all_filtered_words: Vec<String> = filtered.iter().map(|c| c.word.clone()).collect();

    let toolbar = card(th)
        .p(px(12.0))
        .mb(px(12.0))
        .flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(px(10.0))
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(8.0))
                .child(div().w(th.sz(220.0)).child(search_bar))
                .child(
                    button(
                        "sug-tick-best",
                        format!("Tick best guesses ({})", rec_words.len()),
                        Some(Icon::Selected),
                        ButtonVariant::Secondary,
                        rec_words.is_empty(),
                        th,
                    )
                    .h(th.sz(28.0))
                    .px(px(9.0))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        for w in &rec_words {
                            this.book_sug_selected.insert(w.clone());
                        }
                        cx.notify();
                    })),
                )
                .child(
                    button(
                        "sug-sel-all",
                        "Select shown",
                        None,
                        ButtonVariant::Ghost,
                        all_filtered_words.is_empty(),
                        th,
                    )
                    .h(th.sz(28.0))
                    .px(px(8.0))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        for w in &all_filtered_words {
                            this.book_sug_selected.insert(w.clone());
                        }
                        cx.notify();
                    })),
                )
                .when(!sel_words.is_empty(), |row| {
                    row.child(
                        button(
                            "sug-sel-clr",
                            "Clear",
                            None,
                            ButtonVariant::Ghost,
                            false,
                            th,
                        )
                        .h(th.sz(28.0))
                        .px(px(8.0))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.book_sug_selected.clear();
                            cx.notify();
                        })),
                    )
                }),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .when(!sel_words.is_empty(), |row| {
                    let bulk = sel_words.clone();
                    row.child(pill_badge(
                        format!("+{lift_pct:.2}% projected coverage"),
                        th.green,
                        th.green_ink,
                        th.dark,
                    ))
                    .child(
                        button(
                            "sug-add-sel",
                            format!("Add selected ({})", sel_words.len()),
                            Some(Icon::ProperName),
                            ButtonVariant::Primary,
                            false,
                            th,
                        )
                        .h(th.sz(28.0))
                        .px(px(10.0))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.add_selected_user_names(bulk.clone(), cx);
                        })),
                    )
                }),
        );

    let limit = app.book_sug_limit.max(80);
    let mut table = card(th).flex().flex_col().child(
        div()
            .rounded_t(px(CARD_INNER_RADIUS))
            .flex()
            .items_center()
            .px(th.sz(16.0))
            .py(px(10.0))
            .bg(with_alpha(th.mantle, 0.72))
            .border_b_1()
            .border_color(th.hairline)
            .text_size(gpui::rems(11.0 / 16.0))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(th.muted)
            .child(div().w(th.sz(36.0)).flex_shrink_0().child("SEL"))
            .child(div().w(th.sz(44.0)).flex_shrink_0().child("#"))
            .child(div().flex_1().min_w_0().child("SUGGESTED NAME / TERM"))
            .child(
                div()
                    .w(th.sz(100.0))
                    .flex_shrink_0()
                    .text_right()
                    .child("TOTAL"),
            )
            .child(
                div()
                    .id("sug-hdr-split")
                    .w(th.sz(100.0))
                    .flex_shrink_0()
                    .text_right()
                    .tooltip(tip(
                        "Occurrences where the segmenter split this name into separate pieces",
                        th.dark,
                    ))
                    .child("SPLIT"),
            )
            .child(
                div()
                    .w(th.sz(142.0))
                    .flex_shrink_0()
                    .text_right()
                    .child("ACTION"),
            ),
    );

    for (i, cand) in filtered.iter().take(limit).enumerate() {
        let word_add = cand.word.clone();
        let word_tog = cand.word.clone();
        let checked = app.book_sug_selected.contains(&cand.word);
        table = table.child(
            div()
                .flex()
                .items_center()
                .px(th.sz(16.0))
                .py(th.sz(8.0))
                .border_b_1()
                .border_color(with_alpha(th.hairline, 0.45))
                .child(
                    div().w(th.sz(36.0)).flex_shrink_0().child(
                        div()
                            .id(("sug-chk", i))
                            .w(th.sz(18.0))
                            .h(th.sz(18.0))
                            .rounded(px(4.0))
                            .bg(if checked { th.mauve } else { th.surface0 })
                            .border_1()
                            .border_color(if checked { th.mauve } else { th.surface2 })
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor(CursorStyle::PointingHand)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if !this.book_sug_selected.remove(&word_tog) {
                                    this.book_sug_selected.insert(word_tog.clone());
                                }
                                cx.notify();
                            }))
                            .when(checked, |d| {
                                d.child(icon(Icon::Confirm, 11.0, true, th.on_accent))
                            }),
                    ),
                )
                .child(
                    div()
                        .w(th.sz(44.0))
                        .flex_shrink_0()
                        .text_size(gpui::rems(12.0 / 16.0))
                        .text_color(th.muted)
                        .child(format!("{}", i + 1)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            div()
                                .truncate()
                                .text_size(gpui::rems(15.0 / 16.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(th.text)
                                .child(cand.word.clone()),
                        )
                        .when(cand.recommended, |d| {
                            d.child(pill_badge("Best guess", th.peach, th.peach_ink, th.dark))
                        }),
                )
                .child(
                    div()
                        .w(th.sz(100.0))
                        .flex_shrink_0()
                        .text_right()
                        .text_size(gpui::rems(12.5 / 16.0))
                        .text_color(th.subtext1)
                        .child(fmt_int(cand.occurrences as u64)),
                )
                .child(
                    div()
                        .w(th.sz(100.0))
                        .flex_shrink_0()
                        .text_right()
                        .text_size(gpui::rems(12.5 / 16.0))
                        .text_color(th.peach_ink)
                        .child(fmt_int(cand.split_occurrences() as u64)),
                )
                .child(
                    div()
                        .w(th.sz(142.0))
                        .flex_shrink_0()
                        .flex()
                        .justify_end()
                        .child(
                            button(
                                ("add-name", i),
                                "Add name",
                                Some(Icon::ProperName),
                                ButtonVariant::Secondary,
                                false,
                                th,
                            )
                            .h(th.sz(26.0))
                            .px(th.sz(10.0))
                            .text_size(gpui::rems(11.5 / 16.0))
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.add_user_name(&word_add, cx);
                                },
                            )),
                        ),
                ),
        );
    }

    if filtered.len() > limit {
        let rem = filtered.len() - limit;
        table = table.child(
            div().p(px(12.0)).flex().justify_center().child(
                button(
                    "bsug-load-more",
                    format!("Show more (+80 · {} remaining)", fmt_int(rem as u64)),
                    None,
                    ButtonVariant::Secondary,
                    false,
                    th,
                )
                .h(th.sz(30.0))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.book_sug_limit += 80;
                    cx.notify();
                })),
            ),
        );
    }

    div().flex().flex_col().child(toolbar).child(table)
}

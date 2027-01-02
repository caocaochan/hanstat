//! Additional studio modals:
//! - Book analysis PNG export (general or personal, with live preview)
//! - Quote Card PNG Export (live offscreen preview + 11 themes + 3 aspects)
//! - Online Catalogues (DuChinese, JJWXC, Slow Chinese, Duru) & `.hbook` Audio Packages
//! - What's New release notes

use crate::app::{CatalogueTab, DuSort, YeduApp};
use crate::catalogues_backend::{duchinese_account_email, duchinese_signed_in, duru_catalogue};
use crate::components::{
    ButtonVariant, button, card, icon_button, kicker, modal_frame, pill_badge, pill_shell,
    segmented_item, segmented_track, text_input, tip, toggle_switch,
};
use crate::icons::{Icon, icon};
use crate::quote_export::{QuoteAspect, rgba_to_render_image};
use crate::theme::{READER_THEMES, ReaderThemeGpui, YeduTheme, resolve_reader_theme, with_alpha};
use gpui::{Context, CursorStyle, Div, FontWeight, Window, div, img, prelude::*, px};
use std::collections::HashSet;

pub fn render_report_modal(app: &YeduApp, th: &YeduTheme, cx: &mut Context<YeduApp>) -> Div {
    use crate::book_report_export::{PRINT_SCALE, THEMES, WIDTH};
    let Some(dialog) = &app.report_dialog else {
        return div();
    };
    let personal = dialog.personal;
    let ready = dialog.preview.is_some();
    let mut preview = div()
        .flex_1()
        .min_w_0()
        .h_full()
        .bg(th.mantle)
        .p(th.sz(18.))
        .flex()
        .items_center()
        .justify_center()
        .text_color(th.subtext1);
    if let Some(image) = &dialog.preview {
        preview = preview.child(
            img(image.clone())
                .size_full()
                .object_fit(gpui::ObjectFit::Contain),
        );
    } else if let Some(error) = dialog.error() {
        preview = preview.child(
            div()
                .text_color(th.red_ink)
                .child(format!("Couldn’t prepare the report. {error}")),
        );
    } else {
        preview = preview.child(if personal {
            "Preparing personal report…"
        } else {
            "Preparing book statistics…"
        });
    }
    let mut editions = segmented_track(th);
    for (mode, label) in [(false, "General"), (true, "Personal")] {
        editions = editions.child(
            segmented_item(("report-mode", mode as usize), label, personal == mode, th)
                .flex_1()
                .on_click(cx.listener(move |app, _, _, cx| {
                    if let Some(dialog) = &mut app.report_dialog
                        && dialog.personal != mode
                    {
                        dialog.personal = mode;
                        app.refresh_report_preview(cx);
                    }
                })),
        );
    }
    let mut themes = div().flex().flex_col().gap(th.sz(7.));
    for (i, id) in THEMES.into_iter().enumerate() {
        let t = crate::theme::reader_theme_by_id(id);
        let selected = dialog.theme == id;
        let mut row = div()
            .id(("report-color", i))
            .w_full()
            .h(th.sz(44.))
            .flex_none()
            .rounded(th.sz(9.))
            .bg(t.page())
            .border_2()
            .border_color(if selected { t.accent() } else { th.hairline })
            .cursor(CursorStyle::PointingHand)
            .hover(move |el| el.border_color(t.accent()))
            .flex()
            .items_center()
            .gap(th.sz(7.))
            .px(th.sz(13.))
            .text_color(t.ink())
            .child(
                div()
                    .flex_1()
                    .font_weight(FontWeight::MEDIUM)
                    .child(t.name.trim_start_matches("Catppuccin ")),
            );
        if selected {
            row = row.child(icon(Icon::Confirm, 15., false, t.ink()));
        }
        for color in [t.accent, t.cyan, t.orange, t.red] {
            row = row.child(div().size(th.sz(11.)).rounded_full().bg(gpui::rgb(color)));
        }
        themes = themes.child(row.on_click(cx.listener(move |app, _, _, cx| {
            if let Some(dialog) = &mut app.report_dialog
                && dialog.theme != id
            {
                dialog.theme = id;
                app.refresh_report_preview(cx);
            }
        })));
    }
    let info = if personal {
        "Includes your reading speed and estimated time. When available, it also shows your vocabulary sources, coverage, difficulty and unknown words."
    } else {
        "Book statistics for the selected sections. Excludes reading speed, time estimates and vocabulary data. Counts can differ because personal dictionaries are ignored."
    };
    let dimensions = dialog.data().map_or_else(String::new, |data| {
        format!(
            "{} × {} px",
            WIDTH * PRINT_SCALE,
            data.height() * PRINT_SCALE
        )
    });
    let controls = div()
        .w(th.sz(328.))
        .max_w(gpui::relative(0.52))
        .h_full()
        .flex_none()
        .border_l_1()
        .border_color(th.hairline)
        .flex()
        .flex_col()
        .text_size(gpui::rems(13. / 16.))
        .text_color(th.subtext1)
        .child(
            div()
                .id("report-options")
                .min_h_0()
                .flex_1()
                .overflow_y_scroll()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(th.sz(12.))
                        .p(th.sz(22.))
                        .child(kicker("REPORT", th.muted))
                        .child(editions)
                        .child(div().line_height(th.sz(19.)).child(info))
                        .child(
                            div()
                                .mt(th.sz(8.))
                                .child(kicker("CATPPUCCIN THEME", th.muted)),
                        )
                        .child(themes),
                ),
        )
        .child(
            div()
                .flex_none()
                .border_t_1()
                .border_color(th.hairline)
                .p(th.sz(18.))
                .flex()
                .flex_col()
                .gap(th.sz(10.))
                .items_center()
                .child(dimensions)
                .child(
                    button(
                        "report-save",
                        if personal {
                            "Save personal PNG…"
                        } else {
                            "Save general PNG…"
                        },
                        Some(Icon::SaveFile),
                        ButtonVariant::Primary,
                        !ready,
                        th,
                    )
                    .w_full()
                    .on_click(cx.listener(|app, _, _, cx| app.save_book_report_png(cx))),
                ),
        );
    modal_frame(
        934.0,
        Some(746.0),
        "Export report PNG",
        None,
        modal_close_btn(th, cx),
        div()
            .min_h_0()
            .flex_1()
            .flex()
            .child(preview)
            .child(controls)
            .into_any_element(),
        None,
        th,
    )
}

/// Interactive Audiobook Export dialog with voice/format selection, per-chapter
/// cached-audio indicators, chapter checkboxes, and `.srt`/`.vtt` subtitle toggles.
pub fn render_audiobook_export_modal(
    app: &mut YeduApp,
    th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> Div {
    use crate::app::{AudiobookChapterBadge, Route};
    let Some(dialog) = app.audiobook_export.clone() else {
        return div();
    };
    let voices = dialog
        .scan
        .as_ref()
        .map(|s| s.voices.clone())
        .unwrap_or_default();
    let selected_voice = dialog.selected_voice().cloned();
    let total_chapters = dialog.chapters.len();
    let checked_count = dialog.chapters.iter().filter(|c| c.checked).count();
    let checked_with_audio = dialog
        .chapters
        .iter()
        .enumerate()
        .filter(|&(i, c)| c.checked && dialog.chapter_has_selected_audio(i))
        .count();
    let any_with_audio = (0..total_chapters).any(|i| dialog.chapter_has_selected_audio(i));
    let can_export = !dialog.scanning && !dialog.exporting && checked_with_audio > 0;

    let ent = cx.entity();
    let accent = th.mauve;
    let accent_ink = th.mauve_ink;
    let text_col = th.text;
    let muted = th.muted;
    let subtext = th.subtext1;
    let yellow_ink = th.yellow_ink;
    let yellow_bg = with_alpha(th.yellow, 0.14);
    let accent_bg = with_alpha(th.mauve, 0.14);
    let hover = with_alpha(th.text, 0.06);
    let dark = th.dark;
    let scanning = dialog.scanning;

    let list = gpui::uniform_list(
        "audiobook-export-chapters",
        total_chapters,
        move |range, _, cx| {
            let app = ent.read(cx);
            let Some(d) = &app.audiobook_export else {
                return Vec::new();
            };
            range
                .map(|i| {
                    let ch = &d.chapters[i];
                    let checked = ch.checked;
                    let badge = d.chapter_badge(i);
                    let has_audio = matches!(
                        badge,
                        AudiobookChapterBadge::Ready(_) | AudiobookChapterBadge::Partial { .. }
                    );
                    let ent = ent.clone();
                    let status_el = if scanning {
                        div()
                            .text_size(gpui::rems(11.0 / 16.0))
                            .text_color(muted)
                            .child("…")
                    } else {
                        match badge {
                            AudiobookChapterBadge::Ready(lbl) => div()
                                .px(px(7.0))
                                .py(px(2.0))
                                .rounded(px(999.0))
                                .bg(accent_bg)
                                .text_size(gpui::rems(11.0 / 16.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(accent_ink)
                                .child(lbl),
                            AudiobookChapterBadge::Partial { cached, total } => div()
                                .px(px(7.0))
                                .py(px(2.0))
                                .rounded(px(999.0))
                                .bg(yellow_bg)
                                .text_size(gpui::rems(11.0 / 16.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(yellow_ink)
                                .child(format!("{cached}/{total} lines")),
                            AudiobookChapterBadge::OtherVoice => div()
                                .text_size(gpui::rems(11.0 / 16.0))
                                .text_color(muted)
                                .child("Other voice"),
                            AudiobookChapterBadge::None => div()
                                .text_size(gpui::rems(11.0 / 16.0))
                                .text_color(muted)
                                .child("No audio"),
                        }
                    };
                    div()
                        .id(("ab-exp-ch", i))
                        .w_full()
                        .h(gpui::rems(34.0 / 16.0))
                        .px(px(10.0))
                        .rounded(px(7.0))
                        .flex()
                        .items_center()
                        .gap(px(10.0))
                        .cursor(CursorStyle::PointingHand)
                        .hover(move |s| s.bg(hover))
                        .on_click(move |_, _, cx| {
                            ent.update(cx, |app, cx| {
                                if let Some(dlg) = &mut app.audiobook_export
                                    && let Some(item) = dlg.chapters.get_mut(i)
                                {
                                    item.checked = !item.checked;
                                    dlg.error = None;
                                    cx.notify();
                                }
                            });
                        })
                        .child(
                            div()
                                .flex_none()
                                .size(gpui::rems(1.0))
                                .rounded(px(4.0))
                                .border_1()
                                .border_color(if checked { accent } else { muted })
                                .flex()
                                .items_center()
                                .justify_center()
                                .when(checked, |d| {
                                    d.bg(with_alpha(accent, 0.16)).child(icon(
                                        Icon::Confirm,
                                        12.0,
                                        true,
                                        accent,
                                    ))
                                }),
                        )
                        .child(
                            div()
                                .id(("ab-exp-lbl", i))
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(gpui::rems(13.0 / 16.0))
                                .text_color(if has_audio || scanning {
                                    text_col
                                } else {
                                    subtext
                                })
                                .tooltip(tip(ch.label.clone(), dark))
                                .child(ch.label.clone()),
                        )
                        .child(status_el)
                })
                .collect()
        },
    )
    .track_scroll(app.nested_list_scroll("audiobook-export-chapters"))
    .flex_1()
    .min_h_0()
    .w_full();

    let mut body = div()
        .id("ab-export-body")
        .flex_1()
        .min_w_0()
        .min_h_0()
        .overflow_y_scroll()
        .p(th.sz(18.0))
        .flex()
        .flex_col()
        .gap(th.sz(12.0))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(10.0))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(gpui::rems(13.5 / 16.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(th.text)
                        .child(dialog.title.clone()),
                )
                .when_some(selected_voice.as_ref(), |d, v| {
                    d.child(pill_badge(
                        format!("{} (.{})", v.format.label(), v.format.ext()),
                        th.mauve,
                        th.mauve_ink,
                        th.dark,
                    ))
                }),
        );

    // Voice / audio source selector when multiple sources exist, or summary pill
    if !dialog.scanning && !voices.is_empty() {
        let mut voice_row = div().flex().flex_wrap().items_center().gap(px(6.0));
        for (idx, v) in voices.iter().enumerate() {
            let active = idx == dialog.selected_voice_idx;
            let lbl = format!(
                "{} · .{} ({} ch)",
                v.label,
                v.format.ext(),
                v.chapters_with_audio
            );
            voice_row = voice_row.child(
                div()
                    .id(("ab-voice-opt", idx))
                    .px(px(10.0))
                    .py(px(5.0))
                    .rounded(px(8.0))
                    .border_1()
                    .border_color(if active { th.mauve } else { th.hairline })
                    .bg(if active {
                        with_alpha(th.mauve, 0.14)
                    } else {
                        th.surface0
                    })
                    .text_size(gpui::rems(12.0 / 16.0))
                    .font_weight(if active {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::NORMAL
                    })
                    .text_color(if active { th.mauve_ink } else { th.text })
                    .cursor(CursorStyle::PointingHand)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.select_audiobook_export_voice(idx, cx);
                    }))
                    .child(lbl),
            );
        }
        body = body.child(
            div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(kicker("AUDIO SOURCE", th.muted))
                .child(voice_row),
        );
    }

    // Empty-audio guidance banner
    if !dialog.scanning && voices.is_empty() {
        body = body.child(
            div()
                .w_full()
                .p(px(12.0))
                .rounded(px(10.0))
                .bg(with_alpha(th.yellow, 0.12))
                .border_1()
                .border_color(with_alpha(th.yellow, 0.35))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(gpui::rems(12.5 / 16.0))
                        .line_height(gpui::rems(18.0 / 16.0))
                        .text_color(th.text)
                        .child(
                            "No cached or built-in chapter audio found for this book yet. Pre-generate chapters in the Reader (Read Aloud → Select chapters) first.",
                        ),
                )
                .child(
                    button(
                        "ab-open-reader",
                        "Open Reader",
                        Some(Icon::Reader),
                        ButtonVariant::Secondary,
                        false,
                        th,
                    )
                    .flex_none()
                    .on_click(cx.listener(|this, _, win, cx| {
                        this.close_active_modal(Some(win), cx);
                        this.audiobook_export = None;
                        this.route = Route::Reader;
                        this.reader_tts_open = true;
                        this.pick_tts_chapters(cx);
                    })),
                ),
        );
    }

    // Chapter selection header + quick buttons
    body = body
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(gpui::rems(12.0 / 16.0))
                        .text_color(th.subtext1)
                        .child(if dialog.scanning {
                            "Scanning cached chapter audio…".to_owned()
                        } else {
                            format!(
                                "{checked_count} of {total_chapters} chapters selected ({checked_with_audio} with audio)"
                            )
                        }),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .when(!dialog.scanning && any_with_audio, |d| {
                            d.child(
                                button(
                                    "ab-sel-audio",
                                    "With audio",
                                    None,
                                    ButtonVariant::Ghost,
                                    false,
                                    th,
                                )
                                .h(th.sz(26.0))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if let Some(dlg) = &mut this.audiobook_export {
                                        dlg.select_chapters_with_audio();
                                        dlg.error = None;
                                        cx.notify();
                                    }
                                })),
                            )
                        })
                        .child(
                            button("ab-sel-all", "All", None, ButtonVariant::Ghost, false, th)
                                .h(th.sz(26.0))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if let Some(dlg) = &mut this.audiobook_export {
                                        for c in &mut dlg.chapters {
                                            c.checked = true;
                                        }
                                        dlg.error = None;
                                        cx.notify();
                                    }
                                })),
                        )
                        .child(
                            button("ab-sel-none", "None", None, ButtonVariant::Ghost, false, th)
                                .h(th.sz(26.0))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if let Some(dlg) = &mut this.audiobook_export {
                                        for c in &mut dlg.chapters {
                                            c.checked = false;
                                        }
                                        dlg.error = None;
                                        cx.notify();
                                    }
                                })),
                        ),
                ),
        )
        .child(
            div()
                .flex_1()
                .min_h(th.sz(200.0))
                .rounded(px(10.0))
                .bg(th.mantle)
                .border_1()
                .border_color(th.hairline)
                .p(px(6.0))
                .flex()
                .flex_col()
                .child(list),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(16.0))
                        .child(
                            div()
                                .id("ab-toggle-srt")
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .cursor(CursorStyle::PointingHand)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if let Some(dlg) = &mut this.audiobook_export {
                                        dlg.include_srt = !dlg.include_srt;
                                        cx.notify();
                                    }
                                }))
                                .child(toggle_switch("ab-sw-srt", dialog.include_srt, th))
                                .child(
                                    div()
                                        .text_size(gpui::rems(12.5 / 16.0))
                                        .text_color(th.text)
                                        .child("Include .srt subtitles"),
                                ),
                        )
                        .child(
                            div()
                                .id("ab-toggle-vtt")
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .cursor(CursorStyle::PointingHand)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if let Some(dlg) = &mut this.audiobook_export {
                                        dlg.include_vtt = !dlg.include_vtt;
                                        cx.notify();
                                    }
                                }))
                                .child(toggle_switch("ab-sw-vtt", dialog.include_vtt, th))
                                .child(
                                    div()
                                        .text_size(gpui::rems(12.5 / 16.0))
                                        .text_color(th.text)
                                        .child("Include .vtt subtitles"),
                                ),
                        ),
                )
                .child(
                    div()
                        .text_size(gpui::rems(11.5 / 16.0))
                        .text_color(th.muted)
                        .child("Includes chapter markers & cover art"),
                ),
        )
        .when_some(dialog.error.clone(), |d, err| {
            d.child(
                div()
                    .w_full()
                    .min_w_0()
                    .p(px(10.0))
                    .rounded(px(8.0))
                    .bg(with_alpha(th.red, 0.12))
                    .border_1()
                    .border_color(with_alpha(th.red, 0.36))
                    .text_size(gpui::rems(12.5 / 16.0))
                    .line_height(gpui::rems(18.0 / 16.0))
                    .text_color(th.red_ink)
                    .child(err),
            )
        });

    let export_btn_label = if dialog.exporting {
        "Exporting…".to_owned()
    } else if let Some(v) = &selected_voice {
        format!(
            "Export {} Audiobook ({checked_with_audio} ch)…",
            v.format.label()
        )
    } else {
        "Export Audiobook…".to_owned()
    };

    let footer = div()
        .flex()
        .flex_wrap()
        .items_center()
        .justify_end()
        .gap(px(10.0))
        .child(
            button(
                "ab-cancel",
                "Cancel",
                None,
                ButtonVariant::Secondary,
                dialog.exporting,
                th,
            )
            .on_click(cx.listener(|this, _, win, cx| {
                this.close_active_modal(Some(win), cx);
            })),
        )
        .child(
            button(
                "ab-export-go",
                export_btn_label,
                Some(Icon::Audiobook),
                ButtonVariant::Primary,
                !can_export,
                th,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.run_audiobook_export(cx);
            })),
        );

    modal_frame(
        620.0,
        Some(600.0),
        "Export Audiobook",
        None,
        modal_close_btn(th, cx),
        body.into_any_element(),
        Some(footer.into_any_element()),
        th,
    )
}

/// Live Quote Card PNG Export modal (Horizontal & Vertical `vertical-rl`, editable metadata, built-in & custom themes).
pub fn render_quote_modal(
    app: &mut YeduApp,
    th: &YeduTheme,
    window: &Window,
    cx: &mut Context<YeduApp>,
) -> Div {
    let rth = resolve_reader_theme(&app.quote_theme_id, &app.custom_themes);
    let aspect = app.quote_aspect;
    let quote_text = app.quote_text.clone();
    let book_title = app.quote_book_title.clone();
    let ch_label = app.quote_chapter_label.clone();
    let opts = app.quote_options(cx);

    // Render crisp preview image (cached per state key)
    let key = format!(
        "{}|{:?}|{}|{}|{}|{}|{}|{}|{:?}|{:?}|{}|{}|{}",
        app.quote_theme_id,
        aspect,
        quote_text,
        book_title,
        opts.vertical,
        opts.use_sans,
        opts.author,
        opts.date,
        app.quote_font_name,
        app.quote_title_font_name,
        opts.show_chapter,
        opts.show_date,
        opts.show_seal,
    );
    if app.quote_preview_key != key || app.quote_preview.is_none() {
        let (rgba, overflowed) = crate::quote_export::render_quote_card_rgba_ex(
            &quote_text,
            &book_title,
            &ch_label,
            aspect,
            &opts,
            &rth,
        );
        app.quote_overflow = overflowed;
        let thumb = image::DynamicImage::ImageRgba8(rgba)
            .thumbnail(420, 420)
            .to_rgba8();
        let w = thumb.width() as f32;
        let h = thumb.height() as f32;
        app.quote_preview = Some((rgba_to_render_image(thumb), w, h));
        app.quote_preview_key = key;
    }

    let preview_el = if let Some((rimg, pw, ph)) = app.quote_preview.clone() {
        let max_box = 350.0_f32 * th.ui_scale;
        let scale = (max_box / pw.max(1.0)).min(max_box / ph.max(1.0)).min(1.0);
        div()
            .rounded(px(12.0))
            .overflow_hidden()
            .border_1()
            .border_color(th.hairline)
            .shadow(th.card_shadow())
            .child(img(rimg).w(px(pw * scale)).h(px(ph * scale)))
    } else {
        div()
    };

    let reader_th_id = app.reader_theme_id.clone();
    let mut swatches = div().flex().flex_wrap().gap(px(6.0)).child(
        div()
            .id("qtheme-follow")
            .px(px(9.0))
            .py(px(5.0))
            .rounded(px(7.0))
            .bg(th.surface0)
            .border_2()
            .border_color(if app.quote_theme_id == reader_th_id {
                th.mauve
            } else {
                th.hairline
            })
            .cursor(CursorStyle::PointingHand)
            .text_size(gpui::rems(11.0 / 16.0))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(th.text)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.quote_theme_id = this.reader_theme_id.clone();
                this.save_quote_prefs();
                cx.notify();
            }))
            .child("Reader page"),
    );
    for (i, t) in READER_THEMES.iter().enumerate() {
        let active = app.quote_theme_id == t.id;
        let id_str = t.id;
        swatches = swatches.child(
            div()
                .id(("qtheme", i))
                .px(px(9.0))
                .py(px(5.0))
                .rounded(px(7.0))
                .bg(t.page())
                .border_2()
                .border_color(if active { t.accent() } else { t.border() })
                .cursor(CursorStyle::PointingHand)
                .text_size(gpui::rems(11.0 / 16.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(t.ink())
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.quote_theme_id = id_str.to_owned();
                    this.save_quote_prefs();
                    cx.notify();
                }))
                .child(t.name),
        );
    }
    for (ci, ct) in app.custom_themes.iter().enumerate() {
        let active = app.quote_theme_id == ct.id;
        let rt = ct.to_reader_theme();
        let cid = ct.id.clone();
        swatches = swatches.child(
            div()
                .id(("qctheme", ci))
                .px(px(9.0))
                .py(px(5.0))
                .rounded(px(7.0))
                .bg(rt.page())
                .border_2()
                .border_color(if active { rt.accent() } else { rt.border() })
                .cursor(CursorStyle::PointingHand)
                .text_size(gpui::rems(11.0 / 16.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rt.ink())
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.quote_theme_id = cid.clone();
                    this.save_quote_prefs();
                    cx.notify();
                }))
                .child(ct.name.clone()),
        );
    }

    let font_names: Vec<String> = app
        .reader_fonts
        .iter()
        .filter(|f| !f.paths.is_empty())
        .map(|f| f.name.clone())
        .collect();
    let q_font_label = app
        .quote_font_name
        .as_deref()
        .unwrap_or(if app.quote_use_sans {
            "Sans"
        } else {
            "WenKai (Default)"
        })
        .to_owned();
    let t_font_label = match app.quote_title_font_name.as_deref() {
        Some(hanstat_sync::lan::QUOTE_TITLE_SAME) => "Same as quote".to_owned(),
        Some(name) => name.to_owned(),
        None => "WenKai (Default)".to_owned(),
    };
    let font_names_q = font_names.clone();
    let font_names_t = font_names;
    let is_overflow = app.quote_overflow;

    modal_frame(
        880.0,
        Some(580.0),
        "Export Quote Card",
        None,
        modal_close_btn(th, cx),
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .child(
                // Left: live rendered card preview
                div()
                    .w(th.sz(390.0))
                    .flex_none()
                    .h_full()
                    .rounded_bl(px(crate::components::CARD_INNER_RADIUS))
                    .bg(th.mantle)
                    .border_r_1()
                    .border_color(th.hairline)
                    .flex()
                    .items_center()
                    .justify_center()
                    .p(th.sz(20.0))
                    .child(preview_el),
            )
            .child(
                // Right: scrollable controls + sticky footer
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .id("quote-ctrl-scroll")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .p(px(24.0))
                            .flex()
                            .flex_col()
                            .gap(px(16.0))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(6.0))
                                    .child(kicker("ASPECT RATIO", th.muted))
                                    .child(
                                        segmented_track(th)
                                            .child(
                                                segmented_item(
                                                    "qa-sq",
                                                    "Square",
                                                    aspect == QuoteAspect::Square,
                                                    th,
                                                )
                                                .flex_1()
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.quote_aspect = QuoteAspect::Square;
                                                    this.save_quote_prefs();
                                                    cx.notify();
                                                })),
                                            )
                                            .child(
                                                segmented_item(
                                                    "qa-hz",
                                                    "Horizontal",
                                                    aspect == QuoteAspect::Horizontal,
                                                    th,
                                                )
                                                .flex_1()
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.quote_aspect = QuoteAspect::Horizontal;
                                                    this.save_quote_prefs();
                                                    cx.notify();
                                                })),
                                            )
                                            .child(
                                                segmented_item(
                                                    "qa-vt",
                                                    "Vertical",
                                                    aspect == QuoteAspect::Vertical,
                                                    th,
                                                )
                                                .flex_1()
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.quote_aspect = QuoteAspect::Vertical;
                                                    this.save_quote_prefs();
                                                    cx.notify();
                                                })),
                                            ),
                                    ),
                            )
                            .when(is_overflow, |d| {
                                d.child(
                                    div()
                                        .px(px(10.0))
                                        .py(px(7.0))
                                        .rounded(px(8.0))
                                        .bg(with_alpha(th.peach, 0.16))
                                        .border_1()
                                        .border_color(with_alpha(th.peach, 0.40))
                                        .text_size(gpui::rems(11.5 / 16.0))
                                        .text_color(th.peach_ink)
                                        .child("This excerpt is long and was trimmed to fit — try Vertical aspect or shorten the quote."),
                                )
                            })
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(6.0))
                                    .child(kicker("WRITING DIRECTION", th.muted))
                                    .child(
                                        segmented_track(th)
                                            .child(
                                                segmented_item(
                                                    "qd-follow",
                                                    "Follow reader",
                                                    app.quote_direction_follow,
                                                    th,
                                                )
                                                .flex_1()
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.quote_direction_follow = true;
                                                    this.quote_vertical = this.reader_layout
                                                        == crate::app::ReaderLayoutMode::Vertical;
                                                    this.save_quote_prefs();
                                                    cx.notify();
                                                })),
                                            )
                                            .child(
                                                segmented_item(
                                                    "qd-hz",
                                                    "Horizontal",
                                                    !app.quote_direction_follow
                                                        && !app.quote_vertical,
                                                    th,
                                                )
                                                .flex_1()
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.quote_direction_follow = false;
                                                    this.quote_vertical = false;
                                                    this.save_quote_prefs();
                                                    cx.notify();
                                                })),
                                            )
                                            .child(
                                                segmented_item(
                                                    "qd-vt",
                                                    "Vertical 竖排",
                                                    !app.quote_direction_follow
                                                        && app.quote_vertical,
                                                    th,
                                                )
                                                .flex_1()
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.quote_direction_follow = false;
                                                    this.quote_vertical = true;
                                                    this.save_quote_prefs();
                                                    cx.notify();
                                                })),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap(px(10.0))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w(th.sz(170.0))
                                            .flex()
                                            .flex_col()
                                            .gap(px(5.0))
                                            .child(kicker("QUOTE FONT", th.muted))
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(5.0))
                                                    .child(
                                                        button(
                                                            "qf-cycle",
                                                            q_font_label,
                                                            None,
                                                            ButtonVariant::Secondary,
                                                            false,
                                                            th,
                                                        )
                                                        .flex_1()
                                                        .on_click(cx.listener(
                                                            move |this, _, _, cx| {
                                                                if font_names_q.is_empty() {
                                                                    this.quote_use_sans =
                                                                        !this.quote_use_sans;
                                                                } else {
                                                                    let next = match &this
                                                                        .quote_font_name
                                                                    {
                                                                        None => Some(
                                                                            font_names_q[0].clone(),
                                                                        ),
                                                                        Some(cur) => {
                                                                            let idx = font_names_q
                                                                                .iter()
                                                                                .position(|n| {
                                                                                    n == cur
                                                                                });
                                                                            idx.and_then(|i| {
                                                                                font_names_q
                                                                                    .get(i + 1)
                                                                                    .cloned()
                                                                            })
                                                                        }
                                                                    };
                                                                    this.quote_font_name = next;
                                                                }
                                                                this.save_quote_prefs();
                                                                cx.notify();
                                                            },
                                                        )),
                                                    ),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w(th.sz(170.0))
                                            .flex()
                                            .flex_col()
                                            .gap(px(5.0))
                                            .child(kicker("BOOK TITLE FONT", th.muted))
                                            .child(
                                                button(
                                                    "qtf-cycle",
                                                    t_font_label,
                                                    None,
                                                    ButtonVariant::Secondary,
                                                    false,
                                                    th,
                                                )
                                                .w_full()
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    let next = match this
                                                        .quote_title_font_name
                                                        .as_deref()
                                                    {
                                                        None => Some(
                                                            hanstat_sync::lan::QUOTE_TITLE_SAME
                                                                .to_owned(),
                                                        ),
                                                        Some(
                                                            hanstat_sync::lan::QUOTE_TITLE_SAME,
                                                        ) => font_names_t.first().cloned(),
                                                        Some(cur) => {
                                                            let idx = font_names_t
                                                                .iter()
                                                                .position(|n| n == cur);
                                                            idx.and_then(|i| {
                                                                font_names_t.get(i + 1).cloned()
                                                            })
                                                        }
                                                    };
                                                    this.quote_title_font_name = next;
                                                    this.save_quote_prefs();
                                                    cx.notify();
                                                })),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .gap(px(6.0))
                                    .child(
                                        button(
                                            "q-tog-ch",
                                            "Chapter",
                                            if app.quote_show_chapter {
                                                Some(Icon::Confirm)
                                            } else {
                                                None
                                            },
                                            if app.quote_show_chapter {
                                                ButtonVariant::Primary
                                            } else {
                                                ButtonVariant::Secondary
                                            },
                                            false,
                                            th,
                                        )
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.quote_show_chapter = !this.quote_show_chapter;
                                            this.save_quote_prefs();
                                            cx.notify();
                                        })),
                                    )
                                    .child(
                                        button(
                                            "q-tog-dt",
                                            "Date",
                                            if app.quote_show_date {
                                                Some(Icon::Confirm)
                                            } else {
                                                None
                                            },
                                            if app.quote_show_date {
                                                ButtonVariant::Primary
                                            } else {
                                                ButtonVariant::Secondary
                                            },
                                            false,
                                            th,
                                        )
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.quote_show_date = !this.quote_show_date;
                                            this.save_quote_prefs();
                                            cx.notify();
                                        })),
                                    )
                                    .child(
                                        button(
                                            "q-tog-seal",
                                            "夜读 Seal",
                                            if app.quote_show_seal {
                                                Some(Icon::Confirm)
                                            } else {
                                                None
                                            },
                                            if app.quote_show_seal {
                                                ButtonVariant::Primary
                                            } else {
                                                ButtonVariant::Secondary
                                            },
                                            false,
                                            th,
                                        )
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.quote_show_seal = !this.quote_show_seal;
                                            this.save_quote_prefs();
                                            cx.notify();
                                        })),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(6.0))
                                    .child(kicker("BOOK TITLE · AUTHOR · DATE", th.muted))
                                    .child(text_input(&app.quote_title_input, th, window, cx))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(8.0))
                                            .child(div().flex_1().min_w_0().child(text_input(
                                                &app.quote_author_input,
                                                th,
                                                window,
                                                cx,
                                            )))
                                            .child(div().flex_1().min_w_0().child(text_input(
                                                &app.quote_date_input,
                                                th,
                                                window,
                                                cx,
                                            ))),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(6.0))
                                    .child(kicker("CARD THEME", th.muted))
                                    .child(swatches),
                            )
                            .child(
                                card(th)
                                    .p(px(12.0))
                                    .flex()
                                    .flex_col()
                                    .gap(px(4.0))
                                    .child(kicker("EXCERPT", th.muted))
                                    .child(
                                        div()
                                            .text_size(gpui::rems(12.5 / 16.0))
                                            .line_height(th.sz(19.0))
                                            .text_color(th.subtext1)
                                            .child(quote_text),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex_none()
                            .px(px(24.0))
                            .py(px(14.0))
                            .border_t_1()
                            .border_color(th.hairline)
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .justify_end()
                            .gap(px(10.0))
                            .child(
                                button(
                                    "q-cancel",
                                    "Close",
                                    None,
                                    ButtonVariant::Secondary,
                                    false,
                                    th,
                                )
                                .on_click(cx.listener(
                                    |this, _, win, cx| {
                                        this.close_active_modal(Some(win), cx);
                                    },
                                )),
                            )
                            .child(
                                button(
                                    "q-copy-img",
                                    "Copy image",
                                    Some(Icon::Copy),
                                    ButtonVariant::Secondary,
                                    false,
                                    th,
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.copy_quote_card_to_clipboard(cx);
                                    },
                                )),
                            )
                            .child(
                                button(
                                    "q-save-png",
                                    "Save PNG…",
                                    Some(Icon::SaveFile),
                                    ButtonVariant::Primary,
                                    false,
                                    th,
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.save_quote_card_dialog(cx);
                                    },
                                )),
                            ),
                    ),
            )
            .into_any_element(),
        None,
        th,
    )
}

/// Online Catalogues & `.hbook` Audio Package Importer modal.
pub fn render_catalogues_modal(
    app: &YeduApp,
    th: &YeduTheme,
    window: &Window,
    cx: &mut Context<YeduApp>,
) -> Div {
    let has_zh = app.has_visible_lang(hanstat_reading_core::lang::Lang::Zh);
    let has_ko = app.has_visible_lang(hanstat_reading_core::lang::Lang::Ko);
    let du_enabled = has_zh && app.store.settings.duchinese.enabled;
    let tab_ok = match app.catalogue_tab {
        CatalogueTab::DuChinese => du_enabled,
        CatalogueTab::Jjwxc
        | CatalogueTab::Gongzicp
        | CatalogueTab::Myrics
        | CatalogueTab::SlowChinese => has_zh,
        CatalogueTab::Duru => has_ko,
    };
    let tab = if tab_ok {
        app.catalogue_tab
    } else {
        app.default_catalogue_tab()
    };

    let live_body: Div = match tab {
        CatalogueTab::DuChinese => {
            let signed = duchinese_signed_in();
            let acct_email = duchinese_account_email();
            let search_q = app.du_search_input.read(cx).value.trim().to_lowercase();
            let search_el = app.du_search_input.update(cx, |inp, cx| {
                inp.render_with_theme(th, window, cx).into_any_element()
            });

            let levels = [
                "Newbie",
                "Elementary",
                "Intermediate",
                "Upper intermediate",
                "Advanced",
                "Master",
            ];
            let mut lvl_row = div().flex().flex_wrap().gap(px(5.0)).child(
                button(
                    "du-lvl-all",
                    "All levels",
                    None,
                    if app.du_level_filter.is_empty() {
                        ButtonVariant::Primary
                    } else {
                        ButtonVariant::Secondary
                    },
                    false,
                    th,
                )
                .h(th.sz(23.0))
                .px(px(8.0))
                .text_size(gpui::rems(11.0 / 16.0))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.du_level_filter.clear();
                    this.save_catalogue_prefs();
                    this.fetch_duchinese_covers_batch(cx);
                    this.refresh_duchinese_estimates(cx);
                    cx.notify();
                })),
            );
            for (li, &lv) in levels.iter().enumerate() {
                let active = app.du_level_filter.contains(lv);
                let lv_s = lv.to_owned();
                lvl_row = lvl_row.child(
                    button(
                        ("du-lvl", li),
                        lv,
                        None,
                        if active {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Secondary
                        },
                        false,
                        th,
                    )
                    .h(th.sz(23.0))
                    .px(px(8.0))
                    .text_size(gpui::rems(11.0 / 16.0))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if !this.du_level_filter.remove(&lv_s) {
                            this.du_level_filter.insert(lv_s.clone());
                        }
                        this.save_catalogue_prefs();
                        this.fetch_duchinese_covers_batch(cx);
                        this.refresh_duchinese_estimates(cx);
                        cx.notify();
                    })),
                );
            }

            let kinds: [(Option<&'static str>, &'static str); 4] = [
                (None, "All"),
                (Some("Story"), "Stories"),
                (Some("Course"), "Courses"),
                (Some("Article"), "Articles"),
            ];
            let mut controls_row = div().flex().flex_wrap().items_center().gap(px(5.0));
            for (ki, &(val, lbl)) in kinds.iter().enumerate() {
                let active = app.du_kind_filter == val;
                controls_row = controls_row.child(
                    button(
                        ("du-kind", ki),
                        lbl,
                        None,
                        if active {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Secondary
                        },
                        false,
                        th,
                    )
                    .h(th.sz(22.0))
                    .px(px(7.0))
                    .text_size(gpui::rems(10.5 / 16.0))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.du_kind_filter = val;
                        this.save_catalogue_prefs();
                        this.fetch_duchinese_covers_batch(cx);
                        this.refresh_duchinese_estimates(cx);
                        cx.notify();
                    })),
                );
            }
            controls_row = controls_row.child(
                div()
                    .pl(px(6.0))
                    .text_size(gpui::rems(10.5 / 16.0))
                    .text_color(th.muted)
                    .child("Sort:"),
            );
            for (si, &sort_opt) in DuSort::ALL.iter().enumerate() {
                let active = app.du_sort == sort_opt;
                controls_row = controls_row.child(
                    button(
                        ("du-sort", si),
                        sort_opt.label(),
                        None,
                        if active {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Secondary
                        },
                        false,
                        th,
                    )
                    .h(th.sz(22.0))
                    .px(px(7.0))
                    .text_size(gpui::rems(10.5 / 16.0))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.du_sort = sort_opt;
                        this.save_catalogue_prefs();
                        this.fetch_duchinese_covers_batch(cx);
                        this.refresh_duchinese_estimates(cx);
                        cx.notify();
                    })),
                );
            }
            if app.du_has_knowledge && !app.du_entries.is_empty() {
                controls_row = controls_row.child(
                    div().pl(px(6.0)).child(
                        button(
                            "du-est-all",
                            if app.du_estimate_all {
                                "Stop estimating all"
                            } else {
                                "Estimate all"
                            },
                            None,
                            if app.du_estimate_all {
                                ButtonVariant::Primary
                            } else {
                                ButtonVariant::Secondary
                            },
                            false,
                            th,
                        )
                        .h(th.sz(22.0))
                        .px(px(8.0))
                        .text_size(gpui::rems(10.5 / 16.0))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.toggle_duchinese_estimate_all(cx);
                        })),
                    ),
                );
            }
            if let Some(left) = app.du_estimate_remaining {
                controls_row = controls_row.child(
                    div()
                        .pl(px(4.0))
                        .text_size(gpui::rems(10.5 / 16.0))
                        .text_color(th.muted)
                        .child(format!("Estimating fit: {left} left…")),
                );
            } else if !app.du_has_knowledge && !app.du_entries.is_empty() {
                controls_row = controls_row.child(
                    div()
                        .pl(px(4.0))
                        .text_size(gpui::rems(10.5 / 16.0))
                        .text_color(th.muted)
                        .child("Set up known words or Anki to see difficulty ratings"),
                );
            }

            let mut list = card(th).p(px(16.0)).flex().flex_col().gap(px(10.0)).child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(kicker(
                        format!("DUCHINESE CATALOGUE ({} TITLES)", app.du_entries.len()),
                        th.mauve_ink,
                    ))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(pill_badge(
                                if signed {
                                    if acct_email.is_empty() {
                                        "Signed in".to_owned()
                                    } else {
                                        acct_email
                                    }
                                } else {
                                    "Free preview".to_owned()
                                },
                                if signed { th.green } else { th.surface2 },
                                if signed { th.green_ink } else { th.muted },
                                th.dark,
                            ))
                            .when(!signed, |d| {
                                d.child(
                                    button(
                                        "du-toggle-signin",
                                        if app.du_show_signin {
                                            "Hide sign-in"
                                        } else {
                                            "Sign in"
                                        },
                                        Some(Icon::Account),
                                        ButtonVariant::Primary,
                                        false,
                                        th,
                                    )
                                    .h(th.sz(25.0))
                                    .px(px(9.0))
                                    .text_size(gpui::rems(11.0 / 16.0))
                                    .on_click(cx.listener(
                                        |this, _, _, cx| {
                                            this.du_show_signin = !this.du_show_signin;
                                            cx.notify();
                                        },
                                    )),
                                )
                            })
                            .when(signed, |d| {
                                d.child(
                                    button(
                                        "du-signout",
                                        "Sign out",
                                        Some(Icon::SignOut),
                                        ButtonVariant::Secondary,
                                        false,
                                        th,
                                    )
                                    .h(th.sz(25.0))
                                    .px(px(9.0))
                                    .text_size(gpui::rems(11.0 / 16.0))
                                    .on_click(cx.listener(
                                        |this, _, _, cx| {
                                            this.sign_out_duchinese(cx);
                                        },
                                    )),
                                )
                            })
                            .child(
                                button(
                                    "du-refresh",
                                    if app.du_loading {
                                        "Loading…"
                                    } else {
                                        "Refresh"
                                    },
                                    Some(Icon::Refresh),
                                    ButtonVariant::Secondary,
                                    app.du_loading,
                                    th,
                                )
                                .h(th.sz(25.0))
                                .px(px(9.0))
                                .text_size(gpui::rems(11.0 / 16.0))
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.load_duchinese_catalogue(cx);
                                    },
                                )),
                            ),
                    ),
            );

            if app.du_show_signin && !signed {
                let email_el = app.du_email_input.update(cx, |inp, cx| {
                    inp.render_with_theme(th, window, cx).into_any_element()
                });
                let pass_el = app.du_password_input.update(cx, |inp, cx| {
                    inp.render_with_theme(th, window, cx).into_any_element()
                });
                let cookie_el = app.du_cookie_input.update(cx, |inp, cx| {
                    inp.render_with_theme(th, window, cx).into_any_element()
                });
                list = list.child(
                    div()
                        .p(px(12.0))
                        .rounded(px(9.0))
                        .bg(th.mantle)
                        .border_1()
                        .border_color(th.hairline)
                        .flex()
                        .flex_col()
                        .gap(px(8.0))
                        .child(kicker("SIGN IN TO DUCHINESE", th.muted))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .child(div().flex_1().child(email_el))
                                .child(div().flex_1().child(pass_el))
                                .child(
                                    button(
                                        "du-do-signin",
                                        "Sign in",
                                        Some(Icon::Account),
                                        ButtonVariant::Primary,
                                        false,
                                        th,
                                    )
                                    .h(th.sz(30.0))
                                    .px(px(12.0))
                                    .on_click(cx.listener(
                                        |this, _, _, cx| {
                                            this.sign_in_duchinese_email(cx);
                                        },
                                    )),
                                ),
                        )
                        .child(
                            div().flex().items_center().child(
                                button(
                                    "du-toggle-cookie",
                                    if app.du_cookie_open {
                                        "Hide browser cookie sign-in"
                                    } else {
                                        "Sign in with browser cookie…"
                                    },
                                    None,
                                    ButtonVariant::Ghost,
                                    false,
                                    th,
                                )
                                .h(th.sz(24.0))
                                .px(px(6.0))
                                .text_size(gpui::rems(11.5 / 16.0))
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.du_cookie_open = !this.du_cookie_open;
                                        cx.notify();
                                    },
                                )),
                            ),
                        )
                        .when(app.du_cookie_open, |d| {
                            d.child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(div().flex_1().child(cookie_el))
                                    .child(
                                        button(
                                            "du-do-cookie",
                                            "Use cookie",
                                            None,
                                            ButtonVariant::Secondary,
                                            false,
                                            th,
                                        )
                                        .h(th.sz(30.0))
                                        .px(px(10.0))
                                        .on_click(
                                            cx.listener(|this, _, _, cx| {
                                                this.sign_in_duchinese_cookie(cx);
                                            }),
                                        ),
                                    ),
                            )
                        }),
                );
            }

            let active_du_opts = [
                app.du_traditional,
                app.du_translations,
                app.du_with_audio,
                app.du_hide_imported,
            ]
            .into_iter()
            .filter(|&b| b)
            .count();

            list = list
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(10.0))
                        .child(div().flex_1().child(search_el))
                        .child(
                            button(
                                "du-filters-toggle",
                                format!("Options ({active_du_opts})"),
                                Some(if app.du_filters_open {
                                    Icon::Collapse
                                } else {
                                    Icon::Expand
                                }),
                                if app.du_filters_open {
                                    ButtonVariant::Primary
                                } else {
                                    ButtonVariant::Secondary
                                },
                                false,
                                th,
                            )
                            .h(th.sz(32.0))
                            .px(px(10.0))
                            .text_size(gpui::rems(12.0 / 16.0))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.du_filters_open = !this.du_filters_open;
                                cx.notify();
                            })),
                        ),
                )
                .when(app.du_filters_open, |d| {
                    d.child(
                        div()
                            .px(px(12.0))
                            .py(px(9.0))
                            .rounded(px(8.0))
                            .bg(th.mantle)
                            .border_1()
                            .border_color(th.hairline)
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(14.0))
                            .text_size(gpui::rems(11.5 / 16.0))
                            .text_color(th.subtext1)
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child("Traditional")
                                    .child(
                                        toggle_switch("du-opt-trad", app.du_traditional, th)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.du_traditional = !this.du_traditional;
                                                this.store.settings.duchinese.traditional =
                                                    this.du_traditional;
                                                let _ = this.store.settings.save();
                                                this.refresh_duchinese_estimates(cx);
                                                cx.notify();
                                            })),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child("Translations")
                                    .child(
                                        toggle_switch("du-opt-tr", app.du_translations, th)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.du_translations = !this.du_translations;
                                                this.store.settings.duchinese.translations =
                                                    this.du_translations;
                                                let _ = this.store.settings.save();
                                                cx.notify();
                                            })),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child("Audio")
                                    .child(
                                        toggle_switch("du-opt-aud", app.du_with_audio, th)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.du_with_audio = !this.du_with_audio;
                                                this.store.settings.duchinese.audio =
                                                    this.du_with_audio;
                                                let _ = this.store.settings.save();
                                                cx.notify();
                                            })),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child("Hide imported")
                                    .child(
                                        toggle_switch("du-opt-hide", app.du_hide_imported, th)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.du_hide_imported = !this.du_hide_imported;
                                                this.save_catalogue_prefs();
                                                cx.notify();
                                            })),
                                    ),
                            ),
                    )
                })
                .child(lvl_row)
                .child(controls_row)
                .when_some(app.du_estimate_paused.clone(), |d, msg| {
                    d.child(
                        div()
                            .px(px(10.0))
                            .py(px(7.0))
                            .rounded(px(7.0))
                            .bg(th.mantle)
                            .border_1()
                            .border_color(th.hairline)
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .flex_1()
                                    .text_size(gpui::rems(11.0 / 16.0))
                                    .text_color(th.subtext1)
                                    .child(format!("Difficulty estimates paused: {msg}")),
                            )
                            .child(
                                button(
                                    "du-est-resume",
                                    "Resume",
                                    None,
                                    ButtonVariant::Secondary,
                                    false,
                                    th,
                                )
                                .h(th.sz(23.0))
                                .px(px(8.0))
                                .text_size(gpui::rems(11.0 / 16.0))
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.resume_duchinese_estimates(cx);
                                    },
                                )),
                            ),
                    )
                });

            let filtered_indices = app.filtered_du_indices(&search_q);
            let filtered: Vec<&crate::catalogues_backend::DuEntry> = filtered_indices
                .into_iter()
                .map(|idx| &app.du_entries[idx])
                .collect();

            if filtered.is_empty() {
                list = list.child(
                    div()
                        .text_size(gpui::rems(12.5 / 16.0))
                        .text_color(th.subtext1)
                        .child(if app.du_loading {
                            "Fetching DuChinese catalogue…"
                        } else if app.du_entries.is_empty() {
                            "Click Refresh to load the live DuChinese catalogue."
                        } else {
                            "No titles match the current filter."
                        }),
                );
            } else {
                let total_f = filtered.len();
                for (i, item) in filtered.into_iter().take(app.du_limit).enumerate() {
                    let entry_c = item.clone();
                    let entry_aud = item.clone();
                    let course_est = item.course.clone();
                    let edition = (item.course.id, app.du_traditional);
                    let downloading = app.du_downloading.contains_key(&edition);
                    let audio_busy = app.du_audio_downloading.contains(&item.course.id);
                    let estimating = app.du_estimating_ids.contains(&item.course.id);
                    let cover_img = app.du_covers.get(&item.course.id).cloned();
                    let in_lib_id = app.du_imported_books.get(&edition).cloned();
                    let other_script_in_lib = in_lib_id.is_none()
                        && app
                            .du_imported_books
                            .contains_key(&(item.course.id, !app.du_traditional));
                    let open_id = in_lib_id.clone();
                    let eff_cov = app.du_effective_coverage(&item.course);
                    let est_err = app.du_estimate_failed.get(&item.course.id).cloned();
                    let premium_article = item.course.article.as_ref().is_some_and(|a| !a.free);
                    let can_estimate =
                        app.du_has_knowledge && eff_cov.is_none() && (!premium_article || signed);
                    list = list.child(
                        div()
                            .id(("du-row", i))
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(10.0))
                            .px(px(10.0))
                            .py(px(7.0))
                            .rounded(px(7.0))
                            .bg(th.mantle)
                            .child(
                                div()
                                    .w(px(34.0))
                                    .h(px(46.0))
                                    .flex_none()
                                    .rounded(px(5.0))
                                    .overflow_hidden()
                                    .bg(th.surface0)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .when_some(cover_img, |d, rimg| {
                                        d.child(gpui::img(rimg).w(px(34.0)).h(px(46.0)))
                                    })
                                    .when(!app.du_covers.contains_key(&item.course.id), |d| {
                                        d.child(icon(Icon::Reader, 14.0, false, th.muted))
                                    }),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div()
                                            .text_size(gpui::rems(12.5 / 16.0))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(th.text)
                                            .truncate()
                                            .child(item.title.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_size(gpui::rems(11.0 / 16.0))
                                            .text_color(th.muted)
                                            .child(format!(
                                                "{} · {} · {} ch.",
                                                item.kind, item.level, item.chapters
                                            )),
                                    )
                                    .when_some(eff_cov.clone(), |d, (pct, note)| {
                                        let diff = hanstat::anki::Difficulty::from_percent(pct);
                                        let (_, _, col, lbl) = th.difficulty_style(diff);
                                        d.child(
                                            div()
                                                .text_size(gpui::rems(10.5 / 16.0))
                                                .text_color(col)
                                                .truncate()
                                                .child(format!("{pct:.1}% known · {lbl} · {note}")),
                                        )
                                    })
                                    .when(eff_cov.is_none() && est_err.is_some(), |d| {
                                        d.child(
                                            div()
                                                .text_size(gpui::rems(10.5 / 16.0))
                                                .text_color(th.muted)
                                                .truncate()
                                                .child(est_err.unwrap_or_default()),
                                        )
                                    }),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .when(can_estimate, |d| {
                                        d.child(
                                            button(
                                                ("du-est", i),
                                                if estimating {
                                                    "Estimating…"
                                                } else {
                                                    "Estimate"
                                                },
                                                None,
                                                ButtonVariant::Secondary,
                                                estimating,
                                                th,
                                            )
                                            .h(th.sz(24.0))
                                            .px(px(8.0))
                                            .text_size(gpui::rems(11.0 / 16.0))
                                            .on_click(
                                                cx.listener(move |this, _, _, cx| {
                                                    this.estimate_duchinese_single(
                                                        course_est.clone(),
                                                        cx,
                                                    );
                                                }),
                                            ),
                                        )
                                    })
                                    .when(in_lib_id.is_some(), |d| {
                                        d.child(pill_badge(
                                            "In Library",
                                            th.green,
                                            th.green_ink,
                                            th.dark,
                                        ))
                                    })
                                    .when(other_script_in_lib, |d| {
                                        d.child(pill_badge(
                                            if app.du_traditional {
                                                "In Library (简)"
                                            } else {
                                                "In Library (繁)"
                                            },
                                            th.surface2,
                                            th.subtext1,
                                            th.dark,
                                        ))
                                    })
                                    .when(item.free && in_lib_id.is_none(), |d| {
                                        d.child(pill_badge("Free", th.green, th.green_ink, th.dark))
                                    })
                                    .when(in_lib_id.is_some(), |d| {
                                        d.child(
                                            button(
                                                ("du-aud", i),
                                                if audio_busy { "Audio…" } else { "Audio" },
                                                Some(Icon::Sound),
                                                ButtonVariant::Secondary,
                                                audio_busy,
                                                th,
                                            )
                                            .h(th.sz(24.0))
                                            .px(px(8.0))
                                            .text_size(gpui::rems(11.0 / 16.0))
                                            .on_click(
                                                cx.listener(move |this, _, _, cx| {
                                                    this.download_duchinese_audio_for_entry(
                                                        entry_aud.clone(),
                                                        cx,
                                                    );
                                                }),
                                            ),
                                        )
                                    })
                                    .when_some(open_id, |d, bid| {
                                        d.child(
                                            button(
                                                ("du-open", i),
                                                "Open",
                                                Some(Icon::Reader),
                                                ButtonVariant::Secondary,
                                                false,
                                                th,
                                            )
                                            .h(th.sz(24.0))
                                            .px(px(9.0))
                                            .text_size(gpui::rems(11.0 / 16.0))
                                            .on_click(
                                                cx.listener(move |this, _, _, cx| {
                                                    this.active_modal = None;
                                                    this.open_book_in_reader(&bid, cx);
                                                }),
                                            ),
                                        )
                                    })
                                    .map(|d| {
                                        d.child(
                                            button(
                                                ("du-imp", i),
                                                if downloading {
                                                    "Cancel"
                                                } else if in_lib_id.is_some() {
                                                    "Update edition"
                                                } else {
                                                    "Download"
                                                },
                                                Some(if downloading {
                                                    Icon::Close
                                                } else if in_lib_id.is_some() {
                                                    Icon::Refresh
                                                } else {
                                                    Icon::Download
                                                }),
                                                ButtonVariant::Secondary,
                                                false,
                                                th,
                                            )
                                            .h(th.sz(24.0))
                                            .px(px(9.0))
                                            .text_size(gpui::rems(11.0 / 16.0))
                                            .on_click(
                                                cx.listener(move |this, _, _, cx| {
                                                    if let Some(stop) =
                                                        this.du_downloading.get(&edition)
                                                    {
                                                        stop.store(
                                                            true,
                                                            std::sync::atomic::Ordering::Relaxed,
                                                        );
                                                    } else {
                                                        this.import_duchinese_entry(
                                                            entry_c.clone(),
                                                            cx,
                                                        );
                                                    }
                                                }),
                                            ),
                                        )
                                    }),
                            ),
                    );
                }
                if total_f > app.du_limit {
                    list = list.child(
                        div().flex().justify_center().pt(px(6.0)).child(
                            button(
                                "du-more",
                                format!("Show more ({} remaining)", total_f - app.du_limit),
                                None,
                                ButtonVariant::Secondary,
                                false,
                                th,
                            )
                            .h(th.sz(28.0))
                            .px(px(12.0))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.du_limit += 60;
                                this.fetch_duchinese_covers_batch(cx);
                                this.refresh_duchinese_estimates(cx);
                                cx.notify();
                            })),
                        ),
                    );
                }
            }
            list
        }
        CatalogueTab::Jjwxc => {
            let input_el = app.jj_input.update(cx, |inp, cx| {
                inp.render_with_theme(th, window, cx).into_any_element()
            });
            let saved_jj = hanstat::jjwxc_core::store::Store::new().all_states();
            let signed_in = app.jj_signed_in;
            let checking = app.jj_checking_session;
            let signing_in = app.jj_signing_in;
            let downloading = app.jj_downloading;
            let mut c = card(th)
                .p(px(18.0))
                .flex()
                .flex_col()
                .gap(px(12.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(kicker("JJWXC (晋江文学城)", th.mauve_ink))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(5.0))
                                        .text_size(gpui::rems(11.5 / 16.0))
                                        .text_color(th.subtext1)
                                        .child("Author notes")
                                        .child(
                                            toggle_switch("jj-notes", app.jj_include_notes, th)
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    if !this.jj_downloading {
                                                        this.jj_include_notes =
                                                            !this.jj_include_notes;
                                                        this.save_catalogue_prefs();
                                                        cx.notify();
                                                    }
                                                })),
                                        ),
                                )
                                .child(
                                    div()
                                        .id("jj-blank-lines-row")
                                        .flex()
                                        .items_center()
                                        .gap(px(5.0))
                                        .text_size(gpui::rems(11.5 / 16.0))
                                        .text_color(th.subtext1)
                                        .tooltip(tip(
                                            "Keep the blank lines the author left between groups of paragraphs",
                                            th.dark,
                                        ))
                                        .child("Blank lines")
                                        .child(
                                            toggle_switch("jj-blank-lines", app.jj_blank_lines, th)
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    if !this.jj_downloading {
                                                        this.jj_blank_lines = !this.jj_blank_lines;
                                                        this.jj_blank_lines_new =
                                                            this.jj_blank_lines;
                                                        this.save_catalogue_prefs();
                                                        cx.notify();
                                                    }
                                                })),
                                        ),
                                )
                                .child(pill_badge(
                                    if checking {
                                        "Checking…"
                                    } else if signed_in {
                                        "Signed in"
                                    } else {
                                        "Free chapters only"
                                    },
                                    if signed_in { th.green } else { th.surface2 },
                                    if signed_in { th.green_ink } else { th.muted },
                                    th.dark,
                                ))
                                .when(!signed_in, |d| {
                                    d.child(
                                        button(
                                            "jj-vip-signin",
                                            if signing_in {
                                                "Signing in…"
                                            } else {
                                                "Sign in"
                                            },
                                            Some(Icon::Account),
                                            ButtonVariant::Primary,
                                            signing_in || downloading,
                                            th,
                                        )
                                        .h(th.sz(25.0))
                                        .px(px(10.0))
                                        .text_size(gpui::rems(11.0 / 16.0))
                                        .on_click(
                                            cx.listener(|this, _, _, cx| {
                                                this.jj_show_signin = !this.jj_show_signin;
                                                cx.notify();
                                            }),
                                        ),
                                    )
                                })
                                .when(signed_in, |d| {
                                    d.child(
                                        button(
                                            "jj-vip-signout",
                                            if signing_in {
                                                "Signing out…"
                                            } else {
                                                "Sign out"
                                            },
                                            Some(Icon::SignOut),
                                            ButtonVariant::Secondary,
                                            signing_in || downloading,
                                            th,
                                        )
                                        .h(th.sz(25.0))
                                        .px(px(9.0))
                                        .text_size(gpui::rems(11.0 / 16.0))
                                        .on_click(
                                            cx.listener(|this, _, _, cx| {
                                                this.sign_out_jjwxc_account(cx);
                                            }),
                                        ),
                                    )
                                }),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(div().flex_1().child(input_el))
                        .child(
                            button(
                                "jj-fetch-btn",
                                if app.jj_loading {
                                    "Fetching…"
                                } else {
                                    "Look up"
                                },
                                Some(Icon::Find),
                                ButtonVariant::Primary,
                                app.jj_loading || downloading,
                                th,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.lookup_jjwxc_input(cx);
                            })),
                        ),
                );
            if !signed_in && (app.jj_show_signin || app.jj_code_prompt.is_some()) {
                if let Some((target, via_phone, code_err)) = app.jj_code_prompt.clone() {
                    let code_el = app.jj_code_input.update(cx, |inp, cx| {
                        inp.render_with_theme(th, window, cx).into_any_element()
                    });
                    let dest_desc = if !target.is_empty() {
                        target
                    } else if via_phone {
                        "your phone".to_owned()
                    } else {
                        "your email".to_owned()
                    };
                    c = c.child(
                        div()
                            .p(px(12.0))
                            .rounded(px(9.0))
                            .bg(th.mantle)
                            .border_1()
                            .border_color(th.hairline)
                            .flex()
                            .flex_col()
                            .gap(px(8.0))
                            .child(kicker("CONFIRM IT’S YOU (NEW DEVICE CODE)", th.mauve_ink))
                            .child(
                                div()
                                    .text_size(gpui::rems(12.0 / 16.0))
                                    .text_color(th.subtext1)
                                    .child(format!(
                                        "JJWXC requires a verification code sent to {dest_desc}."
                                    )),
                            )
                            .when_some(app.jj_status_message.clone(), |d, (message, failed)| {
                                d.child(
                                    div()
                                        .text_size(th.sz(12.))
                                        .text_color(if failed { th.red_ink } else { th.green_ink })
                                        .child(message),
                                )
                            })
                            .when_some(code_err, |d, err| {
                                d.child(
                                    div()
                                        .text_size(gpui::rems(11.5 / 16.0))
                                        .text_color(th.red_ink)
                                        .child(err),
                                )
                            })
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(div().flex_1().child(code_el))
                                    .child(
                                        button(
                                            "jj-send-code",
                                            if app.jj_countdown > 0 {
                                                format!("Resend in {}s", app.jj_countdown)
                                            } else {
                                                "Send code".to_owned()
                                            },
                                            None,
                                            ButtonVariant::Secondary,
                                            signing_in || app.jj_countdown > 0,
                                            th,
                                        )
                                        .on_click(
                                            cx.listener(|this, _, _, cx| {
                                                this.send_jjwxc_device_code(cx);
                                            }),
                                        ),
                                    )
                                    .child(
                                        button(
                                            "jj-verify-code",
                                            if signing_in { "Verifying…" } else { "Verify" },
                                            None,
                                            ButtonVariant::Primary,
                                            signing_in,
                                            th,
                                        )
                                        .on_click(
                                            cx.listener(|this, _, _, cx| {
                                                this.verify_jjwxc_device_code(cx);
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
                                        button(
                                            "jj-code-webview",
                                            "Open WebView login",
                                            None,
                                            ButtonVariant::Secondary,
                                            signing_in,
                                            th,
                                        )
                                        .h(th.sz(24.0))
                                        .px(px(8.0))
                                        .text_size(gpui::rems(11.0 / 16.0))
                                        .on_click(
                                            cx.listener(|this, _, _, cx| {
                                                this.launch_jjwxc_vip_signin(cx);
                                            }),
                                        ),
                                    )
                                    .child(
                                        button(
                                            "jj-code-cancel",
                                            "Cancel",
                                            None,
                                            ButtonVariant::Secondary,
                                            false,
                                            th,
                                        )
                                        .h(th.sz(24.0))
                                        .px(px(8.0))
                                        .text_size(gpui::rems(11.0 / 16.0))
                                        .on_click(
                                            cx.listener(|this, _, _, cx| {
                                                this.cancel_jjwxc_native_signin(cx);
                                            }),
                                        ),
                                    ),
                            ),
                    );
                } else {
                    let email_el = app.jj_email_input.update(cx, |inp, cx| {
                        inp.render_with_theme(th, window, cx).into_any_element()
                    });
                    let pass_el = app.jj_password_input.update(cx, |inp, cx| {
                        inp.render_with_theme(th, window, cx).into_any_element()
                    });
                    c = c.child(
                        div()
                            .p(px(12.0))
                            .rounded(px(9.0))
                            .bg(th.mantle)
                            .border_1()
                            .border_color(th.hairline)
                            .flex()
                            .flex_col()
                            .gap(px(8.0))
                            .child(kicker("SIGN IN TO JJWXC FOR VIP CHAPTERS", th.mauve_ink))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(div().flex_1().child(email_el))
                                    .child(div().flex_1().child(pass_el)),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(8.0))
                                    .child(
                                        button(
                                            "jj-fallback-webview",
                                            "Open WebView login…",
                                            None,
                                            ButtonVariant::Secondary,
                                            signing_in,
                                            th,
                                        )
                                        .h(th.sz(26.0))
                                        .px(px(9.0))
                                        .text_size(gpui::rems(11.0 / 16.0))
                                        .on_click(
                                            cx.listener(|this, _, _, cx| {
                                                this.launch_jjwxc_vip_signin(cx);
                                            }),
                                        ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(6.0))
                                            .child(
                                                button(
                                                    "jj-native-cancel",
                                                    "Cancel",
                                                    None,
                                                    ButtonVariant::Secondary,
                                                    false,
                                                    th,
                                                )
                                                .h(th.sz(26.0))
                                                .px(px(9.0))
                                                .text_size(gpui::rems(11.0 / 16.0))
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.cancel_jjwxc_native_signin(cx);
                                                })),
                                            )
                                            .child(
                                                button(
                                                    "jj-native-submit",
                                                    if signing_in {
                                                        "Signing in…"
                                                    } else {
                                                        "Sign in"
                                                    },
                                                    None,
                                                    ButtonVariant::Primary,
                                                    signing_in,
                                                    th,
                                                )
                                                .h(th.sz(26.0))
                                                .px(px(12.0))
                                                .text_size(gpui::rems(11.0 / 16.0))
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.submit_jjwxc_native_signin(cx);
                                                })),
                                            ),
                                    ),
                            ),
                    );
                }
            }
            if let Some(novel) = &app.jj_novel {
                let in_book: HashSet<u32> = novel.saved_chapters.iter().copied().collect();
                let selectable_free: Vec<u32> = novel
                    .novel
                    .chapters
                    .iter()
                    .filter(|ch| ch.available && !ch.vip && !in_book.contains(&ch.number))
                    .map(|ch| ch.number)
                    .collect();
                let selectable_vip: Vec<u32> = novel
                    .novel
                    .chapters
                    .iter()
                    .filter(|ch| ch.available && ch.vip && !in_book.contains(&ch.number))
                    .map(|ch| ch.number)
                    .collect();
                let selectable_all: Vec<u32> = novel
                    .novel
                    .chapters
                    .iter()
                    .filter(|ch| {
                        ch.available && (!ch.vip || signed_in) && !in_book.contains(&ch.number)
                    })
                    .map(|ch| ch.number)
                    .collect();
                let sel_count = app
                    .jj_selected_chapters
                    .iter()
                    .filter(|n| selectable_all.contains(n))
                    .count();
                let saved = novel.saved.as_ref();
                let notes_changed = saved.is_some_and(|s| s.notes != app.jj_include_notes);
                let blank_lines_changed =
                    saved.is_some_and(|s| s.blank_lines != app.jj_blank_lines);
                let again = saved.map_or_else(Vec::new, |s| {
                    s.fetch_again(
                        &novel.incomplete,
                        &novel.novel,
                        sel_count > 0,
                        app.jj_include_notes,
                        app.jj_blank_lines,
                    )
                });
                let again_plural = if again.len() == 1 { "" } else { "s" };
                let book_changes = notes_changed || blank_lines_changed || !again.is_empty();

                let mut ch_list = div()
                    .id("jj-chapter-list")
                    .max_h(th.sz(260.0))
                    .overflow_y_scroll()
                    .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
                    .flex()
                    .flex_col()
                    .gap(px(3.0))
                    .pr(px(4.0));
                for ch in &novel.novel.chapters {
                    let num = ch.number;
                    let owned = in_book.contains(&num);
                    let vip_blocked = ch.vip && !signed_in;
                    let enabled = ch.available && !owned && !vip_blocked && !downloading;
                    let checked = owned || app.jj_selected_chapters.contains(&num);
                    let h = hanstat::jjwxc_core::epub::Heading::of(ch);
                    let title = match &h.label {
                        Some(l) => format!("{l}　{}", h.title),
                        None => h.title.clone(),
                    };
                    let mut meta_parts = Vec::new();
                    if let Some(sub) = &h.subtitle {
                        meta_parts.push(sub.clone());
                    }
                    if ch.words > 0 {
                        meta_parts.push(format!("{} 字", ch.words));
                    }
                    let meta = meta_parts.join(" · ");

                    let row = div()
                        .id(("jj-ch-row", num as usize))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .px(px(8.0))
                        .py(px(5.0))
                        .rounded(px(6.0))
                        .bg(if checked && !owned {
                            with_alpha(th.mauve, 0.14)
                        } else {
                            th.surface0
                        })
                        .when(enabled, |d| {
                            d.cursor(CursorStyle::PointingHand)
                                .hover(|s| s.bg(with_alpha(th.mauve, 0.2)))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if !this.jj_selected_chapters.remove(&num) {
                                        this.jj_selected_chapters.insert(num);
                                    }
                                    cx.notify();
                                }))
                        })
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .w(px(15.0))
                                        .h(px(15.0))
                                        .rounded(px(4.0))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .border_1()
                                        .border_color(if checked {
                                            if owned { th.green } else { th.mauve }
                                        } else {
                                            th.surface2
                                        })
                                        .bg(if checked {
                                            if owned {
                                                with_alpha(th.green, 0.25)
                                            } else {
                                                th.mauve
                                            }
                                        } else {
                                            th.mantle
                                        })
                                        .when(checked, |d| {
                                            d.child(icon(
                                                Icon::Confirm,
                                                10.0,
                                                false,
                                                if owned { th.green_ink } else { th.on_accent },
                                            ))
                                        }),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .child(
                                            div()
                                                .text_size(gpui::rems(12.0 / 16.0))
                                                .text_color(if enabled {
                                                    th.text
                                                } else {
                                                    th.muted
                                                })
                                                .truncate()
                                                .child(title),
                                        )
                                        .when(!meta.is_empty(), |d| {
                                            d.child(
                                                div()
                                                    .text_size(gpui::rems(10.5 / 16.0))
                                                    .text_color(th.muted)
                                                    .truncate()
                                                    .child(meta),
                                            )
                                        }),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(4.0))
                                .when(owned, |d| {
                                    d.child(pill_badge("In book", th.green, th.green_ink, th.dark))
                                })
                                .when(!owned && !ch.available, |d| {
                                    d.child(
                                        pill_shell(th.surface2, th.muted, th.dark)
                                            .gap(px(4.0))
                                            .child(icon(Icon::Locked, 11.0, false, th.muted))
                                            .child("Locked"),
                                    )
                                })
                                .when(!owned && ch.available && ch.vip, |d| {
                                    d.child(pill_badge(
                                        if signed_in { "VIP" } else { "VIP · sign in" },
                                        if signed_in { th.peach } else { th.surface2 },
                                        if signed_in { th.peach_ink } else { th.muted },
                                        th.dark,
                                    ))
                                }),
                        );
                    ch_list = ch_list.child(row);
                }

                let plural = if sel_count == 1 { "" } else { "s" };
                let dl_label = if sel_count == 0 && notes_changed && blank_lines_changed {
                    "Update book".to_owned()
                } else if sel_count == 0 && blank_lines_changed {
                    if app.jj_blank_lines {
                        "Add blank lines to book".to_owned()
                    } else {
                        "Remove blank lines from book".to_owned()
                    }
                } else if sel_count == 0 && !again.is_empty() {
                    format!("Repair {} chapter{again_plural}", again.len())
                } else if sel_count == 0 && notes_changed {
                    if app.jj_include_notes {
                        "Add author notes to book".to_owned()
                    } else {
                        "Remove author notes from book".to_owned()
                    }
                } else if sel_count == 0 && selectable_all.is_empty() {
                    if !signed_in && !selectable_vip.is_empty() {
                        "Sign in for VIP chapters".to_owned()
                    } else {
                        "All available chapters saved".to_owned()
                    }
                } else if sel_count == 0 {
                    "Select chapters to download".to_owned()
                } else if in_book.is_empty() {
                    format!("Download {sel_count} chapter{plural} & Read")
                } else {
                    format!("Add {sel_count} chapter{plural} to book")
                };

                let mut summary = format!(
                    "Author: {} · {} free · {} VIP",
                    novel.author, novel.free_count, novel.vip_count
                );
                if !in_book.is_empty() {
                    summary.push_str(&format!(" · {} in book", in_book.len()));
                }

                let mut novel_box = div()
                    .p(px(12.0))
                    .rounded(px(9.0))
                    .bg(th.mantle)
                    .border_1()
                    .border_color(th.hairline)
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .text_size(gpui::rems(14.5 / 16.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(th.text)
                                    .child(novel.title.clone()),
                            )
                            .child(
                                div()
                                    .text_size(gpui::rems(11.0 / 16.0))
                                    .text_color(th.muted)
                                    .child(format!("{sel_count} selected")),
                            ),
                    )
                    .child(
                        div()
                            .text_size(gpui::rems(12.0 / 16.0))
                            .text_color(th.subtext1)
                            .child(summary),
                    );

                if !signed_in && novel.vip_count > 0 {
                    novel_box = novel_box.child(
                        div()
                            .px(px(10.0))
                            .py(px(6.0))
                            .rounded(px(6.0))
                            .bg(with_alpha(th.peach, 0.12))
                            .text_size(gpui::rems(11.5 / 16.0))
                            .text_color(th.peach_ink)
                            .child(
                                "Sign in above to unlock and download your purchased VIP chapters.",
                            ),
                    );
                }

                if !novel.novel.chapters.is_empty() {
                    novel_box = novel_box
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .flex_wrap()
                                .gap(px(6.0))
                                .when(!selectable_free.is_empty(), |d| {
                                    let free_nums = selectable_free.clone();
                                    d.child(
                                        button(
                                            "jj-sel-free",
                                            "Select free",
                                            None,
                                            ButtonVariant::Secondary,
                                            downloading,
                                            th,
                                        )
                                        .h(th.sz(24.0))
                                        .px(px(9.0))
                                        .text_size(gpui::rems(11.0 / 16.0))
                                        .on_click(
                                            cx.listener(move |this, _, _, cx| {
                                                this.jj_selected_chapters
                                                    .extend(free_nums.iter().copied());
                                                cx.notify();
                                            }),
                                        ),
                                    )
                                })
                                .when(signed_in && !selectable_vip.is_empty(), |d| {
                                    let vip_nums = selectable_vip.clone();
                                    d.child(
                                        button(
                                            "jj-sel-vip",
                                            "Select VIP",
                                            None,
                                            ButtonVariant::Secondary,
                                            downloading,
                                            th,
                                        )
                                        .h(th.sz(24.0))
                                        .px(px(9.0))
                                        .text_size(gpui::rems(11.0 / 16.0))
                                        .on_click(
                                            cx.listener(move |this, _, _, cx| {
                                                this.jj_selected_chapters
                                                    .extend(vip_nums.iter().copied());
                                                cx.notify();
                                            }),
                                        ),
                                    )
                                })
                                .when(!selectable_all.is_empty(), |d| {
                                    let all_nums = selectable_all.clone();
                                    d.child(
                                        button(
                                            "jj-sel-all",
                                            "Select all",
                                            None,
                                            ButtonVariant::Secondary,
                                            downloading,
                                            th,
                                        )
                                        .h(th.sz(24.0))
                                        .px(px(9.0))
                                        .text_size(gpui::rems(11.0 / 16.0))
                                        .on_click(
                                            cx.listener(move |this, _, _, cx| {
                                                this.jj_selected_chapters =
                                                    all_nums.iter().copied().collect();
                                                cx.notify();
                                            }),
                                        ),
                                    )
                                })
                                .when(sel_count > 0, |d| {
                                    d.child(
                                        button(
                                            "jj-sel-clear",
                                            "Clear",
                                            None,
                                            ButtonVariant::Secondary,
                                            downloading,
                                            th,
                                        )
                                        .h(th.sz(24.0))
                                        .px(px(9.0))
                                        .text_size(gpui::rems(11.0 / 16.0))
                                        .on_click(
                                            cx.listener(|this, _, _, cx| {
                                                this.jj_selected_chapters.clear();
                                                cx.notify();
                                            }),
                                        ),
                                    )
                                }),
                        )
                        .child(ch_list);
                }

                if !again.is_empty() {
                    let count = again.len();
                    let why = if blank_lines_changed {
                        format!(
                            "To show the blank lines, {count} chapter{again_plural} in the book will be downloaded again."
                        )
                    } else {
                        format!(
                            "{count} chapter{again_plural} in the book can miss pieces of sentences that earlier versions of 夜读 did not see. Downloading again puts them back."
                        )
                    };
                    novel_box = novel_box.child(
                        div()
                            .text_size(gpui::rems(10.5 / 16.0))
                            .text_color(th.muted)
                            .child(format!("{why} Your place, notes and statistics stay.")),
                    );
                }

                if let Some((done, total, ref label)) = app.jj_download_progress {
                    let frac = if total > 0 {
                        (done as f32 / total as f32).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    let progress_text = if total > 0 {
                        format!("{done}/{total} · {label}")
                    } else {
                        label.clone()
                    };
                    novel_box = novel_box.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(px(4.0))
                                    .child(
                                        div()
                                            .text_size(gpui::rems(11.5 / 16.0))
                                            .text_color(th.subtext1)
                                            .truncate()
                                            .child(progress_text),
                                    )
                                    .child(
                                        div()
                                            .h(px(5.0))
                                            .rounded(px(3.0))
                                            .bg(th.surface1)
                                            .overflow_hidden()
                                            .child(
                                                div().h_full().w(gpui::relative(frac)).bg(th.mauve),
                                            ),
                                    ),
                            )
                            .child(
                                button(
                                    "jj-dl-stop",
                                    "Stop",
                                    Some(Icon::Stop),
                                    ButtonVariant::Secondary,
                                    false,
                                    th,
                                )
                                .h(th.sz(28.0))
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.cancel_jjwxc_download(cx);
                                    },
                                )),
                            ),
                    );
                } else {
                    novel_box = novel_box.child(
                        div().flex().items_center().gap(px(8.0)).child(
                            button(
                                "jj-dl-selected",
                                dl_label,
                                Some(Icon::Download),
                                ButtonVariant::Primary,
                                sel_count == 0 && !book_changes,
                                th,
                            )
                            .when(sel_count > 0 || book_changes, |b| {
                                b.on_click(cx.listener(|this, _, _, cx| {
                                    this.download_jjwxc_selected(cx);
                                }))
                            }),
                        ),
                    );
                }

                if let Some((ref msg, problem)) = app.jj_status_message {
                    novel_box = novel_box.child(
                        div()
                            .px(px(10.0))
                            .py(px(7.0))
                            .rounded(px(6.0))
                            .bg(with_alpha(if problem { th.peach } else { th.green }, 0.14))
                            .text_size(gpui::rems(11.5 / 16.0))
                            .text_color(if problem { th.peach_ink } else { th.green_ink })
                            .child(msg.clone()),
                    );
                }

                c = c.child(novel_box);
            }
            if !saved_jj.is_empty() {
                let mut shelf = div()
                    .pt(px(8.0))
                    .border_t_1()
                    .border_color(th.hairline)
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(kicker(
                        format!("YOUR JJWXC BOOKS ({})", saved_jj.len()),
                        th.muted,
                    ));
                let mut grid = div().flex().flex_wrap().gap(px(8.));
                for (si, st) in saved_jj.into_iter().enumerate() {
                    let p_open = st.path.clone();
                    let t_open = st.title.clone();
                    let nid = st.novel_id.clone();
                    let cover = app.store.cover_for(&st.book_id);
                    grid = grid.child(
                        div()
                            .id(("jj-shelf", si))
                            .w(px(224.))
                            .flex_col()
                            .child(crate::components::book_cover(
                                &st.title,
                                cover.map(|c| c.image.clone()),
                                cover.map_or(th.mauve, |c| c.aura),
                                84.,
                                118.,
                                true,
                                th,
                            ))
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(10.0))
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
                                    .child(
                                        div()
                                            .text_size(gpui::rems(12.5 / 16.0))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(th.text)
                                            .truncate()
                                            .child(st.title),
                                    )
                                    .child(
                                        div()
                                            .text_size(gpui::rems(11.0 / 16.0))
                                            .text_color(th.muted)
                                            .child(format!(
                                                "{} · {} chapters saved",
                                                st.author,
                                                st.chapters.len()
                                            )),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(
                                        button(
                                            ("jj-more", si),
                                            "Chapters",
                                            Some(Icon::Contents),
                                            ButtonVariant::Secondary,
                                            app.jj_loading || downloading,
                                            th,
                                        )
                                        .h(th.sz(24.0))
                                        .px(px(9.0))
                                        .text_size(gpui::rems(11.0 / 16.0))
                                        .on_click(
                                            cx.listener(move |this, _, _, cx| {
                                                this.lookup_jjwxc_novel_id(nid.clone(), cx);
                                            }),
                                        ),
                                    )
                                    .child(
                                        button(
                                            ("jj-open", si),
                                            "Open",
                                            Some(Icon::Reader),
                                            ButtonVariant::Secondary,
                                            !p_open.is_file(),
                                            th,
                                        )
                                        .h(th.sz(24.0))
                                        .px(px(9.0))
                                        .text_size(gpui::rems(11.0 / 16.0))
                                        .when(
                                            p_open.is_file(),
                                            |b| {
                                                b.on_click(cx.listener(move |this, _, _, cx| {
                                                    this.active_modal = None;
                                                    if let Err(e) = this.open_path_in_reader(
                                                        &p_open,
                                                        Some(&t_open),
                                                        true,
                                                        cx,
                                                    ) {
                                                        this.push_toast(e, cx);
                                                    }
                                                }))
                                            },
                                        ),
                                    ),
                            ),
                    );
                }
                shelf = shelf.child(grid);
                c = c.child(shelf);
            }
            c
        }
        CatalogueTab::Gongzicp => {
            let input_el = app.cp_input.update(cx, |inp, cx| {
                inp.render_with_theme(th, window, cx).into_any_element()
            });
            let saved_cp = hanstat::gongzicp_core::store::Store::new().all_states();
            let signed_in = app.cp_signed_in;
            let checking = app.cp_checking_session;
            let signing_in = app.cp_signing_in;
            let downloading = app.cp_downloading;
            let badge_label = if checking {
                "Checking…".to_owned()
            } else if signed_in {
                if app.cp_nickname.is_empty() {
                    "Signed in".to_owned()
                } else {
                    format!("Signed in · {}", app.cp_nickname)
                }
            } else {
                "Free chapters only".to_owned()
            };
            let mut c = card(th)
                .p(px(18.0))
                .flex()
                .flex_col()
                .gap(px(12.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(kicker("Gongzicp (长佩文学)", th.mauve_ink))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(5.0))
                                        .text_size(gpui::rems(11.5 / 16.0))
                                        .text_color(th.subtext1)
                                        .child("Author notes")
                                        .child(
                                            toggle_switch("cp-notes", app.cp_include_notes, th)
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    if !this.cp_downloading {
                                                        this.cp_include_notes =
                                                            !this.cp_include_notes;
                                                        this.save_catalogue_prefs();
                                                        cx.notify();
                                                    }
                                                })),
                                        ),
                                )
                                .child(
                                    div()
                                        .id("cp-blank-lines-row")
                                        .flex()
                                        .items_center()
                                        .gap(px(5.0))
                                        .text_size(gpui::rems(11.5 / 16.0))
                                        .text_color(th.subtext1)
                                        .tooltip(tip(
                                            "Keep the blank lines the author left between groups of paragraphs",
                                            th.dark,
                                        ))
                                        .child("Blank lines")
                                        .child(
                                            toggle_switch("cp-blank-lines", app.cp_blank_lines, th)
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    if !this.cp_downloading {
                                                        this.cp_blank_lines = !this.cp_blank_lines;
                                                        this.cp_blank_lines_new =
                                                            this.cp_blank_lines;
                                                        this.save_catalogue_prefs();
                                                        cx.notify();
                                                    }
                                                })),
                                        ),
                                )
                                .child(pill_badge(
                                    badge_label,
                                    if signed_in { th.green } else { th.surface2 },
                                    if signed_in { th.green_ink } else { th.muted },
                                    th.dark,
                                ))
                                .when(!signed_in, |d| {
                                    d.child(
                                        button(
                                            "cp-signin",
                                            if signing_in {
                                                "Signing in…"
                                            } else {
                                                "Sign in"
                                            },
                                            Some(Icon::Account),
                                            ButtonVariant::Primary,
                                            signing_in || downloading,
                                            th,
                                        )
                                        .h(th.sz(25.0))
                                        .px(px(10.0))
                                        .text_size(gpui::rems(11.0 / 16.0))
                                        .on_click(
                                            cx.listener(|this, _, _, cx| {
                                                this.launch_gongzicp_signin(cx);
                                            }),
                                        ),
                                    )
                                })
                                .when(signed_in, |d| {
                                    d.child(
                                        button(
                                            "cp-signout",
                                            if signing_in {
                                                "Signing out…"
                                            } else {
                                                "Sign out"
                                            },
                                            Some(Icon::SignOut),
                                            ButtonVariant::Secondary,
                                            signing_in || downloading,
                                            th,
                                        )
                                        .h(th.sz(25.0))
                                        .px(px(9.0))
                                        .text_size(gpui::rems(11.0 / 16.0))
                                        .on_click(
                                            cx.listener(|this, _, _, cx| {
                                                this.sign_out_gongzicp_account(cx);
                                            }),
                                        ),
                                    )
                                }),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(div().flex_1().child(input_el))
                        .child(
                            button(
                                "cp-fetch-btn",
                                if app.cp_loading {
                                    "Fetching…"
                                } else {
                                    "Look up"
                                },
                                Some(Icon::Find),
                                ButtonVariant::Primary,
                                app.cp_loading || downloading,
                                th,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.lookup_gongzicp_input(cx);
                            })),
                        ),
                );
            if let Some(novel) = &app.cp_novel {
                let in_book: HashSet<u64> = novel.saved_chapters.iter().copied().collect();
                let selectable_free: Vec<u64> = novel
                    .novel
                    .chapters
                    .iter()
                    .filter(|ch| ch.available && !ch.vip && !in_book.contains(&ch.cid))
                    .map(|ch| ch.cid)
                    .collect();
                let selectable_owned_vip: Vec<u64> = novel
                    .novel
                    .chapters
                    .iter()
                    .filter(|ch| {
                        ch.available
                            && ch.vip
                            && ch.owned
                            && !ch.app_only
                            && !in_book.contains(&ch.cid)
                    })
                    .map(|ch| ch.cid)
                    .collect();
                let selectable_all: Vec<u64> = novel
                    .novel
                    .chapters
                    .iter()
                    .filter(|ch| {
                        ch.available
                            && !in_book.contains(&ch.cid)
                            && (!ch.vip || (signed_in && ch.owned && !ch.app_only))
                    })
                    .map(|ch| ch.cid)
                    .collect();
                let sel_count = app
                    .cp_selected_chapters
                    .iter()
                    .filter(|cid| selectable_all.contains(cid))
                    .count();
                let saved = novel.saved.as_ref();
                let notes_changed = saved.is_some_and(|s| s.notes != app.cp_include_notes);
                let blank_lines_changed =
                    saved.is_some_and(|s| s.blank_lines != app.cp_blank_lines);
                let book_changes = notes_changed || blank_lines_changed;

                let mut ch_list = div()
                    .id("cp-chapter-list")
                    .max_h(th.sz(260.0))
                    .overflow_y_scroll()
                    .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
                    .flex()
                    .flex_col()
                    .gap(px(3.0))
                    .pr(px(4.0));
                let distinct_vols: HashSet<&str> = novel
                    .novel
                    .chapters
                    .iter()
                    .map(|ch| ch.volume.trim())
                    .filter(|v| !v.is_empty())
                    .collect();
                let show_vols = distinct_vols.len() > 1;
                let mut last_vol: Option<&str> = None;

                for (ci, ch) in novel.novel.chapters.iter().enumerate() {
                    if show_vols {
                        let vol = ch.volume.trim();
                        if !vol.is_empty() && last_vol != Some(vol) {
                            last_vol = Some(vol);
                            ch_list = ch_list.child(
                                div()
                                    .pt(px(if ci == 0 { 0.0 } else { 6.0 }))
                                    .pb(px(2.0))
                                    .px(px(6.0))
                                    .text_size(gpui::rems(10.5 / 16.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(th.mauve_ink)
                                    .child(vol.to_owned()),
                            );
                        }
                    }
                    let cid = ch.cid;
                    let saved_here = in_book.contains(&cid);
                    let blocked =
                        !ch.available || (ch.vip && (!signed_in || !ch.owned || ch.app_only));
                    let enabled = !saved_here && !blocked && !downloading;
                    let checked = saved_here || app.cp_selected_chapters.contains(&cid);
                    let h = hanstat_media::catalogues::gongzicp::heading_of(ch);
                    let title = h.toc_label();
                    let meta = if ch.words > 0 {
                        format!("{} 字", ch.words)
                    } else {
                        String::new()
                    };

                    let row = div()
                        .id(("cp-ch-row", ci))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .px(px(8.0))
                        .py(px(5.0))
                        .rounded(px(6.0))
                        .bg(if checked && !saved_here {
                            with_alpha(th.mauve, 0.14)
                        } else {
                            th.surface0
                        })
                        .when(enabled, |d| {
                            d.cursor(CursorStyle::PointingHand)
                                .hover(|s| s.bg(with_alpha(th.mauve, 0.2)))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if !this.cp_selected_chapters.remove(&cid) {
                                        this.cp_selected_chapters.insert(cid);
                                    }
                                    cx.notify();
                                }))
                        })
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .w(px(15.0))
                                        .h(px(15.0))
                                        .rounded(px(4.0))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .border_1()
                                        .border_color(if checked {
                                            if saved_here { th.green } else { th.mauve }
                                        } else {
                                            th.surface2
                                        })
                                        .bg(if checked {
                                            if saved_here {
                                                with_alpha(th.green, 0.25)
                                            } else {
                                                th.mauve
                                            }
                                        } else {
                                            th.mantle
                                        })
                                        .when(checked, |d| {
                                            d.child(icon(
                                                Icon::Confirm,
                                                10.0,
                                                false,
                                                if saved_here {
                                                    th.green_ink
                                                } else {
                                                    th.on_accent
                                                },
                                            ))
                                        }),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .child(
                                            div()
                                                .text_size(gpui::rems(12.0 / 16.0))
                                                .text_color(if enabled {
                                                    th.text
                                                } else {
                                                    th.muted
                                                })
                                                .truncate()
                                                .child(title),
                                        )
                                        .when(!meta.is_empty(), |d| {
                                            d.child(
                                                div()
                                                    .text_size(gpui::rems(10.5 / 16.0))
                                                    .text_color(th.muted)
                                                    .truncate()
                                                    .child(meta),
                                            )
                                        }),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(4.0))
                                .when(saved_here, |d| {
                                    d.child(pill_badge("In book", th.green, th.green_ink, th.dark))
                                })
                                .when(!saved_here && !ch.available, |d| {
                                    d.child(
                                        pill_shell(th.surface2, th.muted, th.dark)
                                            .gap(px(4.0))
                                            .child(icon(Icon::Locked, 11.0, false, th.muted))
                                            .child("Locked"),
                                    )
                                })
                                .when(!saved_here && ch.available && ch.app_only, |d| {
                                    d.child(pill_badge(
                                        "App-only VIP",
                                        th.surface2,
                                        th.muted,
                                        th.dark,
                                    ))
                                })
                                .when(!saved_here && ch.available && ch.vip && !ch.app_only, |d| {
                                    let (lbl, bg, fg) = if !signed_in {
                                        ("VIP · sign in", th.surface2, th.muted)
                                    } else if ch.owned {
                                        ("Owned VIP", th.green, th.green_ink)
                                    } else {
                                        ("VIP · unbought", th.peach, th.peach_ink)
                                    };
                                    d.child(pill_badge(lbl, bg, fg, th.dark))
                                }),
                        );
                    ch_list = ch_list.child(row);
                }

                let plural = if sel_count == 1 { "" } else { "s" };
                let dl_label = if sel_count == 0 && notes_changed && blank_lines_changed {
                    "Update book".to_owned()
                } else if sel_count == 0 && blank_lines_changed {
                    if app.cp_blank_lines {
                        "Add blank lines to book".to_owned()
                    } else {
                        "Remove blank lines from book".to_owned()
                    }
                } else if sel_count == 0 && notes_changed {
                    if app.cp_include_notes {
                        "Add author notes to book".to_owned()
                    } else {
                        "Remove author notes from book".to_owned()
                    }
                } else if sel_count == 0 && selectable_all.is_empty() {
                    if !signed_in && (novel.owned_vip_count + novel.unbought_vip_count) > 0 {
                        "Sign in for VIP chapters".to_owned()
                    } else {
                        "All available chapters saved".to_owned()
                    }
                } else if sel_count == 0 {
                    "Select chapters to download".to_owned()
                } else if in_book.is_empty() {
                    format!("Download {sel_count} chapter{plural} & Read")
                } else {
                    format!("Add {sel_count} chapter{plural} to book")
                };

                let total_vip = novel.owned_vip_count + novel.unbought_vip_count;
                let mut summary = if signed_in && total_vip > 0 {
                    format!(
                        "Author: {} · {} free · {} owned VIP / {} VIP",
                        novel.author, novel.free_count, novel.owned_vip_count, total_vip
                    )
                } else {
                    format!(
                        "Author: {} · {} free · {} VIP",
                        novel.author, novel.free_count, total_vip
                    )
                };
                if !in_book.is_empty() {
                    summary.push_str(&format!(" · {} in book", in_book.len()));
                }

                let mut novel_box = div()
                    .p(px(12.0))
                    .rounded(px(9.0))
                    .bg(th.mantle)
                    .border_1()
                    .border_color(th.hairline)
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .text_size(gpui::rems(14.5 / 16.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(th.text)
                                    .child(novel.title.clone()),
                            )
                            .child(
                                div()
                                    .text_size(gpui::rems(11.0 / 16.0))
                                    .text_color(th.muted)
                                    .child(format!("{sel_count} selected")),
                            ),
                    )
                    .child(
                        div()
                            .text_size(gpui::rems(12.0 / 16.0))
                            .text_color(th.subtext1)
                            .child(summary),
                    );

                if !signed_in && total_vip > 0 {
                    novel_box = novel_box.child(
                        div()
                            .px(px(10.0))
                            .py(px(6.0))
                            .rounded(px(6.0))
                            .bg(with_alpha(th.peach, 0.12))
                            .text_size(gpui::rems(11.5 / 16.0))
                            .text_color(th.peach_ink)
                            .child(
                                "Sign in above (WeChat QR, App QR, or email) to see and download your purchased VIP chapters.",
                            ),
                    );
                }

                if !novel.novel.page_view_status {
                    novel_box = novel_box.child(
                        div()
                            .px(px(10.0))
                            .py(px(6.0))
                            .rounded(px(6.0))
                            .bg(with_alpha(th.peach, 0.12))
                            .text_size(gpui::rems(11.5 / 16.0))
                            .text_color(th.peach_ink)
                            .child(
                                "Gongzicp marks this novel’s VIP chapters as App-only on the web.",
                            ),
                    );
                }

                if !novel.novel.chapters.is_empty() {
                    novel_box = novel_box
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .flex_wrap()
                                .gap(px(6.0))
                                .when(!selectable_free.is_empty(), |d| {
                                    let free_cids = selectable_free.clone();
                                    d.child(
                                        button(
                                            "cp-sel-free",
                                            "Select free",
                                            None,
                                            ButtonVariant::Secondary,
                                            downloading,
                                            th,
                                        )
                                        .h(th.sz(24.0))
                                        .px(px(9.0))
                                        .text_size(gpui::rems(11.0 / 16.0))
                                        .on_click(
                                            cx.listener(move |this, _, _, cx| {
                                                this.cp_selected_chapters
                                                    .extend(free_cids.iter().copied());
                                                cx.notify();
                                            }),
                                        ),
                                    )
                                })
                                .when(signed_in && !selectable_owned_vip.is_empty(), |d| {
                                    let vip_cids = selectable_owned_vip.clone();
                                    d.child(
                                        button(
                                            "cp-sel-vip",
                                            "Select owned VIP",
                                            None,
                                            ButtonVariant::Secondary,
                                            downloading,
                                            th,
                                        )
                                        .h(th.sz(24.0))
                                        .px(px(9.0))
                                        .text_size(gpui::rems(11.0 / 16.0))
                                        .on_click(
                                            cx.listener(move |this, _, _, cx| {
                                                this.cp_selected_chapters
                                                    .extend(vip_cids.iter().copied());
                                                cx.notify();
                                            }),
                                        ),
                                    )
                                })
                                .when(!selectable_all.is_empty(), |d| {
                                    let all_cids = selectable_all.clone();
                                    d.child(
                                        button(
                                            "cp-sel-all",
                                            "Select all",
                                            None,
                                            ButtonVariant::Secondary,
                                            downloading,
                                            th,
                                        )
                                        .h(th.sz(24.0))
                                        .px(px(9.0))
                                        .text_size(gpui::rems(11.0 / 16.0))
                                        .on_click(
                                            cx.listener(move |this, _, _, cx| {
                                                this.cp_selected_chapters =
                                                    all_cids.iter().copied().collect();
                                                cx.notify();
                                            }),
                                        ),
                                    )
                                })
                                .when(sel_count > 0, |d| {
                                    d.child(
                                        button(
                                            "cp-sel-clear",
                                            "Clear",
                                            None,
                                            ButtonVariant::Secondary,
                                            downloading,
                                            th,
                                        )
                                        .h(th.sz(24.0))
                                        .px(px(9.0))
                                        .text_size(gpui::rems(11.0 / 16.0))
                                        .on_click(
                                            cx.listener(|this, _, _, cx| {
                                                this.cp_selected_chapters.clear();
                                                cx.notify();
                                            }),
                                        ),
                                    )
                                }),
                        )
                        .child(ch_list);
                }

                if let Some((done, total, ref label)) = app.cp_download_progress {
                    let frac = if total > 0 {
                        (done as f32 / total as f32).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    let progress_text = if total > 0 {
                        format!("{done}/{total} · {label}")
                    } else {
                        label.clone()
                    };
                    novel_box = novel_box.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(px(4.0))
                                    .child(
                                        div()
                                            .text_size(gpui::rems(11.5 / 16.0))
                                            .text_color(th.subtext1)
                                            .truncate()
                                            .child(progress_text),
                                    )
                                    .child(
                                        div()
                                            .h(px(5.0))
                                            .rounded(px(3.0))
                                            .bg(th.surface1)
                                            .overflow_hidden()
                                            .child(
                                                div().h_full().w(gpui::relative(frac)).bg(th.mauve),
                                            ),
                                    ),
                            )
                            .child(
                                button(
                                    "cp-dl-stop",
                                    "Stop",
                                    Some(Icon::Stop),
                                    ButtonVariant::Secondary,
                                    false,
                                    th,
                                )
                                .h(th.sz(28.0))
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.cancel_gongzicp_download(cx);
                                    },
                                )),
                            ),
                    );
                } else {
                    novel_box = novel_box.child(
                        div().flex().items_center().gap(px(8.0)).child(
                            button(
                                "cp-dl-selected",
                                dl_label,
                                Some(Icon::Download),
                                ButtonVariant::Primary,
                                sel_count == 0 && !book_changes,
                                th,
                            )
                            .when(sel_count > 0 || book_changes, |b| {
                                b.on_click(cx.listener(|this, _, _, cx| {
                                    this.download_gongzicp_selected(cx);
                                }))
                            }),
                        ),
                    );
                }

                if let Some((ref msg, problem)) = app.cp_status_message {
                    novel_box = novel_box.child(
                        div()
                            .px(px(10.0))
                            .py(px(7.0))
                            .rounded(px(6.0))
                            .bg(with_alpha(if problem { th.peach } else { th.green }, 0.14))
                            .text_size(gpui::rems(11.5 / 16.0))
                            .text_color(if problem { th.peach_ink } else { th.green_ink })
                            .child(msg.clone()),
                    );
                }

                c = c.child(novel_box);
            }
            if !saved_cp.is_empty() {
                let mut shelf = div()
                    .pt(px(8.0))
                    .border_t_1()
                    .border_color(th.hairline)
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(kicker(
                        format!("YOUR GONGZICP BOOKS ({})", saved_cp.len()),
                        th.muted,
                    ));
                let mut grid = div().flex().flex_wrap().gap(px(8.));
                for (si, st) in saved_cp.into_iter().enumerate() {
                    let p_open = st.path.clone();
                    let t_open = st.title.clone();
                    let nid = st.novel_id.clone();
                    let cover = app.store.cover_for(&st.book_id);
                    grid = grid.child(
                        div()
                            .id(("cp-shelf", si))
                            .w(px(224.))
                            .flex_col()
                            .child(crate::components::book_cover(
                                &st.title,
                                cover.map(|c| c.image.clone()),
                                cover.map_or(th.mauve, |c| c.aura),
                                84.,
                                118.,
                                true,
                                th,
                            ))
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(10.0))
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
                                    .child(
                                        div()
                                            .text_size(gpui::rems(12.5 / 16.0))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(th.text)
                                            .truncate()
                                            .child(st.title),
                                    )
                                    .child(
                                        div()
                                            .text_size(gpui::rems(11.0 / 16.0))
                                            .text_color(th.muted)
                                            .child(format!(
                                                "{} · {} chapters saved",
                                                st.author,
                                                st.chapters.len()
                                            )),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(
                                        button(
                                            ("cp-more", si),
                                            "Chapters",
                                            Some(Icon::Contents),
                                            ButtonVariant::Secondary,
                                            app.cp_loading || downloading,
                                            th,
                                        )
                                        .h(th.sz(24.0))
                                        .px(px(9.0))
                                        .text_size(gpui::rems(11.0 / 16.0))
                                        .on_click(
                                            cx.listener(move |this, _, _, cx| {
                                                this.lookup_gongzicp_novel_id(nid.clone(), cx);
                                            }),
                                        ),
                                    )
                                    .child(
                                        button(
                                            ("cp-open", si),
                                            "Open",
                                            Some(Icon::Reader),
                                            ButtonVariant::Secondary,
                                            !p_open.is_file(),
                                            th,
                                        )
                                        .h(th.sz(24.0))
                                        .px(px(9.0))
                                        .text_size(gpui::rems(11.0 / 16.0))
                                        .when(
                                            p_open.is_file(),
                                            |b| {
                                                b.on_click(cx.listener(move |this, _, _, cx| {
                                                    this.active_modal = None;
                                                    if let Err(e) = this.open_path_in_reader(
                                                        &p_open,
                                                        Some(&t_open),
                                                        true,
                                                        cx,
                                                    ) {
                                                        this.push_toast(e, cx);
                                                    }
                                                }))
                                            },
                                        ),
                                    ),
                            ),
                    );
                }
                shelf = shelf.child(grid);
                c = c.child(shelf);
            }
            c
        }
        CatalogueTab::Myrics => {
            let input_el = app.my_input.update(cx, |inp, cx| {
                inp.render_with_theme(th, window, cx).into_any_element()
            });
            let saved_my = hanstat::myrics_core::store::Store::new().all_states();
            let signed_in = app.my_signed_in;
            let checking = app.my_checking_session;
            let signing_in = app.my_signing_in;
            let downloading = app.my_downloading;
            let badge_label = if checking {
                "Checking…".to_owned()
            } else if signed_in {
                if app.my_email.is_empty() {
                    "Signed in".to_owned()
                } else {
                    format!("Signed in · {}", app.my_email)
                }
            } else {
                "Free chapters only".to_owned()
            };
            let fetch_label = if let Some((p, t)) = app.my_loading_page {
                if t > 1 {
                    format!("Fetching ({p}/{t})…")
                } else {
                    "Fetching…".to_owned()
                }
            } else if app.my_loading {
                "Fetching…".to_owned()
            } else {
                "Look up".to_owned()
            };
            let mut c = card(th)
                .p(px(18.0))
                .flex()
                .flex_col()
                .gap(px(12.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(kicker("Myrics (米國度)", th.mauve_ink))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .id("my-blank-lines-row")
                                        .flex()
                                        .items_center()
                                        .gap(px(5.0))
                                        .text_size(gpui::rems(11.5 / 16.0))
                                        .text_color(th.subtext1)
                                        .tooltip(tip(
                                            "Keep the blank lines the author left between groups of paragraphs",
                                            th.dark,
                                        ))
                                        .child("Blank lines")
                                        .child(
                                            toggle_switch("my-blank-lines", app.my_blank_lines, th)
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    if !this.my_downloading {
                                                        this.my_blank_lines = !this.my_blank_lines;
                                                        this.my_blank_lines_new =
                                                            this.my_blank_lines;
                                                        this.save_catalogue_prefs();
                                                        cx.notify();
                                                    }
                                                })),
                                        ),
                                )
                                .child(pill_badge(
                                    badge_label,
                                    if signed_in { th.green } else { th.surface2 },
                                    if signed_in { th.green_ink } else { th.muted },
                                    th.dark,
                                ))
                                .when(!signed_in, |d| {
                                    d.child(
                                        button(
                                            "my-signin-toggle",
                                            if app.my_show_signin {
                                                "Close sign in"
                                            } else {
                                                "Sign in"
                                            },
                                            Some(Icon::Account),
                                            if app.my_show_signin {
                                                ButtonVariant::Secondary
                                            } else {
                                                ButtonVariant::Primary
                                            },
                                            signing_in || downloading,
                                            th,
                                        )
                                        .h(th.sz(25.0))
                                        .px(px(10.0))
                                        .text_size(gpui::rems(11.0 / 16.0))
                                        .on_click(
                                            cx.listener(|this, _, _, cx| {
                                                this.my_show_signin = !this.my_show_signin;
                                                cx.notify();
                                            }),
                                        ),
                                    )
                                })
                                .when(signed_in, |d| {
                                    d.child(
                                        button(
                                            "my-signout",
                                            if signing_in {
                                                "Signing out…"
                                            } else {
                                                "Sign out"
                                            },
                                            Some(Icon::SignOut),
                                            ButtonVariant::Secondary,
                                            signing_in || downloading,
                                            th,
                                        )
                                        .h(th.sz(25.0))
                                        .px(px(9.0))
                                        .text_size(gpui::rems(11.0 / 16.0))
                                        .on_click(
                                            cx.listener(|this, _, _, cx| {
                                                this.sign_out_myrics_account(cx);
                                            }),
                                        ),
                                    )
                                }),
                        ),
                );

            if app.my_show_signin && !signed_in {
                let email_el = app.my_email_input.update(cx, |inp, cx| {
                    inp.render_with_theme(th, window, cx).into_any_element()
                });
                let pass_el = app.my_password_input.update(cx, |inp, cx| {
                    inp.render_with_theme(th, window, cx).into_any_element()
                });
                let cookie_el = app.my_cookie_input.update(cx, |inp, cx| {
                    inp.render_with_theme(th, window, cx).into_any_element()
                });
                c = c.child(
                    div()
                        .p(px(12.0))
                        .rounded(px(9.0))
                        .bg(th.mantle)
                        .border_1()
                        .border_color(th.hairline)
                        .flex()
                        .flex_col()
                        .gap(px(8.0))
                        .child(kicker("SIGN IN TO MYRICS", th.muted))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .child(div().flex_1().child(email_el))
                                .child(div().flex_1().child(pass_el))
                                .child(
                                    button(
                                        "my-do-signin",
                                        if signing_in {
                                            "Signing in…"
                                        } else {
                                            "Sign in"
                                        },
                                        Some(Icon::Account),
                                        ButtonVariant::Primary,
                                        signing_in || downloading,
                                        th,
                                    )
                                    .h(th.sz(30.0))
                                    .px(px(12.0))
                                    .on_click(cx.listener(
                                        |this, _, _, cx| {
                                            this.sign_in_myrics_email_action(cx);
                                        },
                                    )),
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
                                        .text_size(gpui::rems(11.0 / 16.0))
                                        .text_color(th.muted)
                                        .child("Sent once to myrics.com over HTTPS; your password is never stored."),
                                )
                                .child(
                                    button(
                                        "my-toggle-cookie",
                                        if app.my_cookie_open {
                                            "Hide cookie sign-in"
                                        } else {
                                            "Browser cookie…"
                                        },
                                        None,
                                        ButtonVariant::Ghost,
                                        signing_in,
                                        th,
                                    )
                                    .h(th.sz(24.0))
                                    .px(px(6.0))
                                    .text_size(gpui::rems(11.0 / 16.0))
                                    .on_click(cx.listener(
                                        |this, _, _, cx| {
                                            this.my_cookie_open = !this.my_cookie_open;
                                            cx.notify();
                                        },
                                    )),
                                ),
                        )
                        .when(app.my_cookie_open, |d| {
                            d.child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(div().flex_1().child(cookie_el))
                                    .child(
                                        button(
                                            "my-do-cookie-signin",
                                            if signing_in {
                                                "Verifying…"
                                            } else {
                                                "Use cookie"
                                            },
                                            Some(Icon::Confirm),
                                            ButtonVariant::Secondary,
                                            signing_in || downloading,
                                            th,
                                        )
                                        .h(th.sz(30.0))
                                        .px(px(12.0))
                                        .on_click(cx.listener(
                                            |this, _, _, cx| {
                                                this.sign_in_myrics_cookie_action(cx);
                                            },
                                        )),
                                    ),
                            )
                        }),
                );
            }

            c = c.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(div().flex_1().child(input_el))
                    .child(
                        button(
                            "my-fetch-btn",
                            fetch_label,
                            Some(Icon::Find),
                            ButtonVariant::Primary,
                            app.my_loading || downloading,
                            th,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.lookup_myrics_input(cx);
                        })),
                    ),
            );

            if let Some(novel) = &app.my_novel {
                let in_book: HashSet<u64> = novel.saved_chapters.iter().copied().collect();
                let selectable_free: Vec<u64> = novel
                    .novel
                    .chapters
                    .iter()
                    .filter(|ch| {
                        ch.available
                            && !ch.vip
                            && (!ch.adult || signed_in)
                            && !in_book.contains(&ch.cid)
                    })
                    .map(|ch| ch.cid)
                    .collect();
                let selectable_owned_vip: Vec<u64> = novel
                    .novel
                    .chapters
                    .iter()
                    .filter(|ch| {
                        ch.available
                            && ch.vip
                            && ch.owned
                            && signed_in
                            && !in_book.contains(&ch.cid)
                    })
                    .map(|ch| ch.cid)
                    .collect();
                let selectable_all: Vec<u64> = novel
                    .novel
                    .chapters
                    .iter()
                    .filter(|ch| {
                        ch.available
                            && !in_book.contains(&ch.cid)
                            && (!ch.adult || signed_in)
                            && (!ch.vip || (signed_in && ch.owned))
                    })
                    .map(|ch| ch.cid)
                    .collect();
                let sel_count = app
                    .my_selected_chapters
                    .iter()
                    .filter(|cid| selectable_all.contains(cid))
                    .count();
                let saved = novel.saved.as_ref();
                let blank_lines_changed =
                    saved.is_some_and(|s| s.blank_lines != app.my_blank_lines);

                let mut ch_list = div()
                    .id("my-chapter-list")
                    .max_h(th.sz(260.0))
                    .overflow_y_scroll()
                    .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
                    .flex()
                    .flex_col()
                    .gap(px(3.0))
                    .pr(px(4.0));
                let distinct_parts: HashSet<u32> =
                    novel.novel.chapters.iter().map(|ch| ch.part).collect();
                let show_parts = distinct_parts.len() > 1;
                let mut last_part: Option<u32> = None;

                for (ci, ch) in novel.novel.chapters.iter().enumerate() {
                    if show_parts && last_part != Some(ch.part) {
                        last_part = Some(ch.part);
                        let part_label = format!(
                            "第{}卷",
                            hanstat_media::catalogues::myrics::chinese_numeral(ch.part.max(1))
                        );
                        ch_list = ch_list.child(
                            div()
                                .pt(px(if ci == 0 { 0.0 } else { 6.0 }))
                                .pb(px(2.0))
                                .px(px(6.0))
                                .text_size(gpui::rems(10.5 / 16.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(th.mauve_ink)
                                .child(part_label),
                        );
                    }
                    let cid = ch.cid;
                    let saved_here = in_book.contains(&cid);
                    let blocked = !ch.available
                        || (ch.adult && !signed_in)
                        || (ch.vip && (!signed_in || !ch.owned));
                    let enabled = !saved_here && !blocked && !downloading;
                    let checked = saved_here || app.my_selected_chapters.contains(&cid);
                    let h = hanstat_media::catalogues::myrics::heading_of(ch);
                    let title = h.toc_label();
                    let meta = if ch.words > 0 {
                        format!("{} 字", ch.words)
                    } else {
                        String::new()
                    };

                    let row = div()
                        .id(("my-ch-row", ci))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .px(px(8.0))
                        .py(px(5.0))
                        .rounded(px(6.0))
                        .bg(if checked && !saved_here {
                            with_alpha(th.mauve, 0.14)
                        } else {
                            th.surface0
                        })
                        .when(enabled, |d| {
                            d.cursor(CursorStyle::PointingHand)
                                .hover(|s| s.bg(with_alpha(th.mauve, 0.2)))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if !this.my_selected_chapters.remove(&cid) {
                                        this.my_selected_chapters.insert(cid);
                                    }
                                    cx.notify();
                                }))
                        })
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .w(px(15.0))
                                        .h(px(15.0))
                                        .rounded(px(4.0))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .border_1()
                                        .border_color(if checked {
                                            if saved_here { th.green } else { th.mauve }
                                        } else {
                                            th.surface2
                                        })
                                        .bg(if checked {
                                            if saved_here {
                                                with_alpha(th.green, 0.25)
                                            } else {
                                                th.mauve
                                            }
                                        } else {
                                            th.mantle
                                        })
                                        .when(checked, |d| {
                                            d.child(icon(
                                                Icon::Confirm,
                                                10.0,
                                                false,
                                                if saved_here {
                                                    th.green_ink
                                                } else {
                                                    th.on_accent
                                                },
                                            ))
                                        }),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .child(
                                            div()
                                                .text_size(gpui::rems(12.0 / 16.0))
                                                .text_color(if enabled {
                                                    th.text
                                                } else {
                                                    th.muted
                                                })
                                                .truncate()
                                                .child(title),
                                        )
                                        .when(!meta.is_empty(), |d| {
                                            d.child(
                                                div()
                                                    .text_size(gpui::rems(10.5 / 16.0))
                                                    .text_color(th.muted)
                                                    .truncate()
                                                    .child(meta),
                                            )
                                        }),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(4.0))
                                .when(ch.adult, |d| {
                                    d.child(pill_badge(
                                        if signed_in || ch.vip {
                                            "18+"
                                        } else {
                                            "18+ · sign in"
                                        },
                                        if signed_in { th.peach } else { th.surface2 },
                                        if signed_in { th.peach_ink } else { th.muted },
                                        th.dark,
                                    ))
                                })
                                .when(saved_here, |d| {
                                    d.child(pill_badge("In book", th.green, th.green_ink, th.dark))
                                })
                                .when(!saved_here && !ch.available, |d| {
                                    d.child(
                                        pill_shell(th.surface2, th.muted, th.dark)
                                            .gap(px(4.0))
                                            .child(icon(Icon::Locked, 11.0, false, th.muted))
                                            .child("Locked"),
                                    )
                                })
                                .when(!saved_here && ch.available && ch.vip, |d| {
                                    let (lbl, bg, fg) = if !signed_in {
                                        (
                                            format!("{} 米幣 · sign in", ch.coin),
                                            th.surface2,
                                            th.muted,
                                        )
                                    } else if ch.owned {
                                        ("Owned".to_owned(), th.green, th.green_ink)
                                    } else {
                                        (
                                            format!("{} 米幣 · unbought", ch.coin),
                                            th.peach,
                                            th.peach_ink,
                                        )
                                    };
                                    d.child(pill_badge(lbl, bg, fg, th.dark))
                                }),
                        );
                    ch_list = ch_list.child(row);
                }

                let total_vip = novel.owned_vip_count + novel.unbought_vip_count;
                let plural = if sel_count == 1 { "" } else { "s" };
                let dl_label = if sel_count == 0 && blank_lines_changed {
                    if app.my_blank_lines {
                        "Add blank lines to book".to_owned()
                    } else {
                        "Remove blank lines from book".to_owned()
                    }
                } else if sel_count == 0 && selectable_all.is_empty() {
                    if !signed_in && (total_vip > 0 || novel.adult_count > 0) {
                        "Sign in for paid / 18+ chapters".to_owned()
                    } else {
                        "All available chapters saved".to_owned()
                    }
                } else if sel_count == 0 {
                    "Select chapters to download".to_owned()
                } else if in_book.is_empty() {
                    format!("Download {sel_count} chapter{plural} & Read")
                } else {
                    format!("Add {sel_count} chapter{plural} to book")
                };

                let mut summary = if signed_in && total_vip > 0 {
                    format!(
                        "Author: {} · {} free · {} owned / {} paid",
                        novel.author, novel.free_count, novel.owned_vip_count, total_vip
                    )
                } else {
                    format!(
                        "Author: {} · {} free · {} paid",
                        novel.author, novel.free_count, total_vip
                    )
                };
                if novel.adult_count > 0 {
                    summary.push_str(&format!(" · {} 18+", novel.adult_count));
                }
                if !in_book.is_empty() {
                    summary.push_str(&format!(" · {} in book", in_book.len()));
                }

                let mut novel_box = div()
                    .p(px(12.0))
                    .rounded(px(9.0))
                    .bg(th.mantle)
                    .border_1()
                    .border_color(th.hairline)
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .text_size(gpui::rems(14.5 / 16.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(th.text)
                                    .child(novel.title.clone()),
                            )
                            .child(
                                div()
                                    .text_size(gpui::rems(11.0 / 16.0))
                                    .text_color(th.muted)
                                    .child(format!("{sel_count} selected")),
                            ),
                    )
                    .child(
                        div()
                            .text_size(gpui::rems(12.0 / 16.0))
                            .text_color(th.subtext1)
                            .child(summary),
                    );

                if !signed_in && (total_vip > 0 || novel.adult_count > 0) {
                    novel_box = novel_box.child(
                        div()
                            .px(px(10.0))
                            .py(px(6.0))
                            .rounded(px(6.0))
                            .bg(with_alpha(th.peach, 0.12))
                            .text_size(gpui::rems(11.5 / 16.0))
                            .text_color(th.peach_ink)
                            .child(
                                "Sign in above with your Myrics email & password to unlock owned paid and 18+ chapters.",
                            ),
                    );
                }

                if !novel.novel.chapters.is_empty() {
                    novel_box = novel_box
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .flex_wrap()
                                .gap(px(6.0))
                                .when(!selectable_free.is_empty(), |d| {
                                    let free_cids = selectable_free.clone();
                                    d.child(
                                        button(
                                            "my-sel-free",
                                            "Select free",
                                            None,
                                            ButtonVariant::Secondary,
                                            downloading,
                                            th,
                                        )
                                        .h(th.sz(24.0))
                                        .px(px(9.0))
                                        .text_size(gpui::rems(11.0 / 16.0))
                                        .on_click(
                                            cx.listener(move |this, _, _, cx| {
                                                this.my_selected_chapters
                                                    .extend(free_cids.iter().copied());
                                                cx.notify();
                                            }),
                                        ),
                                    )
                                })
                                .when(signed_in && !selectable_owned_vip.is_empty(), |d| {
                                    let vip_cids = selectable_owned_vip.clone();
                                    d.child(
                                        button(
                                            "my-sel-vip",
                                            "Select owned paid",
                                            None,
                                            ButtonVariant::Secondary,
                                            downloading,
                                            th,
                                        )
                                        .h(th.sz(24.0))
                                        .px(px(9.0))
                                        .text_size(gpui::rems(11.0 / 16.0))
                                        .on_click(
                                            cx.listener(move |this, _, _, cx| {
                                                this.my_selected_chapters
                                                    .extend(vip_cids.iter().copied());
                                                cx.notify();
                                            }),
                                        ),
                                    )
                                })
                                .when(!selectable_all.is_empty(), |d| {
                                    let all_cids = selectable_all.clone();
                                    d.child(
                                        button(
                                            "my-sel-all",
                                            "Select all",
                                            None,
                                            ButtonVariant::Secondary,
                                            downloading,
                                            th,
                                        )
                                        .h(th.sz(24.0))
                                        .px(px(9.0))
                                        .text_size(gpui::rems(11.0 / 16.0))
                                        .on_click(
                                            cx.listener(move |this, _, _, cx| {
                                                this.my_selected_chapters =
                                                    all_cids.iter().copied().collect();
                                                cx.notify();
                                            }),
                                        ),
                                    )
                                })
                                .when(sel_count > 0, |d| {
                                    d.child(
                                        button(
                                            "my-sel-clear",
                                            "Clear",
                                            None,
                                            ButtonVariant::Secondary,
                                            downloading,
                                            th,
                                        )
                                        .h(th.sz(24.0))
                                        .px(px(9.0))
                                        .text_size(gpui::rems(11.0 / 16.0))
                                        .on_click(
                                            cx.listener(|this, _, _, cx| {
                                                this.my_selected_chapters.clear();
                                                cx.notify();
                                            }),
                                        ),
                                    )
                                }),
                        )
                        .child(ch_list);
                }

                if let Some((done, total, ref label)) = app.my_download_progress {
                    let frac = if total > 0 {
                        (done as f32 / total as f32).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    let progress_text = if total > 0 {
                        format!("{done}/{total} · {label}")
                    } else {
                        label.clone()
                    };
                    novel_box = novel_box.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(px(4.0))
                                    .child(
                                        div()
                                            .text_size(gpui::rems(11.5 / 16.0))
                                            .text_color(th.subtext1)
                                            .truncate()
                                            .child(progress_text),
                                    )
                                    .child(
                                        div()
                                            .h(px(5.0))
                                            .rounded(px(3.0))
                                            .bg(th.surface1)
                                            .overflow_hidden()
                                            .child(
                                                div().h_full().w(gpui::relative(frac)).bg(th.mauve),
                                            ),
                                    ),
                            )
                            .child(
                                button(
                                    "my-dl-stop",
                                    "Stop",
                                    Some(Icon::Stop),
                                    ButtonVariant::Secondary,
                                    false,
                                    th,
                                )
                                .h(th.sz(28.0))
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.cancel_myrics_download(cx);
                                    },
                                )),
                            ),
                    );
                } else {
                    novel_box = novel_box.child(
                        div().flex().items_center().gap(px(8.0)).child(
                            button(
                                "my-dl-selected",
                                dl_label,
                                Some(Icon::Download),
                                ButtonVariant::Primary,
                                sel_count == 0 && !blank_lines_changed,
                                th,
                            )
                            .when(
                                sel_count > 0 || blank_lines_changed,
                                |b| {
                                    b.on_click(cx.listener(|this, _, _, cx| {
                                        this.download_myrics_selected(cx);
                                    }))
                                },
                            ),
                        ),
                    );
                }

                if let Some((ref msg, problem)) = app.my_status_message {
                    novel_box = novel_box.child(
                        div()
                            .px(px(10.0))
                            .py(px(7.0))
                            .rounded(px(6.0))
                            .bg(with_alpha(if problem { th.peach } else { th.green }, 0.14))
                            .text_size(gpui::rems(11.5 / 16.0))
                            .text_color(if problem { th.peach_ink } else { th.green_ink })
                            .child(msg.clone()),
                    );
                }

                c = c.child(novel_box);
            } else if let Some((ref msg, problem)) = app.my_status_message {
                c = c.child(
                    div()
                        .px(px(10.0))
                        .py(px(7.0))
                        .rounded(px(6.0))
                        .bg(with_alpha(if problem { th.peach } else { th.green }, 0.14))
                        .text_size(gpui::rems(11.5 / 16.0))
                        .text_color(if problem { th.peach_ink } else { th.green_ink })
                        .child(msg.clone()),
                );
            }

            if !saved_my.is_empty() {
                let mut shelf = div()
                    .pt(px(8.0))
                    .border_t_1()
                    .border_color(th.hairline)
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(kicker(
                        format!("YOUR MYRICS BOOKS ({})", saved_my.len()),
                        th.muted,
                    ));
                let mut grid = div().flex().flex_wrap().gap(px(8.));
                for (si, st) in saved_my.into_iter().enumerate() {
                    let p_open = st.path.clone();
                    let t_open = st.title.clone();
                    let nid = st.novel_id.clone();
                    let cover = app.store.cover_for(&st.book_id);
                    grid = grid.child(
                        div()
                            .id(("my-shelf", si))
                            .w(px(224.))
                            .flex_col()
                            .child(crate::components::book_cover(
                                &st.title,
                                cover.map(|c| c.image.clone()),
                                cover.map_or(th.mauve, |c| c.aura),
                                84.,
                                118.,
                                true,
                                th,
                            ))
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(10.0))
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
                                    .child(
                                        div()
                                            .text_size(gpui::rems(12.5 / 16.0))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(th.text)
                                            .truncate()
                                            .child(st.title),
                                    )
                                    .child(
                                        div()
                                            .text_size(gpui::rems(11.0 / 16.0))
                                            .text_color(th.muted)
                                            .child(format!(
                                                "{} · {} chapters saved",
                                                st.author,
                                                st.chapters.len()
                                            )),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(
                                        button(
                                            ("my-more", si),
                                            "Chapters",
                                            Some(Icon::Contents),
                                            ButtonVariant::Secondary,
                                            app.my_loading || downloading,
                                            th,
                                        )
                                        .h(th.sz(24.0))
                                        .px(px(9.0))
                                        .text_size(gpui::rems(11.0 / 16.0))
                                        .on_click(
                                            cx.listener(move |this, _, _, cx| {
                                                this.lookup_myrics_novel_id(nid.clone(), cx);
                                            }),
                                        ),
                                    )
                                    .child(
                                        button(
                                            ("my-open", si),
                                            "Open",
                                            Some(Icon::Reader),
                                            ButtonVariant::Secondary,
                                            !p_open.is_file(),
                                            th,
                                        )
                                        .h(th.sz(24.0))
                                        .px(px(9.0))
                                        .text_size(gpui::rems(11.0 / 16.0))
                                        .when(
                                            p_open.is_file(),
                                            |b| {
                                                b.on_click(cx.listener(move |this, _, _, cx| {
                                                    this.active_modal = None;
                                                    if let Err(e) = this.open_path_in_reader(
                                                        &p_open,
                                                        Some(&t_open),
                                                        true,
                                                        cx,
                                                    ) {
                                                        this.push_toast(e, cx);
                                                    }
                                                }))
                                            },
                                        ),
                                    ),
                            ),
                    );
                }
                shelf = shelf.child(grid);
                c = c.child(shelf);
            }
            c
        }
        CatalogueTab::SlowChinese => {
            let mut list = card(th).p(px(16.0)).flex().flex_col().gap(px(8.0)).child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(kicker(
                        format!(
                            "SLOW CHINESE ARCHIVE ({} EPISODES)",
                            app.slow_episodes.len()
                        ),
                        th.mauve_ink,
                    ))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .text_size(gpui::rems(11.5 / 16.0))
                                    .text_color(th.subtext1)
                                    .child("Transcript only")
                                    .child(
                                        toggle_switch("sc-tr-only", app.slow_transcript_only, th)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.slow_transcript_only =
                                                    !this.slow_transcript_only;
                                                cx.notify();
                                            })),
                                    ),
                            )
                            .child(
                                button(
                                    "sc-refresh",
                                    if app.slow_loading {
                                        "Loading…"
                                    } else {
                                        "Refresh"
                                    },
                                    Some(Icon::Refresh),
                                    ButtonVariant::Secondary,
                                    app.slow_loading,
                                    th,
                                )
                                .h(th.sz(26.0))
                                .px(px(10.0))
                                .text_size(gpui::rems(11.5 / 16.0))
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.load_slow_chinese_catalogue(cx);
                                    },
                                )),
                            ),
                    ),
            );
            use hanstat_media::catalogues::slow_chinese as sc;
            let query = app.slow_search.read(cx).value.trim().to_lowercase();
            let search = app.slow_search.update(cx, |inp, cx| {
                inp.render_with_theme(th, window, cx).into_any_element()
            });
            let mut links = div().flex().gap(px(8.0));
            for (id, label, url) in [
                ("sc-site", "Archive", sc::SITE),
                ("sc-about", "About", sc::ABOUT),
                ("sc-license", "CC BY-NC-ND 4.0", sc::LICENSE),
            ] {
                links = links.child(
                    button(id, label, None, ButtonVariant::Secondary, false, th)
                        .child(icon(Icon::GoToSource, 11.5, false, th.text))
                        .on_click(cx.listener(move |_, _, _, cx| cx.open_url(url))),
                );
            }
            list = list.child(links).child(search);
            if app.slow_episodes.is_empty() {
                list = list.child(
                    div()
                        .text_size(gpui::rems(12.5 / 16.0))
                        .text_color(th.subtext1)
                        .child(if app.slow_loading {
                            "Fetching Slow Chinese archive…"
                        } else {
                            "Click Refresh to load the Slow Chinese episode archive."
                        }),
                );
            } else {
                let shown: Vec<_> = app
                    .slow_episodes
                    .iter()
                    .filter(|e| {
                        e.title.to_lowercase().contains(&query)
                            || e.path.replace('-', " ").to_lowercase().contains(&query)
                    })
                    .collect();
                let total_ep = shown.len();
                for (i, &ep) in shown.iter().take(app.slow_limit).enumerate() {
                    let category = ep
                        .path
                        .split_once('/')
                        .map(|(s, _)| s.replace('-', " "))
                        .unwrap_or_default();
                    let owned = app
                        .slow_imported
                        .get(&ep.path)
                        .filter(|id| app.store.history.find(id).is_some());
                    let ep_clone = ep.clone();
                    list = list.child(
                        div()
                            .id(("sc-row", i))
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(10.0))
                            .px(px(10.0))
                            .py(px(7.0))
                            .rounded(px(7.0))
                            .bg(th.mantle)
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(gpui::rems(12.5 / 16.0))
                                    .text_color(th.text)
                                    .flex()
                                    .flex_col()
                                    .child(div().truncate().child(ep.title.clone()))
                                    .child(
                                        div()
                                            .text_size(th.sz(11.))
                                            .text_color(th.muted)
                                            .child(category),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .when(ep.has_timing, |d| {
                                        d.child(pill_badge(
                                            "Sentence sync",
                                            th.teal,
                                            th.teal_ink,
                                            th.dark,
                                        ))
                                    })
                                    .when_some(owned.cloned(), |d, id| {
                                        d.child(
                                            button(
                                                ("sc-open", i),
                                                "Open",
                                                Some(Icon::Reader),
                                                ButtonVariant::Secondary,
                                                false,
                                                th,
                                            )
                                            .on_click(
                                                cx.listener(move |this, _, _, cx| {
                                                    this.active_modal = None;
                                                    this.open_book_in_reader(&id, cx);
                                                }),
                                            ),
                                        )
                                    })
                                    .child(
                                        button(
                                            ("sc-imp", i),
                                            if owned.is_some() {
                                                "Re-import"
                                            } else {
                                                "Import & Read"
                                            },
                                            Some(Icon::Import),
                                            ButtonVariant::Secondary,
                                            false,
                                            th,
                                        )
                                        .h(th.sz(24.0))
                                        .px(px(9.0))
                                        .text_size(gpui::rems(11.0 / 16.0))
                                        .on_click(
                                            cx.listener(move |this, _, _, cx| {
                                                this.import_slow_chinese_ep(ep_clone.clone(), cx);
                                            }),
                                        ),
                                    ),
                            ),
                    );
                }
                if total_ep > app.slow_limit {
                    list = list.child(
                        div().flex().justify_center().pt(px(6.0)).child(
                            button(
                                "sc-more",
                                format!("Show more ({} remaining)", total_ep - app.slow_limit),
                                None,
                                ButtonVariant::Secondary,
                                false,
                                th,
                            )
                            .h(th.sz(28.0))
                            .px(px(12.0))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.slow_limit += 60;
                                cx.notify();
                            })),
                        ),
                    );
                }
            }
            list
        }
        CatalogueTab::Duru => {
            let all = duru_catalogue();
            let tier_f = app.duru_tier_filter;
            let owned_ids: HashSet<&str> = app.store.books.iter().map(|b| b.id.as_str()).collect();
            let mut tier_row = div().flex().flex_wrap().gap(px(5.0)).child(
                button(
                    "duru-all",
                    "All",
                    None,
                    if tier_f.is_none() {
                        ButtonVariant::Primary
                    } else {
                        ButtonVariant::Secondary
                    },
                    false,
                    th,
                )
                .h(th.sz(24.0))
                .px(px(8.0))
                .text_size(gpui::rems(11.0 / 16.0))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.duru_tier_filter = None;
                    cx.notify();
                })),
            );
            for t in 1u8..=6 {
                tier_row = tier_row.child(
                    button(
                        ("duru-t", t as usize),
                        format!("Level {t}"),
                        None,
                        if tier_f == Some(t) {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Secondary
                        },
                        false,
                        th,
                    )
                    .h(th.sz(24.0))
                    .px(px(8.0))
                    .text_size(gpui::rems(11.0 / 16.0))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.duru_tier_filter = Some(t);
                        cx.notify();
                    })),
                );
            }

            let query = app.duru_search.read(cx).value.trim().to_lowercase();
            let search = app.duru_search.update(cx, |inp, cx| {
                inp.render_with_theme(th, window, cx).into_any_element()
            });
            let shown: Vec<_> = all
                .iter()
                .filter(|e| {
                    tier_f.is_none_or(|t| e.tier == t)
                        && (!app.duru_hide_imported || !owned_ids.contains(e.hash))
                        && (e.title.to_lowercase().contains(&query)
                            || e.credits.to_lowercase().contains(&query))
                })
                .collect();
            let available: Vec<_> = shown
                .iter()
                .filter(|e| !owned_ids.contains(e.hash))
                .map(|e| e.id)
                .collect();
            let sel_n = app.duru_selected.len();
            let mut list = card(th)
                .p(px(16.0))
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(kicker(
                            format!(
                                "두루책방 KOREAN GRADED READERS ({} BOOKS · CC-BY-NC-SA)",
                                all.len()
                            ),
                            th.mauve_ink,
                        ))
                        .when(sel_n > 0, |d| {
                            d.child(
                                button(
                                    "duru-batch-dl",
                                    format!("Add selected ({sel_n})"),
                                    Some(Icon::Download),
                                    ButtonVariant::Primary,
                                    false,
                                    th,
                                )
                                .h(th.sz(25.0))
                                .px(px(10.0))
                                .text_size(gpui::rems(11.0 / 16.0))
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.import_duru_batch(cx);
                                    },
                                )),
                            )
                        }),
                )
                .child(search)
                .child(tier_row)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            button(
                                "duru-hide",
                                "Hide imported",
                                None,
                                if app.duru_hide_imported {
                                    ButtonVariant::Primary
                                } else {
                                    ButtonVariant::Secondary
                                },
                                false,
                                th,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.duru_hide_imported = !this.duru_hide_imported;
                                this.save_catalogue_prefs();
                                cx.notify();
                            })),
                        )
                        .child(
                            button(
                                "duru-shown",
                                "Select shown",
                                None,
                                ButtonVariant::Secondary,
                                available.is_empty(),
                                th,
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.duru_selected.extend(available.iter().copied());
                                    cx.notify();
                                },
                            )),
                        )
                        .child(
                            button(
                                "duru-clear",
                                "Clear",
                                None,
                                ButtonVariant::Secondary,
                                sel_n == 0,
                                th,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.duru_selected.clear();
                                cx.notify();
                            })),
                        )
                        .child(
                            button(
                                "duru-link",
                                "Publisher",
                                None,
                                ButtonVariant::Secondary,
                                false,
                                th,
                            )
                            .child(icon(Icon::GoToSource, 11.5, false, th.text))
                            .on_click(cx.listener(|_, _, _, cx| {
                                cx.open_url(hanstat_media::catalogues::duru::PUBLISHER)
                            })),
                        ),
                );
            for (i, ed) in shown.into_iter().enumerate() {
                let ed_clone = ed.clone();
                let ed_est = ed.clone();
                let ed_id = ed.id;
                let checked = app.duru_selected.contains(&ed_id);
                let in_lib = owned_ids.contains(ed.hash);
                let est = app.duru_estimates.get(&ed_id).cloned();
                let estimating = app.duru_estimating.contains(&ed_id);
                list = list.child(
                    div()
                        .id(("duru-row", i))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(10.0))
                        .px(px(10.0))
                        .py(px(7.0))
                        .rounded(px(7.0))
                        .bg(th.mantle)
                        .child(
                            div()
                                .id(("duru-chk", i))
                                .w(th.sz(18.0))
                                .h(th.sz(18.0))
                                .flex_none()
                                .rounded(px(4.5))
                                .bg(if checked { th.mauve } else { th.base })
                                .border_1()
                                .border_color(if checked { th.mauve } else { th.hairline })
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor(CursorStyle::PointingHand)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if in_lib {
                                        return;
                                    }
                                    if !this.duru_selected.remove(&ed_id) {
                                        this.duru_selected.insert(ed_id);
                                    }
                                    cx.notify();
                                }))
                                .when(checked, |d| {
                                    d.child(icon(Icon::Confirm, 11.0, true, th.on_accent))
                                }),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .text_size(gpui::rems(12.5 / 16.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(th.text)
                                        .truncate()
                                        .child(ed.title),
                                )
                                .child(
                                    div()
                                        .text_size(gpui::rems(11.0 / 16.0))
                                        .text_color(th.muted)
                                        .truncate()
                                        .child(format!(
                                            "Level {} · {:.1} MB · {}",
                                            ed.tier,
                                            ed.bytes as f64 / 1e6,
                                            ed.credits
                                        )),
                                )
                                .when_some(est.clone(), |d, e| {
                                    let diff =
                                        hanstat::anki::Difficulty::from_percent(e.coverage_pct);
                                    let (_, _, col, lbl) = th.difficulty_style(diff);
                                    d.child(
                                        div()
                                            .text_size(gpui::rems(10.5 / 16.0))
                                            .text_color(col)
                                            .truncate()
                                            .child(format!(
                                                "{:.1}% known · {} · {} syl · {} unknown words",
                                                e.coverage_pct,
                                                lbl,
                                                crate::store::fmt_int(e.total_chars),
                                                crate::store::fmt_int(e.unknown_unique_words),
                                            )),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .when(in_lib, |d| {
                                    d.child(pill_badge(
                                        "In Library",
                                        th.green,
                                        th.green_ink,
                                        th.dark,
                                    ))
                                })
                                .child(
                                    button(
                                        ("duru-est", i),
                                        if estimating {
                                            "Estimating…"
                                        } else if est.is_some() {
                                            "Re-estimate"
                                        } else {
                                            "Estimate"
                                        },
                                        None,
                                        ButtonVariant::Secondary,
                                        estimating,
                                        th,
                                    )
                                    .h(th.sz(24.0))
                                    .px(px(8.0))
                                    .text_size(gpui::rems(11.0 / 16.0))
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            this.estimate_duru_book_coverage(ed_est.clone(), cx);
                                        },
                                    )),
                                )
                                .child(
                                    button(
                                        ("duru-dl", i),
                                        if in_lib { "Open" } else { "Download & Read" },
                                        Some(if in_lib { Icon::Reader } else { Icon::Download }),
                                        ButtonVariant::Secondary,
                                        false,
                                        th,
                                    )
                                    .h(th.sz(24.0))
                                    .px(px(9.0))
                                    .text_size(gpui::rems(11.0 / 16.0))
                                    .on_click(cx.listener(
                                        move |this, _, win, cx| {
                                            if in_lib {
                                                this.close_active_modal(Some(win), cx);
                                                this.open_book_in_reader(ed_clone.hash, cx);
                                            } else {
                                                this.import_duru_book(ed_clone.clone(), cx);
                                            }
                                        },
                                    )),
                                ),
                        ),
                );
            }
            list
        }
    };

    modal_frame(
        820.0,
        Some(600.0),
        "Catalogues",
        None,
        modal_close_btn(th, cx),
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .px(px(20.0))
                    .py(px(12.0))
                    .border_b_1()
                    .border_color(th.hairline)
                    .bg(th.mantle)
                    .child(
                        segmented_track(th)
                            .when(du_enabled, |d| {
                                d.child(
                                    segmented_item(
                                        "ct-du",
                                        "DuChinese",
                                        tab == CatalogueTab::DuChinese,
                                        th,
                                    )
                                    .flex_1()
                                    .on_click(cx.listener(
                                        |this, _, _, cx| {
                                            this.catalogue_tab = CatalogueTab::DuChinese;
                                            this.refresh_duchinese_imported(cx);
                                            if this.du_entries.is_empty() {
                                                this.load_duchinese_catalogue(cx);
                                            } else {
                                                this.refresh_duchinese_estimates(cx);
                                            }
                                            cx.notify();
                                        },
                                    )),
                                )
                            })
                            .when(has_zh, |d| {
                                d.child(
                                    segmented_item(
                                        "ct-jj",
                                        "JJWXC",
                                        tab == CatalogueTab::Jjwxc,
                                        th,
                                    )
                                    .flex_1()
                                    .on_click(cx.listener(
                                        |this, _, _, cx| {
                                            this.catalogue_tab = CatalogueTab::Jjwxc;
                                            if !this.jj_session_checked {
                                                this.check_jjwxc_session_status(cx);
                                            }
                                            cx.notify();
                                        },
                                    )),
                                )
                                .child(
                                    segmented_item(
                                        "ct-cp",
                                        "Gongzicp",
                                        tab == CatalogueTab::Gongzicp,
                                        th,
                                    )
                                    .flex_1()
                                    .on_click(cx.listener(
                                        |this, _, _, cx| {
                                            this.catalogue_tab = CatalogueTab::Gongzicp;
                                            if !this.cp_session_checked {
                                                this.check_gongzicp_session_status(cx);
                                            }
                                            cx.notify();
                                        },
                                    )),
                                )
                                .child(
                                    segmented_item(
                                        "ct-my",
                                        "Myrics",
                                        tab == CatalogueTab::Myrics,
                                        th,
                                    )
                                    .flex_1()
                                    .on_click(cx.listener(
                                        |this, _, _, cx| {
                                            this.catalogue_tab = CatalogueTab::Myrics;
                                            if !this.my_session_checked {
                                                this.check_myrics_session_status(cx);
                                            }
                                            cx.notify();
                                        },
                                    )),
                                )
                                .child(
                                    segmented_item(
                                        "ct-sc",
                                        "Slow Chinese",
                                        tab == CatalogueTab::SlowChinese,
                                        th,
                                    )
                                    .flex_1()
                                    .on_click(cx.listener(
                                        |this, _, _, cx| {
                                            this.catalogue_tab = CatalogueTab::SlowChinese;
                                            if this.slow_episodes.is_empty() {
                                                this.load_slow_chinese_catalogue(cx);
                                            }
                                            cx.notify();
                                        },
                                    )),
                                )
                            })
                            .when(has_ko, |d| {
                                d.child(
                                    segmented_item(
                                        "ct-kr",
                                        "두루책방",
                                        tab == CatalogueTab::Duru,
                                        th,
                                    )
                                    .flex_1()
                                    .on_click(cx.listener(
                                        |this, _, _, cx| {
                                            this.catalogue_tab = CatalogueTab::Duru;
                                            cx.notify();
                                        },
                                    )),
                                )
                            }),
                    ),
            )
            .child(
                div()
                    .id("cat-body-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p(px(20.0))
                    .child(live_body),
            )
            .into_any_element(),
        None,
        th,
    )
}

/// Parsed release entry from `CHANGELOG.md`.
struct ChangelogRelease {
    version: hanstat::update::Version,
    heading: String,
    items: Vec<(String, String)>, // (section, bullet)
}

const CHANGELOG: &str = include_str!("../../../CHANGELOG.md");

fn parse_changelog_releases(text: &str) -> Vec<ChangelogRelease> {
    hanstat_reading_core::update::parse_changelog(text)
        .into_iter()
        .filter_map(|rel| {
            let version = rel.version?;
            let items = rel
                .sections
                .into_iter()
                .flat_map(|sec| {
                    let heading = sec.heading;
                    sec.items
                        .into_iter()
                        .map(move |item| (heading.clone(), item.replace("**", "")))
                })
                .collect();
            Some(ChangelogRelease {
                version,
                heading: rel.heading,
                items,
            })
        })
        .collect()
}

/// Decide at startup whether to show the "What's new" release notes popup.
///
/// Mirrors the pre-GPUI behaviour:
/// - `None` or unparseable (fresh install): record `current`, show nothing.
/// - `Some(last) if last >= current`: show nothing, keep newer version recorded.
/// - `Some(last)` with `last < current`: show releases in `(last, current]` if
///   any exist in `CHANGELOG.md`, and record `current`.
pub fn whats_new_at_start(
    recorded: Option<&str>,
    current: hanstat::update::Version,
) -> (Option<hanstat::update::Version>, bool) {
    match recorded.and_then(hanstat::update::parse_version) {
        None => (None, true),
        Some(last) if last >= current => (None, false),
        Some(last) => {
            let has_notes = parse_changelog_releases(CHANGELOG)
                .into_iter()
                .any(|r| last < r.version && r.version <= current);
            (has_notes.then_some(last), true)
        }
    }
}

fn cached_changelog_releases() -> &'static [ChangelogRelease] {
    static PARSED: std::sync::OnceLock<Vec<ChangelogRelease>> = std::sync::OnceLock::new();
    PARSED.get_or_init(|| parse_changelog_releases(CHANGELOG))
}

/// Editorial What's New dialog parsed directly from the repository `CHANGELOG.md`.
pub fn render_whats_new_modal(app: &YeduApp, th: &YeduTheme, cx: &mut Context<YeduApp>) -> Div {
    let current = hanstat::update::current_version();
    let all_releases = cached_changelog_releases();
    let filtered_since = app.whats_new_since;

    let mut releases: Vec<&ChangelogRelease> = if let Some(since) = filtered_since {
        let mut r: Vec<_> = all_releases
            .iter()
            .filter(|rel| since < rel.version && rel.version <= current)
            .collect();
        r.sort_by_key(|rel| std::cmp::Reverse(rel.version));
        r
    } else {
        all_releases.iter().take(20).collect()
    };
    if releases.is_empty() {
        releases = all_releases.iter().take(12).collect();
    }

    let mut list = div().flex().flex_col().gap(px(14.0));
    if filtered_since.is_some() {
        list = list.child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(10.0))
                .px(px(12.0))
                .py(px(8.0))
                .rounded(px(10.0))
                .bg(with_alpha(th.mauve, 0.10))
                .border_1()
                .border_color(with_alpha(th.mauve, 0.25))
                .child(
                    div()
                        .text_size(gpui::rems(12.5 / 16.0))
                        .text_color(th.subtext1)
                        .child(format!(
                            "Updated to {} — here’s what changed since your last version.",
                            hanstat::update::format_version(current)
                        )),
                )
                .child(
                    button(
                        "whats-new-show-all",
                        "Full changelog",
                        None,
                        ButtonVariant::Ghost,
                        false,
                        th,
                    )
                    .h(th.sz(26.0))
                    .px(px(8.0))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.whats_new_since = None;
                        cx.notify();
                    })),
                ),
        );
    }

    for rel in releases {
        let mut rcard = card(th).p(px(16.0)).flex().flex_col().gap(px(8.0)).child(
            div()
                .text_size(gpui::rems(14.0 / 16.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(th.mauve_ink)
                .child(rel.heading.clone()),
        );
        for (sec, text) in &rel.items {
            let (bg, fg) = match sec.as_str() {
                "Added" => (th.green, th.green_ink),
                "Fixed" => (th.blue, th.blue_ink),
                _ => (th.peach, th.peach_ink),
            };
            rcard = rcard.child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(8.0))
                    .when(!sec.is_empty(), |d| {
                        d.child(pill_badge(sec.clone(), bg, fg, th.dark))
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(gpui::rems(12.2 / 16.0))
                            .line_height(th.sz(18.5))
                            .text_color(th.subtext1)
                            .child(text.clone()),
                    ),
            );
        }
        list = list.child(rcard);
    }

    modal_frame(
        740.0,
        Some(620.0),
        "What’s New in 夜读",
        None,
        modal_close_btn(th, cx),
        div()
            .id("whats-new-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .p(px(22.0))
            .child(list)
            .into_any_element(),
        None,
        th,
    )
}

/// Custom 15-colour Reader Theme Editor modal (persists to `custom_themes.json`).
pub fn render_custom_theme_modal(
    app: &YeduApp,
    th: &YeduTheme,
    window: &Window,
    cx: &mut Context<YeduApp>,
) -> Div {
    let preview_rth = app.custom_theme_draft.to_reader_theme();
    let active_slot = app.custom_theme_active_slot;
    let is_editing = app.custom_theme_editing_id.is_some();
    let edit_id = app.custom_theme_editing_id.clone();

    let name_el = app.custom_theme_name_input.update(cx, |inp, cx| {
        inp.render_with_theme(th, window, cx).into_any_element()
    });
    let hex_el = app.custom_theme_hex_input.update(cx, |inp, cx| {
        inp.render_with_theme(th, window, cx).into_any_element()
    });

    let slots: [(&str, usize); 17] = [
        ("Page", 0),
        ("Desk", 1),
        ("Bar / Popover", 2),
        ("Body ink", 3),
        ("UI text", 4),
        ("Subtle", 5),
        ("Muted", 6),
        ("Accent", 7),
        ("Lookup highlight", 8),
        ("TTS highlight", 9),
        ("Unknown word", 10),
        ("New word", 11),
        ("Learning word", 12),
        ("Young word", 13),
        ("Mature word", 14),
        ("Alert / Red", 15),
        ("Search active (Orange)", 16),
    ];

    let active_rgb =
        crate::theme::parse_hex_u32(app.custom_theme_slot_hex(active_slot)).unwrap_or(0x888888);
    let cur_r = ((active_rgb >> 16) & 0xff) as u8;
    let cur_g = ((active_rgb >> 8) & 0xff) as u8;
    let cur_b = (active_rgb & 0xff) as u8;
    let rgb_slider_row = |ch_idx: usize, label: &'static str, val: u8, bar_col: gpui::Hsla| {
        let mut ticks = div().flex_1().flex().items_center().gap(px(2.0));
        for step in 0..=16u8 {
            let v = if step == 16 { 255u8 } else { step * 16 };
            let active = val >= v;
            ticks = ticks.child(
                div()
                    .id((
                        gpui::SharedString::from(format!("ct-rgb-{ch_idx}")),
                        step as usize,
                    ))
                    .flex_1()
                    .h(px(14.0))
                    .rounded(px(2.0))
                    .bg(if active {
                        bar_col
                    } else {
                        with_alpha(th.surface1, 0.65)
                    })
                    .cursor(CursorStyle::PointingHand)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let cur = crate::theme::parse_hex_u32(
                            this.custom_theme_slot_hex(this.custom_theme_active_slot),
                        )
                        .unwrap_or(0x888888);
                        let mut r = ((cur >> 16) & 0xff) as u8;
                        let mut g = ((cur >> 8) & 0xff) as u8;
                        let mut b = (cur & 0xff) as u8;
                        match ch_idx {
                            0 => r = v,
                            1 => g = v,
                            _ => b = v,
                        }
                        let hx = format!("#{r:02x}{g:02x}{b:02x}");
                        this.set_custom_theme_slot_hex(this.custom_theme_active_slot, hx.clone());
                        this.custom_theme_hex_input.update(cx, |inp, cx| {
                            inp.value = hx;
                            cx.notify();
                        });
                        cx.notify();
                    })),
            );
        }
        div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(
                div()
                    .w(px(16.0))
                    .text_size(gpui::rems(11.0 / 16.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(th.muted)
                    .child(label),
            )
            .child(ticks)
            .child(
                div()
                    .w(px(30.0))
                    .text_size(gpui::rems(11.0 / 16.0))
                    .text_color(th.subtext1)
                    .child(format!("{val:3}")),
            )
    };
    let rgb_box = div()
        .p(px(10.0))
        .rounded(px(8.0))
        .bg(th.mantle)
        .border_1()
        .border_color(th.hairline)
        .flex()
        .flex_col()
        .gap(px(5.0))
        .child(rgb_slider_row(0, "R", cur_r, th.red))
        .child(rgb_slider_row(1, "G", cur_g, th.green))
        .child(rgb_slider_row(2, "B", cur_b, th.blue));

    let mut slot_grid = div().flex().flex_wrap().gap(px(6.0));
    for (label, idx) in slots {
        let hex_str = app.custom_theme_slot_hex(idx).to_owned();
        let col = crate::theme::parse_hex_u32(&hex_str)
            .map(crate::theme::hex)
            .unwrap_or(th.surface1);
        let selected = active_slot == idx;
        let hex_for_click = hex_str.clone();
        slot_grid = slot_grid.child(
            div()
                .id(("ct-slot", idx))
                .w(th.sz(148.0))
                .overflow_hidden()
                .px(px(8.0))
                .py(px(6.0))
                .rounded(px(8.0))
                .bg(if selected {
                    with_alpha(th.mauve, if th.dark { 0.20 } else { 0.14 })
                } else {
                    th.mantle
                })
                .border_1()
                .border_color(if selected { th.mauve } else { th.hairline })
                .cursor(CursorStyle::PointingHand)
                .flex()
                .items_center()
                .gap(px(8.0))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.custom_theme_active_slot = idx;
                    let v = hex_for_click.clone();
                    this.custom_theme_hex_input.update(cx, |inp, cx| {
                        inp.value = v;
                        cx.notify();
                    });
                    cx.notify();
                }))
                .child(
                    div()
                        .w(px(18.0))
                        .h(px(18.0))
                        .rounded(px(5.0))
                        .bg(col)
                        .border_1()
                        .border_color(th.hairline)
                        .flex_none(),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .text_size(gpui::rems(11.0 / 16.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(th.text)
                                .truncate()
                                .child(label),
                        )
                        .child(
                            div()
                                .text_size(gpui::rems(10.0 / 16.0))
                                .text_color(th.muted)
                                .truncate()
                                .child(hex_str),
                        ),
                ),
        );
    }

    // Curated colour swatches for 1-click painting of the active slot
    let quick_palette = [
        "#fdfdfc", "#f7f6eb", "#fdf6e3", "#eff1f5", "#faf4ed", "#fbf1c7", "#1e1e2e", "#181825",
        "#11111b", "#000000", "#2e3440", "#1a1b26", "#282828", "#2c1f1b", "#002b36", "#191724",
        "#cdd6f4", "#4c4f69", "#1b1b1b", "#ede6d3", "#cba6f7", "#8839ef", "#89b4fa", "#1e66f5",
        "#94e2d5", "#179299", "#a6e3a1", "#40a02b", "#f9e2af", "#df8e1d", "#fab387", "#f38ba8",
    ];
    let mut quick_row = div().flex().flex_wrap().gap(px(5.0));
    for (qi, &qh) in quick_palette.iter().enumerate() {
        let col = crate::theme::parse_hex_u32(qh)
            .map(crate::theme::hex)
            .unwrap_or(th.mauve);
        quick_row = quick_row.child(
            div()
                .id(("ct-qsw", qi))
                .w(th.sz(22.0))
                .h(th.sz(22.0))
                .rounded(px(5.0))
                .bg(col)
                .border_1()
                .border_color(th.hairline)
                .cursor(CursorStyle::PointingHand)
                .on_click(cx.listener(move |this, _, _, cx| {
                    let s = qh.to_owned();
                    this.set_custom_theme_slot_hex(this.custom_theme_active_slot, s.clone());
                    this.custom_theme_hex_input.update(cx, |inp, cx| {
                        inp.value = s;
                        cx.notify();
                    });
                    cx.notify();
                })),
        );
    }

    // Start-from preset row (all 19 built-in themes)
    let mut base_row = div().flex().flex_wrap().gap(px(5.0));
    for (bi, t) in READER_THEMES.iter().enumerate() {
        base_row = base_row.child(
            button(
                ("ct-base", bi),
                t.name,
                None,
                ButtonVariant::Secondary,
                false,
                th,
            )
            .h(th.sz(22.0))
            .px(px(7.0))
            .text_size(gpui::rems(10.5 / 16.0))
            .on_click(cx.listener(move |this, _, _, cx| {
                let name = this.custom_theme_draft.name.clone();
                let id = this.custom_theme_draft.id.clone();
                this.custom_theme_draft =
                    crate::theme::CustomThemeSpec::from_reader_theme(t, &id, &name);
                let cur_hex = this
                    .custom_theme_slot_hex(this.custom_theme_active_slot)
                    .to_owned();
                this.custom_theme_hex_input.update(cx, |inp, cx| {
                    inp.value = cur_hex;
                    cx.notify();
                });
                cx.notify();
            })),
        );
    }

    modal_frame(
        880.0,
        Some(640.0),
        "Custom Reader Theme Editor",
        None,
        modal_close_btn(th, cx),
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .child(
                // Left live preview
                div()
                    .id("ct-preview-scroll")
                    .w(th.sz(300.0))
                    .flex_none()
                    .h_full()
                    .overflow_y_scroll()
                    .p(px(18.0))
                    .bg(preview_rth.desk())
                    .border_r_1()
                    .border_color(th.hairline)
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .child(
                        div()
                            .px(px(12.0))
                            .py(px(8.0))
                            .rounded(px(8.0))
                            .bg(preview_rth.bar())
                            .border_1()
                            .border_color(preview_rth.border())
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(gpui::rems(11.5 / 16.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(preview_rth.text())
                                    .child(app.custom_theme_draft.name.clone()),
                            )
                            .child(icon(Icon::Type, 13.0, false, preview_rth.accent())),
                    )
                    .child(
                        div()
                            .flex_1()
                            .p(px(18.0))
                            .rounded(px(10.0))
                            .bg(preview_rth.page())
                            .border_1()
                            .border_color(preview_rth.border())
                            .flex()
                            .flex_col()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .text_size(gpui::rems(14.0 / 16.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(preview_rth.text())
                                    .child("第一章 · 夜读"),
                            )
                            .child(
                                div()
                                    .text_size(gpui::rems(14.5 / 16.0))
                                    .line_height(th.sz(24.0))
                                    .text_color(preview_rth.ink())
                                    .child("　　夏夜的风轻轻吹过窗台，远处的灯火如同散落的星辰。"),
                            )
                            .child(
                                div()
                                    .px(px(6.0))
                                    .py(px(3.0))
                                    .rounded(px(5.0))
                                    .bg(with_alpha(crate::theme::hex(preview_rth.yellow), 0.34))
                                    .text_size(gpui::rems(13.0 / 16.0))
                                    .text_color(preview_rth.ink())
                                    .child("星辰 · Lookup highlight"),
                            )
                            .child(
                                div()
                                    .px(px(6.0))
                                    .py(px(3.0))
                                    .rounded(px(5.0))
                                    .bg(with_alpha(crate::theme::hex(preview_rth.cyan), 0.25))
                                    .text_size(gpui::rems(13.0 / 16.0))
                                    .text_color(preview_rth.ink())
                                    .child("Read aloud highlight"),
                            )
                            .child(div().pt(px(8.0)).flex().flex_wrap().gap(px(6.0)).children(
                                ["Unk", "New", "Lrn", "Yng", "Mat"].iter().enumerate().map(
                                    |(wi, &lbl)| {
                                        div()
                                            .pb(px(2.0))
                                            .border_b_2()
                                            .border_color(crate::theme::hex(preview_rth.words[wi]))
                                            .text_size(gpui::rems(11.0 / 16.0))
                                            .text_color(preview_rth.subtle())
                                            .child(lbl)
                                    },
                                ),
                            ))
                            .child(
                                div()
                                    .mt_auto()
                                    .text_size(gpui::rems(10.5 / 16.0))
                                    .text_color(preview_rth.muted())
                                    .child("Page 1 / 12 · Chapter 8%"),
                            ),
                    ),
            )
            .child(
                // Right: scrollable controls + sticky footer
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .id("ct-editor-scroll")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .p(px(20.0))
                            .flex()
                            .flex_col()
                            .gap(px(14.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(10.0))
                                    .child(div().flex_1().child(name_el))
                                    .child(div().w(th.sz(130.0)).child(hex_el)),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(5.0))
                                    .child(kicker("START FROM BASE PALETTE", th.muted))
                                    .child(base_row),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(6.0))
                                    .child(kicker(
                                        "COLOUR SLOTS (CLICK A SLOT, THEN PICK OR TYPE HEX)",
                                        th.muted,
                                    ))
                                    .child(slot_grid),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(6.0))
                                    .child(kicker("RGB CHANNEL SLIDERS (ACTIVE SLOT)", th.muted))
                                    .child(rgb_box),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(5.0))
                                    .child(kicker("QUICK SWATCHES", th.muted))
                                    .child(quick_row),
                            ),
                    )
                    .child(
                        div()
                            .flex_none()
                            .px(px(20.0))
                            .py(px(14.0))
                            .border_t_1()
                            .border_color(th.hairline)
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .child(div().when(is_editing, |d| {
                                let id_del = edit_id.clone().unwrap_or_default();
                                d.child(
                                    button(
                                        "ct-del",
                                        "Delete theme",
                                        Some(Icon::Delete),
                                        ButtonVariant::Danger,
                                        false,
                                        th,
                                    )
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            this.delete_custom_theme(&id_del, cx);
                                        },
                                    )),
                                )
                            }))
                            .child(
                                div()
                                    .flex()
                                    .gap(px(8.0))
                                    .child(
                                        button(
                                            "ct-cancel",
                                            "Cancel",
                                            None,
                                            ButtonVariant::Secondary,
                                            false,
                                            th,
                                        )
                                        .on_click(
                                            cx.listener(|this, _, win, cx| {
                                                this.close_active_modal(Some(win), cx);
                                            }),
                                        ),
                                    )
                                    .child(
                                        button(
                                            "ct-save",
                                            "Save & Apply",
                                            Some(Icon::Confirm),
                                            ButtonVariant::Primary,
                                            false,
                                            th,
                                        )
                                        .on_click(
                                            cx.listener(|this, _, _, cx| {
                                                this.save_custom_theme_draft(cx);
                                            }),
                                        ),
                                    ),
                            ),
                    ),
            )
            .into_any_element(),
        None,
        th,
    )
}

/// Local Qwen3-TTS Voice Designer modal (generates & saves reusable custom voice references).
pub fn render_voice_designer_modal(
    app: &YeduApp,
    th: &YeduTheme,
    window: &Window,
    cx: &mut Context<YeduApp>,
) -> Div {
    let name_el = app.vd_name_input.update(cx, |inp, cx| {
        inp.render_with_theme(th, window, cx).into_any_element()
    });
    let desc_el = app.vd_desc_input.update(cx, |inp, cx| {
        inp.render_with_theme(th, window, cx).into_any_element()
    });
    let text_el = app.vd_text_input.update(cx, |inp, cx| {
        inp.render_with_theme(th, window, cx).into_any_element()
    });
    let has_sample = app.vd_sample.is_some();
    let design_ready = hanstat::tts_core::local::design_downloaded();
    let saved_voices = app.tts.config.saved_local_voices.clone();

    let mut saved_col = div().flex().flex_col().gap(px(6.0));
    for (i, sv) in saved_voices.iter().enumerate() {
        let id_exp = sv.id.clone();
        let name_exp = sv.name.clone();
        let id_del = sv.id.clone();
        saved_col = saved_col.child(
            div()
                .px(px(10.0))
                .py(px(7.0))
                .rounded(px(7.0))
                .bg(th.mantle)
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .text_size(gpui::rems(12.5 / 16.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(th.text)
                                .truncate()
                                .child(sv.name.clone()),
                        )
                        .child(
                            div()
                                .text_size(gpui::rems(11.0 / 16.0))
                                .text_color(th.muted)
                                .truncate()
                                .child(sv.description.clone()),
                        ),
                )
                .child(
                    div()
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            button(
                                ("vd-export", i),
                                "Export",
                                Some(Icon::Export),
                                ButtonVariant::Secondary,
                                false,
                                th,
                            )
                            .h(th.sz(24.0))
                            .px(px(8.0))
                            .gap(px(4.0))
                            .text_size(gpui::rems(11.0 / 16.0))
                            .tooltip(tip("Export as .voice file", th.dark))
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.export_local_voice_dialog(
                                        id_exp.clone(),
                                        name_exp.clone(),
                                        cx,
                                    );
                                },
                            )),
                        )
                        .child(
                            button(
                                ("vd-del", i),
                                "Delete",
                                Some(Icon::Delete),
                                ButtonVariant::Danger,
                                false,
                                th,
                            )
                            .h(th.sz(24.0))
                            .px(px(8.0))
                            .text_size(gpui::rems(11.0 / 16.0))
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.delete_saved_local_voice(id_del.clone(), cx);
                                },
                            )),
                        ),
                ),
        );
    }

    modal_frame(
        700.0,
        None,
        "Local Qwen3-TTS Voice Designer",
        None,
        modal_close_btn(th, cx),
        div()
            .id("vd-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .p(px(22.0))
            .flex()
            .flex_col()
            .gap(px(14.0))
            .when(!design_ready, |d| {
                    d.child(
                        div()
                            .p(px(12.0))
                            .rounded(px(9.0))
                            .bg(with_alpha(th.peach, 0.14))
                            .border_1()
                            .border_color(with_alpha(th.peach, 0.35))
                            .text_size(gpui::rems(12.0 / 16.0))
                            .text_color(th.peach_ink)
                            .child("Qwen3-TTS VoiceDesign model is not downloaded yet — download it under Settings → Storage & models first."),
                    )
                })
                .child(
                    card(th)
                        .p(px(16.0))
                        .flex()
                        .flex_col()
                        .gap(px(10.0))
                        .child(kicker("CREATE A NEW CUSTOM VOICE", th.mauve_ink))
                        .child({
                            let mut preset_row = div()
                                .w_full()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap(px(6.0));
                            let vis_vd_langs = app.visible_languages(&[]);
                            for (pi, &preset) in crate::tts_engine::VOICE_DESIGN_PRESETS
                                .iter()
                                .enumerate()
                            {
                                if !vis_vd_langs.contains(&preset.lang) {
                                    continue;
                                }
                                let active = app.vd_lang == preset.lang;
                                preset_row = preset_row.child(
                                    button(
                                        ("vd-preset", pi),
                                        preset.label,
                                        None,
                                        if active {
                                            ButtonVariant::Primary
                                        } else {
                                            ButtonVariant::Secondary
                                        },
                                        false,
                                        th,
                                    )
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.apply_voice_design_preset(preset, cx);
                                    })),
                                );
                            }
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(4.0))
                                .child(kicker("PRESETS", th.muted))
                                .child(preset_row)
                        })
                        .child(div().flex().flex_col().gap(px(4.0)).child(kicker("NAME", th.muted)).child(name_el))
                        .child(div().flex().flex_col().gap(px(4.0)).child(kicker("VOICE DESCRIPTION", th.muted)).child(desc_el))
                        .child(div().flex().flex_col().gap(px(4.0)).child(kicker("SAMPLE TEXT", th.muted)).child(text_el))
                        .child(
                            div()
                                .pt(px(4.0))
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    button(
                                        "vd-gen",
                                        if app.vd_busy { "Generating on GPU…" } else { "Generate Preview" },
                                        Some(Icon::Play),
                                        ButtonVariant::Primary,
                                        app.vd_busy || !design_ready,
                                        th,
                                    )
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.generate_designed_voice_sample(cx);
                                    })),
                                )
                                .when(has_sample, |row| {
                                    row.child(
                                        button("vd-replay", "Replay", Some(Icon::Replay), ButtonVariant::Secondary, false, th)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.audition_designed_voice_sample(cx);
                                            })),
                                    )
                                    .child(
                                        button("vd-save", "Save Voice", Some(Icon::Confirm), ButtonVariant::Primary, false, th)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.save_designed_voice(cx);
                                            })),
                                    )
                                }),
                        ),
                )
                .when(!saved_voices.is_empty(), |d| {
                    d.child(
                        card(th)
                            .p(px(16.0))
                            .flex()
                            .flex_col()
                            .gap(px(8.0))
                            .child(kicker(format!("SAVED VOICES ({})", saved_voices.len()), th.muted))
                            .child(saved_col),
                    )
                })
            .into_any_element(),
        None,
        th,
    )
}

pub(super) fn modal_close_btn(th: &YeduTheme, cx: &mut Context<YeduApp>) -> gpui::AnyElement {
    icon_button("extra-modal-close", Icon::Close, false, None, th)
        .on_click(cx.listener(|this, _, win, cx| {
            this.close_active_modal(Some(win), cx);
        }))
        .into_any_element()
}

/// Paint a crisp QR code matrix onto a GPUI `canvas` inside a light quiet-zone card.
#[cfg(test)]
mod whats_new_tests {
    use super::*;

    #[test]
    fn startup_upgrade_triggers_release_notes() {
        let cur = hanstat::update::current_version();
        // Fresh install: record version, do not pop up.
        assert_eq!(whats_new_at_start(None, cur), (None, true));
        // Same version: do not pop up, do not rewrite.
        let cur_str = hanstat::update::format_version(cur);
        assert_eq!(whats_new_at_start(Some(&cur_str), cur), (None, false));
        // Upgrading from an older version: pop up and record current.
        let (since, record) = whats_new_at_start(Some("2026.12.08.01"), cur);
        assert!(record);
        assert_eq!(since, Some((2026, 12, 8, 1)));
    }
}

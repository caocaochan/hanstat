//! Additional studio modals:
//! - Book analysis PNG export (general or personal, with live preview)
//! - Quote Card PNG Export (live offscreen preview + 11 themes + 3 aspects)
//! - Android LAN QR Pairing & Dropbox Cloud Sync
//! - Online Catalogues (DuChinese, JJWXC, Slow Chinese, Duru) & `.hbook` Audio Packages
//! - What's New release notes

use crate::app::{CatalogueTab, DuSort, SyncTab, YeduApp};
use crate::catalogues_backend::{duchinese_account_email, duchinese_signed_in, duru_catalogue};
use crate::components::{
    ButtonVariant, button, card, icon_button, kicker, modal_frame, pill_badge, segmented_item,
    segmented_track, text_input, tip, toggle_switch, two_step_danger_button,
};
use crate::icons::{Icon, icon};
use crate::quote_export::{QuoteAspect, rgba_to_render_image};
use crate::sync_backend::{first_lan_ipv4, is_dropbox_connected, lan_ipv4_interfaces};
use crate::theme::{READER_THEMES, ReaderThemeGpui, YeduTheme, resolve_reader_theme, with_alpha};
use gpui::{
    Bounds, Context, CursorStyle, Div, FontWeight, Pixels, Window, canvas, div, fill, img, point,
    prelude::*, px, size,
};
use qrcodegen::{QrCode, QrCodeEcc};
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
            row = row.child(icon(Icon::Check, 15., false, t.ink()));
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
                        Some(Icon::Download),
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
                                        Icon::Check,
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
        .flex_1()
        .min_w_0()
        .min_h_0()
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
                        Some(Icon::BookOpen),
                        ButtonVariant::Secondary,
                        false,
                        th,
                    )
                    .flex_none()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.active_modal = None;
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
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    div()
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
                Some(Icon::SpeakerHigh),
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
        let max_box = 370.0_f32;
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
    let t_font_label = app
        .quote_title_font_name
        .as_deref()
        .unwrap_or("WenKai (Default)")
        .to_owned();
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
                    .w(px(400.0))
                    .flex_none()
                    .h_full()
                    .bg(th.mantle)
                    .border_r_1()
                    .border_color(th.hairline)
                    .flex()
                    .items_center()
                    .justify_center()
                    .p(px(24.0))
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
                                                    if !font_names_t.is_empty() {
                                                        let next = match &this.quote_title_font_name
                                                        {
                                                            None => Some(font_names_t[0].clone()),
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
                                                    }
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
                                            if app.quote_show_chapter {
                                                "Chapter ✓"
                                            } else {
                                                "Chapter"
                                            },
                                            None,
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
                                            if app.quote_show_date {
                                                "Date ✓"
                                            } else {
                                                "Date"
                                            },
                                            None,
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
                                            if app.quote_show_seal {
                                                "夜读 Seal ✓"
                                            } else {
                                                "夜读 Seal"
                                            },
                                            None,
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
                                    Some(Icon::Download),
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

/// Android LAN QR Pairing & Dropbox Cloud Sync modal.
pub fn render_sync_modal(app: &YeduApp, th: &YeduTheme, cx: &mut Context<YeduApp>) -> Div {
    let tab = app.sync_tab;
    let body: Div = match tab {
        SyncTab::AndroidLan => {
            let (pairing_uri, status_line, word_code, fp_str, ip_hint) = if let Some(srv) =
                &app.lan_server
            {
                let hint = if srv.pairing_port == hanstat_reading_core::lan::DEFAULT_PAIRING_PORT {
                    srv.ip.to_string()
                } else {
                    format!("{}:{}", srv.ip, srv.pairing_port)
                };
                (
                    srv.pairing_uri.clone(),
                    srv.status_text(),
                    srv.word_code.clone(),
                    srv.cert_fingerprint.clone(),
                    hint,
                )
            } else {
                let ip = first_lan_ipv4().unwrap_or_else(|| "127.0.0.1".to_owned());
                (
                    format!("yedu-lan://pair?host={ip}&port=48219&v=1"),
                    app.lan_error
                        .clone()
                        .unwrap_or_else(|| format!("Ready on {ip}")),
                    String::new(),
                    "—".to_owned(),
                    ip,
                )
            };
            let has_live_qr = app
                .lan_server
                .as_ref()
                .is_some_and(|s| s.pairing.is_some() && !s.pairing_uri.is_empty());
            let word_code_display = (!word_code.is_empty())
                .then(|| hanstat_reading_core::lan::display_danmei_code(&word_code));
            let word_code_copy = word_code.replace('-', " ");
            let qr_el = if has_live_qr {
                render_qr_canvas(&pairing_uri, 224.0, th)
            } else {
                div()
                    .flex_none()
                    .w(px(224.0))
                    .h(px(224.0))
                    .p(px(16.0))
                    .rounded(px(12.0))
                    .bg(th.mantle)
                    .border_1()
                    .border_color(th.hairline)
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(10.0))
                    .child(icon(Icon::CheckCircle, 32.0, true, th.green_ink))
                    .child(
                        div()
                            .text_size(gpui::rems(12.0 / 16.0))
                            .text_color(th.subtext1)
                            .child("Click Refresh to pair a device"),
                    )
                    .child(
                        button(
                            "lan-qr-restart",
                            "New pairing code",
                            Some(Icon::ArrowClockwise),
                            ButtonVariant::Secondary,
                            false,
                            th,
                        )
                        .h(th.sz(28.0))
                        .px(px(10.0))
                        .text_size(gpui::rems(11.5 / 16.0))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.refresh_lan_qr(cx);
                        })),
                    )
            };
            let peers = app
                .lan_server
                .as_ref()
                .map(|s| s.paired_peers())
                .unwrap_or_default();

            let mut peers_card = card(th).p(px(16.0)).flex().flex_col().gap(px(10.0)).child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(kicker(
                        format!("PAIRED ANDROID DEVICES ({})", peers.len()),
                        th.muted,
                    ))
                    .when(app.lan_server.is_some(), |d| {
                        d.child(
                            button(
                                "lan-refresh-qr",
                                "Refresh code",
                                Some(Icon::ArrowClockwise),
                                ButtonVariant::Secondary,
                                false,
                                th,
                            )
                            .h(th.sz(24.0))
                            .px(px(9.0))
                            .text_size(gpui::rems(11.0 / 16.0))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.refresh_lan_qr(cx);
                            })),
                        )
                    }),
            );
            if peers.is_empty() {
                peers_card = peers_card.child(
                    div()
                        .text_size(gpui::rems(12.5 / 16.0))
                        .text_color(th.subtext1)
                        .child("No Android phones paired yet. Open 夜读 on Android → Settings → Sync with Desktop and scan the QR code."),
                );
            } else {
                for (pi, peer) in peers.into_iter().enumerate() {
                    let pid_forget = peer.id.clone();
                    let pref_chip =
                        |cid: &'static str, lbl: &'static str, desc: &'static str, on: bool| {
                            div()
                                .id((cid, pi))
                                .px(px(7.0))
                                .py(px(3.0))
                                .rounded(px(5.5))
                                .bg(if on {
                                    with_alpha(th.mauve, if th.dark { 0.22 } else { 0.14 })
                                } else {
                                    th.base
                                })
                                .border_1()
                                .border_color(if on { th.mauve } else { th.hairline })
                                .cursor(CursorStyle::PointingHand)
                                .tooltip(tip(desc, th.dark))
                                .text_size(gpui::rems(10.5 / 16.0))
                                .font_weight(if on {
                                    FontWeight::SEMIBOLD
                                } else {
                                    FontWeight::NORMAL
                                })
                                .text_color(if on { th.mauve_ink } else { th.muted })
                                .child(lbl)
                        };
                    let prefs = peer.prefs;
                    let id0 = peer.id.clone();
                    let id_au = peer.id.clone();
                    let id1 = peer.id.clone();
                    let id2 = peer.id.clone();
                    let id3 = peer.id.clone();
                    let id4 = peer.id.clone();
                    let id_lt = peer.id.clone();

                    peers_card = peers_card.child(
                        div()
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
                                            .flex()
                                            .items_center()
                                            .gap(px(8.0))
                                            .child(
                                                div()
                                                    .text_size(gpui::rems(13.0 / 16.0))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(th.text)
                                                    .child(peer.name),
                                            )
                                            .child(pill_badge(
                                                "Paired",
                                                th.green,
                                                th.green_ink,
                                                th.dark,
                                            )),
                                    )
                                    .child({
                                        let armed = app.forget_peer_armed.as_deref() == Some(pid_forget.as_str());
                                        two_step_danger_button(
                                            ("lan-forget", pi),
                                            "Forget",
                                            "Confirm forget?",
                                            None,
                                            armed,
                                            th,
                                        )
                                        .h(th.sz(24.0))
                                        .px(px(8.0))
                                        .text_size(gpui::rems(11.0 / 16.0))
                                        .on_click(
                                            cx.listener(move |this, _, _, cx| {
                                                if this.forget_peer_armed.as_deref() != Some(pid_forget.as_str()) {
                                                    this.forget_peer_armed = Some(pid_forget.clone());
                                                    cx.notify();
                                                    return;
                                                }
                                                this.forget_peer_armed = None;
                                                this.forget_lan_peer(pid_forget.clone(), cx);
                                            }),
                                        )
                                    }),
                            )
                            .child({
                                let grp = |title: &'static str, row: Div| {
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(4.0))
                                        .child(
                                            div()
                                                .text_size(gpui::rems(9.5 / 16.0))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(th.muted)
                                                .child(title),
                                        )
                                        .child(row)
                                };
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(7.0))
                                    .child(grp(
                                        "LIBRARY & READING",
                                        div()
                                            .flex()
                                            .flex_wrap()
                                            .gap(px(5.0))
                                            .child(
                                                pref_chip(
                                                    "pp-bk",
                                                    "Books",
                                                    "Sync EPUB/TXT book files with this Android device",
                                                    prefs.book_files,
                                                )
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    let mut np = prefs;
                                                    np.book_files = !np.book_files;
                                                    this.update_lan_peer_prefs(id0.clone(), np, cx);
                                                })),
                                            )
                                            .child(
                                                pref_chip(
                                                    "pp-au",
                                                    "Audio",
                                                    if app.store.settings.duchinese.enabled {
                                                        "Sync DuChinese native audio and cached TTS clips"
                                                    } else {
                                                        "Sync native chapter audio and cached TTS clips"
                                                    },
                                                    prefs.audio,
                                                )
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    let mut np = prefs;
                                                    np.audio = !np.audio;
                                                    this.update_lan_peer_prefs(id_au.clone(), np, cx);
                                                })),
                                            )
                                            .child(
                                                pref_chip(
                                                    "pp-pl",
                                                    "Positions",
                                                    "Sync chapter & page reading positions bidirectionally",
                                                    prefs.places,
                                                )
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    let mut np = prefs;
                                                    np.places = !np.places;
                                                    this.update_lan_peer_prefs(id1.clone(), np, cx);
                                                })),
                                            )
                                            .child(
                                                pref_chip(
                                                    "pp-ss",
                                                    "Stats",
                                                    "Sync reading sessions, streaks & daily time totals",
                                                    prefs.sessions,
                                                )
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    let mut np = prefs;
                                                    np.sessions = !np.sessions;
                                                    this.update_lan_peer_prefs(id2.clone(), np, cx);
                                                })),
                                            )
                                            .child(
                                                pref_chip(
                                                    "pp-sv",
                                                    "Saved",
                                                    "Sync bookmarks and saved passages",
                                                    prefs.saved_items,
                                                )
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    let mut np = prefs;
                                                    np.saved_items = !np.saved_items;
                                                    this.update_lan_peer_prefs(id3.clone(), np, cx);
                                                })),
                                            )
                                            .child(
                                                pref_chip(
                                                    "pp-rp",
                                                    "Reading Path",
                                                    "Sync Reading Path settings, exclusions & manual order",
                                                    prefs.reading_plan,
                                                )
                                                .on_click({
                                                    let id_rp = peer.id.clone();
                                                    cx.listener(move |this, _, _, cx| {
                                                        let mut np = prefs;
                                                        np.reading_plan = !np.reading_plan;
                                                        this.update_lan_peer_prefs(id_rp.clone(), np, cx);
                                                    })
                                                }),
                                            ),
                                    ))
                                    .child(grp(
                                        "STUDY & VOCABULARY",
                                        div()
                                            .flex()
                                            .flex_wrap()
                                            .gap(px(5.0))
                                            .child(
                                                pref_chip(
                                                    "pp-vc",
                                                    "Vocabulary",
                                                    "Sync known words, lookups, and marked-read books",
                                                    prefs.vocabulary,
                                                )
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    let mut np = prefs;
                                                    np.vocabulary = !np.vocabulary;
                                                    this.update_lan_peer_prefs(id4.clone(), np, cx);
                                                })),
                                            )
                                            .child(
                                                pref_chip(
                                                    "pp-sw",
                                                    "Saved words",
                                                    "Sync your Saved Words notebook & CSV vocabulary entries",
                                                    prefs.saved_words,
                                                )
                                                .on_click({
                                                    let id_sw = peer.id.clone();
                                                    cx.listener(move |this, _, _, cx| {
                                                        let mut np = prefs;
                                                        np.saved_words = !np.saved_words;
                                                        this.update_lan_peer_prefs(id_sw.clone(), np, cx);
                                                    })
                                                }),
                                            )
                                            .when(cfg!(feature = "lastingtales"), |row| {
                                                row.child(
                                                    pref_chip(
                                                        "pp-lt",
                                                        "LastingTales",
                                                        "Sync LastingTales book links, offsets & settings",
                                                        prefs.lastingtales,
                                                    )
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        let mut np = prefs;
                                                        np.lastingtales = !np.lastingtales;
                                                        this.update_lan_peer_prefs(id_lt.clone(), np, cx);
                                                    })),
                                                )
                                            }),
                                    ))
                                    .child(grp(
                                        "READER & SETTINGS",
                                        div()
                                            .flex()
                                            .flex_wrap()
                                            .gap(px(5.0))
                                            .child(
                                                pref_chip("pp-th", "Theme", "Sync reader colour theme & custom themes", prefs.theme && prefs.custom_themes)
                                                    .on_click({
                                                        let id = peer.id.clone();
                                                        cx.listener(move |this, _, _, cx| {
                                                            let mut np = prefs;
                                                            let next = !(np.theme && np.custom_themes);
                                                            np.theme = next;
                                                            np.custom_themes = next;
                                                            this.update_lan_peer_prefs(id.clone(), np, cx);
                                                        })
                                                    }),
                                            )
                                            .child(
                                                pref_chip("pp-ty", "Typography", "Sync font family, size & spacing", prefs.typography && prefs.direction)
                                                    .on_click({
                                                        let id = peer.id.clone();
                                                        cx.listener(move |this, _, _, cx| {
                                                            let mut np = prefs;
                                                            let next = !(np.typography && np.direction);
                                                            np.typography = next;
                                                            np.direction = next;
                                                            this.update_lan_peer_prefs(id.clone(), np, cx);
                                                        })
                                                    }),
                                            )
                                            .child(
                                                pref_chip("pp-rpf", "Reader prefs", "Sync highlights, furigana, VN settings & fonts", prefs.reader_prefs)
                                                    .on_click({
                                                        let id = peer.id.clone();
                                                        cx.listener(move |this, _, _, cx| {
                                                            let mut np = prefs;
                                                            np.reader_prefs = !np.reader_prefs;
                                                            this.update_lan_peer_prefs(id.clone(), np, cx);
                                                        })
                                                    }),
                                            )
                                            .child(
                                                pref_chip("pp-pop", "Popup & Dicts", "Sync popup display, dict order & enabled state", prefs.popup_settings && prefs.dict_order && prefs.dict_enabled)
                                                    .on_click({
                                                        let id = peer.id.clone();
                                                        cx.listener(move |this, _, _, cx| {
                                                            let mut np = prefs;
                                                            let next = !(np.popup_settings && np.dict_order && np.dict_enabled);
                                                            np.popup_settings = next;
                                                            np.dict_order = next;
                                                            np.dict_enabled = next;
                                                            this.update_lan_peer_prefs(id.clone(), np, cx);
                                                        })
                                                    }),
                                            )
                                            .child(
                                                pref_chip("pp-ak", "Anki config", "Sync Anki templates, decks & scan rules", prefs.anki_settings)
                                                    .on_click({
                                                        let id = peer.id.clone();
                                                        cx.listener(move |this, _, _, cx| {
                                                            let mut np = prefs;
                                                            np.anki_settings = !np.anki_settings;
                                                            this.update_lan_peer_prefs(id.clone(), np, cx);
                                                        })
                                                    }),
                                            )
                                            .children([
                                                ("pp-pr1", "Progress goals", "Dated goals and outcomes", 1u8),
                                                ("pp-pr2", "Reading history", "Private reading positions. Requires Sessions", 2u8),
                                                ("pp-pr4", "Word history", "Potentially large. Includes lookups, saved words and encounters. Requires Sessions, Vocabulary and Saved words", 4u8),
                                                ("pp-pr8", "Anki history", "Private Anki word status changes. Requires Vocabulary", 8u8),
                                            ].into_iter().map(|(id,label,hint,bit)|{
                                                let peer_id = peer.id.clone();
                                                pref_chip(id,label,hint,prefs.progress & bit != 0)
                                                    .on_click(cx.listener(move |this,_,_,cx|{
                                                        let mut next = prefs;
                                                        next.progress ^= bit;
                                                        this.update_lan_peer_prefs(peer_id.clone(),next,cx);
                                                    }))
                                            }))
                                            .child(
                                                pref_chip("pp-tr", "Goals & Speeds", "Sync daily goals, history, speeds & tracker", prefs.tracker && prefs.goal_history && prefs.reading_speeds)
                                                    .on_click({
                                                        let id = peer.id.clone();
                                                        cx.listener(move |this, _, _, cx| {
                                                            let mut np = prefs;
                                                            let next = !(np.tracker && np.goal_history && np.reading_speeds);
                                                            np.tracker = next;
                                                            np.goal_history = next;
                                                            np.reading_speeds = next;
                                                            this.update_lan_peer_prefs(id.clone(), np, cx);
                                                        })
                                                    }),
                                            )
                                            .child(
                                                pref_chip("pp-cc", "Columns & Shelf", "Sync custom columns, shelf metadata, catalogues & overrides", prefs.custom_columns && prefs.shelf)
                                                    .on_click({
                                                        let id = peer.id.clone();
                                                        cx.listener(move |this, _, _, cx| {
                                                            let mut np = prefs;
                                                            let next = !(np.custom_columns && np.shelf);
                                                            np.custom_columns = next;
                                                            np.shelf = next;
                                                            np.hidden_recent = next;
                                                            np.analysis_overrides = next;
                                                            np.catalogues = next;
                                                            np.skip_hapax = next;
                                                            this.update_lan_peer_prefs(id.clone(), np, cx);
                                                        })
                                                    }),
                                            )
                                            .child(
                                                pref_chip("pp-sl", "Languages", "Sync studied language selection", prefs.studied_languages)
                                                    .on_click({
                                                        let id = peer.id.clone();
                                                        cx.listener(move |this, _, _, cx| {
                                                            let mut np = prefs;
                                                            np.studied_languages = !np.studied_languages;
                                                            this.update_lan_peer_prefs(id.clone(), np, cx);
                                                        })
                                                    }),
                                            )
                                            .child(
                                                pref_chip("pp-tp", "TTS prefs", "Sync portable Azure voices, speeds & rates (no keys)", prefs.tts_prefs)
                                                    .on_click({
                                                        let id = peer.id.clone();
                                                        cx.listener(move |this, _, _, cx| {
                                                            let mut np = prefs;
                                                            np.tts_prefs = !np.tts_prefs;
                                                            this.update_lan_peer_prefs(id.clone(), np, cx);
                                                        })
                                                    }),
                                            )
                                            .child(
                                                pref_chip("pp-bsr", "Style ratings", "Sync cached AI writing-style difficulty ratings", prefs.book_style_ratings)
                                                    .on_click({
                                                        let id = peer.id.clone();
                                                        cx.listener(move |this, _, _, cx| {
                                                            let mut np = prefs;
                                                            np.book_style_ratings = !np.book_style_ratings;
                                                            this.update_lan_peer_prefs(id.clone(), np, cx);
                                                        })
                                                    }),
                                            )
                                            .child(
                                                pref_chip("pp-udo", "User dict", "Sync custom segmentation word overrides", prefs.user_dict_overrides)
                                                    .on_click({
                                                        let id = peer.id.clone();
                                                        cx.listener(move |this, _, _, cx| {
                                                            let mut np = prefs;
                                                            np.user_dict_overrides = !np.user_dict_overrides;
                                                            this.update_lan_peer_prefs(id.clone(), np, cx);
                                                        })
                                                    }),
                                            )
                                            .child(
                                                pref_chip(
                                                    "pp-xl",
                                                    "Cross-device layout",
                                                    "Optional: share font size, margins & spread across desktop, phone, and e-reader",
                                                    prefs.sync_layout_across_form_factors,
                                                )
                                                .on_click({
                                                    let id_xl = peer.id.clone();
                                                    cx.listener(move |this, _, _, cx| {
                                                        let mut np = prefs;
                                                        np.sync_layout_across_form_factors =
                                                            !np.sync_layout_across_form_factors;
                                                        this.update_lan_peer_prefs(id_xl.clone(), np, cx);
                                                    })
                                                }),
                                            ),
                                    ))
                                    .child(grp(
                                        "OPTIONAL ASSETS & LAYOUT",
                                        div()
                                            .flex()
                                            .flex_wrap()
                                            .gap(px(5.0))
                                            .child(
                                                pref_chip(
                                                    "pp-aa",
                                                    "App theme",
                                                    "Optional (off by default): sync app UI theme, seasonal toggle & mascot schedule",
                                                    prefs.app_appearance,
                                                )
                                                .on_click({
                                                    let id_aa = peer.id.clone();
                                                    cx.listener(move |this, _, _, cx| {
                                                        let mut np = prefs;
                                                        np.app_appearance = !np.app_appearance;
                                                        this.update_lan_peer_prefs(id_aa.clone(), np, cx);
                                                    })
                                                }),
                                            )
                                            .child(
                                                pref_chip(
                                                    "pp-ms",
                                                    "Mascot & sound",
                                                    "Optional: sync mascot preferences and goal celebration sound",
                                                    prefs.mascot_sound,
                                                )
                                                .on_click({
                                                    let id_ms = peer.id.clone();
                                                    cx.listener(move |this, _, _, cx| {
                                                        let mut np = prefs;
                                                        np.mascot_sound = !np.mascot_sound;
                                                        this.update_lan_peer_prefs(id_ms.clone(), np, cx);
                                                    })
                                                }),
                                            )
                                            .child(
                                                pref_chip(
                                                    "pp-cl",
                                                    "Column layout",
                                                    "Optional: sync Library column visibility and order",
                                                    prefs.column_layout,
                                                )
                                                .on_click({
                                                    let id_cl = peer.id.clone();
                                                    cx.listener(move |this, _, _, cx| {
                                                        let mut np = prefs;
                                                        np.column_layout = !np.column_layout;
                                                        this.update_lan_peer_prefs(id_cl.clone(), np, cx);
                                                    })
                                                }),
                                            )
                                            .child(
                                                pref_chip(
                                                    "pp-sc",
                                                    "Shortcuts",
                                                    "Optional: sync custom keyboard shortcuts",
                                                    prefs.shortcuts,
                                                )
                                                .on_click({
                                                    let id_sc = peer.id.clone();
                                                    cx.listener(move |this, _, _, cx| {
                                                        let mut np = prefs;
                                                        np.shortcuts = !np.shortcuts;
                                                        this.update_lan_peer_prefs(id_sc.clone(), np, cx);
                                                    })
                                                }),
                                            )
                                            .child(
                                                pref_chip(
                                                    "pp-ft",
                                                    "Fonts",
                                                    "Optional: sync custom imported reader fonts",
                                                    prefs.custom_fonts,
                                                )
                                                .on_click({
                                                    let id_ft = peer.id.clone();
                                                    cx.listener(move |this, _, _, cx| {
                                                        let mut np = prefs;
                                                        np.custom_fonts = !np.custom_fonts;
                                                        this.update_lan_peer_prefs(id_ft.clone(), np, cx);
                                                    })
                                                }),
                                            )
                                            .child(
                                                pref_chip(
                                                    "pp-vn",
                                                    "VN backgrounds",
                                                    "Optional: sync custom Visual Novel background images",
                                                    prefs.vn_backgrounds,
                                                )
                                                .on_click({
                                                    let id_vn = peer.id.clone();
                                                    cx.listener(move |this, _, _, cx| {
                                                        let mut np = prefs;
                                                        np.vn_backgrounds = !np.vn_backgrounds;
                                                        this.update_lan_peer_prefs(id_vn.clone(), np, cx);
                                                    })
                                                }),
                                            )
                                            .child(
                                                pref_chip(
                                                    "pp-db",
                                                    "Dictionaries",
                                                    "Optional: sync Yomitan dictionary manifest / bundles",
                                                    prefs.dict_bundles,
                                                )
                                                .on_click({
                                                    let id_db = peer.id.clone();
                                                    cx.listener(move |this, _, _, cx| {
                                                        let mut np = prefs;
                                                        np.dict_bundles = !np.dict_bundles;
                                                        this.update_lan_peer_prefs(id_db.clone(), np, cx);
                                                    })
                                                }),
                                            ),
                                    ))
                            }),
                    );
                }
            }

            let ifaces = lan_ipv4_interfaces();
            let active_ip = app.lan_server.as_ref().map(|s| s.ip);
            let iface_picker = (ifaces.len() > 1).then(|| {
                let mut row = div().flex().flex_wrap().items_center().gap(px(5.0)).child(
                    div()
                        .text_size(gpui::rems(11.0 / 16.0))
                        .text_color(th.muted)
                        .child("Interface:"),
                );
                for (ii, (name, ip)) in ifaces.into_iter().enumerate() {
                    let selected = active_ip == Some(ip);
                    row = row.child(
                        div()
                            .id(("lan-iface", ii))
                            .px(px(7.0))
                            .py(px(2.5))
                            .rounded(px(5.5))
                            .bg(if selected {
                                with_alpha(th.mauve, if th.dark { 0.24 } else { 0.14 })
                            } else {
                                th.base
                            })
                            .border_1()
                            .border_color(if selected { th.mauve } else { th.hairline })
                            .cursor(CursorStyle::PointingHand)
                            .text_size(gpui::rems(11.0 / 16.0))
                            .font_weight(if selected {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::NORMAL
                            })
                            .text_color(if selected { th.mauve_ink } else { th.subtext1 })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.select_lan_ip(ip, cx);
                            }))
                            .child(format!("{name} · {ip}")),
                    );
                }
                row
            });

            div()
                .flex()
                .flex_col()
                .gap(px(16.0))
                .child(
                    card(th)
                        .p(px(20.0))
                        .flex()
                        .items_center()
                        .gap(px(24.0))
                        .child(qr_el)
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(8.0))
                                .child(kicker("PAIR WITH 夜读 FOR ANDROID", th.mauve_ink))
                                .child(
                                    div()
                                        .text_size(gpui::rems(1.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(th.text)
                                        .child("Live Local Wi-Fi Sync (TLS 1.3)"),
                                )
                                .child(
                                    div()
                                        .text_size(gpui::rems(12.5 / 16.0))
                                        .line_height(th.sz(19.0))
                                        .text_color(th.subtext1)
                                        .child("Scan the QR code with a phone camera, or type the 3-word pairing code below on e-readers and devices without a camera."),
                                )
                                .when_some(
                                    has_live_qr.then_some(word_code_display).flatten(),
                                    |d, display| {
                                        let copy_text = word_code_copy.clone();
                                        d.child(
                                            div()
                                                .px(px(12.0))
                                                .py(px(9.0))
                                                .rounded(px(9.0))
                                                .bg(th.mantle)
                                                .border_1()
                                                .border_color(with_alpha(
                                                    th.mauve,
                                                    if th.dark { 0.45 } else { 0.35 },
                                                ))
                                                .flex()
                                                .items_center()
                                                .justify_between()
                                                .gap(px(10.0))
                                                .child(
                                                    div()
                                                        .flex()
                                                        .flex_col()
                                                        .gap(px(2.0))
                                                        .child(kicker(
                                                            format!(
                                                                "NO CAMERA? TYPE THIS CODE · {ip_hint}"
                                                            ),
                                                            th.muted,
                                                        ))
                                                        .child(
                                                            div()
                                                                .text_size(gpui::rems(15.5 / 16.0))
                                                                .font_weight(FontWeight::SEMIBOLD)
                                                                .text_color(th.text)
                                                                .child(display),
                                                        ),
                                                )
                                                .child(
                                                    button(
                                                        "lan-copy-words",
                                                        "Copy",
                                                        Some(Icon::Copy),
                                                        ButtonVariant::Secondary,
                                                        false,
                                                        th,
                                                    )
                                                    .h(th.sz(26.0))
                                                    .px(px(9.0))
                                                    .text_size(gpui::rems(11.0 / 16.0))
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        cx.write_to_clipboard(
                                                            gpui::ClipboardItem::new_string(
                                                                copy_text.clone(),
                                                            ),
                                                        );
                                                        this.push_toast(
                                                            "Copied 3-word pairing code",
                                                            cx,
                                                        );
                                                    })),
                                                ),
                                        )
                                    },
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_wrap()
                                        .gap(px(6.0))
                                        .child(pill_badge(status_line, th.green, th.green_ink, th.dark))
                                        .child(pill_badge(
                                            format!("TLS: {}", &fp_str[..fp_str.len().min(12)]),
                                            th.blue,
                                            th.blue_ink,
                                            th.dark,
                                        )),
                                )
                                .when_some(iface_picker, |d, row| d.child(row)),
                        ),
                )
                .child(peers_card)
        }
        SyncTab::Dropbox => {
            let connected = is_dropbox_connected();
            let (_, device_name) = load_dropbox_status();
            let dcfg = app.dropbox_config.clone();
            let dprefs = dcfg.prefs;
            let dbx_chip = |cid: &'static str, lbl: &'static str, desc: &'static str, on: bool| {
                div()
                    .id(cid)
                    .px(px(8.0))
                    .py(px(3.5))
                    .rounded(px(6.0))
                    .bg(if on {
                        with_alpha(th.mauve, if th.dark { 0.22 } else { 0.14 })
                    } else {
                        th.base
                    })
                    .border_1()
                    .border_color(if on { th.mauve } else { th.hairline })
                    .cursor(CursorStyle::PointingHand)
                    .tooltip(tip(desc, th.dark))
                    .text_size(gpui::rems(11.0 / 16.0))
                    .font_weight(if on {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::NORMAL
                    })
                    .text_color(if on { th.mauve_ink } else { th.muted })
                    .child(lbl)
            };
            div().flex().flex_col().gap(px(16.0)).child(
                card(th)
                    .p(px(20.0))
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(kicker("DROPBOX APP FOLDER SYNC", th.muted))
                            .child(pill_badge(
                                if connected { "Connected" } else { "Not connected" },
                                if connected { th.green } else { th.surface2 },
                                if connected { th.green_ink } else { th.muted },
                                th.dark,
                            )),
                    )
                    .child(
                        div()
                            .text_size(gpui::rems(13.0 / 16.0))
                            .line_height(th.sz(20.0))
                            .text_color(th.subtext1)
                            .child({
                                let acct = if dcfg.account_label.trim().is_empty() {
                                    String::new()
                                } else {
                                    format!("Account: {} · ", dcfg.account_label.trim())
                                };
                                let lt_tail = if cfg!(feature = "lastingtales") {
                                    ", settings, and LastingTales links"
                                } else {
                                    ", and settings"
                                };
                                let audio_lbl = if app.store.settings.duchinese.enabled {
                                    "DuChinese & TTS audio"
                                } else {
                                    "chapter & TTS audio"
                                };
                                format!(
                                    "{acct}Device: {device_name}. Syncs your complete library automatically — books, {audio_lbl}, reading positions, sessions, vocabulary, saved notes{lt_tail} — through a private Dropbox App Folder."
                                )
                            }),
                    )
                    .when_some(app.dropbox_status.clone(), |d, st| {
                        d.child(
                            div()
                                .px(px(10.0))
                                .py(px(6.0))
                                .rounded(px(7.0))
                                .bg(th.mantle)
                                .text_size(gpui::rems(12.0 / 16.0))
                                .text_color(th.mauve_ink)
                                .child(st),
                        )
                    })
                    .when(!app.dropbox_warnings.is_empty(), |d| {
                        let warns = app.dropbox_warnings.clone();
                        let mut box_el = div()
                            .px(px(11.0))
                            .py(px(8.0))
                            .rounded(px(8.0))
                            .bg(with_alpha(th.yellow, if th.dark { 0.14 } else { 0.12 }))
                            .border_1()
                            .border_color(with_alpha(th.yellow, if th.dark { 0.45 } else { 0.55 }))
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(kicker(
                                format!("SYNC WARNINGS ({})", warns.len()),
                                th.yellow_ink,
                            ));
                        for w in warns.into_iter().take(4) {
                            box_el = box_el.child(
                                div()
                                    .text_size(gpui::rems(11.5 / 16.0))
                                    .line_height(th.sz(17.0))
                                    .text_color(th.text)
                                    .child(w),
                            );
                        }
                        d.child(box_el)
                    })
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(10.0))
                            .child(
                                button(
                                    "dbx-connect",
                                    if connected { "Reconnect Dropbox" } else { "Connect Dropbox…" },
                                    Some(Icon::ArrowSquareIn),
                                    ButtonVariant::Primary,
                                    false,
                                    th,
                                )
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.connect_dropbox_pkce(cx);
                                })),
                            )
                            .when(connected, |d| {
                                d.child(
                                    button(
                                        "dbx-sync-now",
                                        if app.dropbox_syncing { "Syncing…" } else { "Sync now" },
                                        Some(Icon::ArrowClockwise),
                                        ButtonVariant::Primary,
                                        app.dropbox_syncing,
                                        th,
                                    )
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.sync_dropbox_now(cx);
                                    })),
                                )
                                .child(
                                    button(
                                        "dbx-disconnect",
                                        "Disconnect",
                                        None,
                                        ButtonVariant::Danger,
                                        false,
                                        th,
                                    )
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.disconnect_dropbox_ui(cx);
                                    })),
                                )
                            }),
                    )
                    .when(connected, |d| {
                        d.child(
                            div()
                                .pt(px(8.0))
                                .border_t_1()
                                .border_color(th.hairline)
                                .flex()
                                .flex_col()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .child(kicker("WHAT TO SYNC (ALL ON BY DEFAULT)", th.muted))
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(px(8.0))
                                                .child(
                                                    div()
                                                        .text_size(gpui::rems(12.0 / 16.0))
                                                        .text_color(th.subtext1)
                                                        .child("Auto-sync in background"),
                                                )
                                                .child(
                                                    toggle_switch("dbx-auto", dcfg.auto_sync, th)
                                                        .tooltip(tip(
                                                            "Automatically sync with Dropbox on startup and periodically in the background",
                                                            th.dark,
                                                        ))
                                                        .on_click(cx.listener(move |this, _, _, cx| {
                                                            this.set_dropbox_auto_sync(!dcfg.auto_sync, cx);
                                                        })),
                                                ),
                                        ),
                                )
                                .child({
                                    let grp = |title: &'static str, row: Div| {
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap(px(4.5))
                                            .child(
                                                div()
                                                    .text_size(gpui::rems(9.5 / 16.0))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(th.muted)
                                                    .child(title),
                                            )
                                            .child(row)
                                    };
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(9.0))
                                        .child(grp(
                                            "LIBRARY & READING",
                                            div()
                                                .flex()
                                                .flex_wrap()
                                                .gap(px(6.0))
                                                .child(
                                                    dbx_chip(
                                                        "dbx-p-bk",
                                                        "Books",
                                                        "Automatically upload and download EPUB/TXT book files",
                                                        dprefs.book_files,
                                                    )
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        let mut np = dprefs;
                                                        np.book_files = !np.book_files;
                                                        this.update_dropbox_prefs(np, cx);
                                                    })),
                                                )
                                                .child(
                                                    dbx_chip(
                                                        "dbx-p-au",
                                                        "Audio",
                                                        if app.store.settings.duchinese.enabled {
                                                            "Sync DuChinese native narration, cached TTS audio, and custom .voice files"
                                                        } else {
                                                            "Sync native chapter narration, cached TTS audio, and custom .voice files"
                                                        },
                                                        dprefs.audio,
                                                    )
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        let mut np = dprefs;
                                                        np.audio = !np.audio;
                                                        this.update_dropbox_prefs(np, cx);
                                                    })),
                                                )
                                                .child(
                                                    dbx_chip(
                                                        "dbx-p-pl",
                                                        "Positions",
                                                        "Sync reading positions across devices",
                                                        dprefs.places,
                                                    )
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        let mut np = dprefs;
                                                        np.places = !np.places;
                                                        this.update_dropbox_prefs(np, cx);
                                                    })),
                                                )
                                                .child(
                                                    dbx_chip(
                                                        "dbx-p-ss",
                                                        "Stats",
                                                        "Sync reading & listening sessions, streaks, and daily totals",
                                                        dprefs.sessions,
                                                    )
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        let mut np = dprefs;
                                                        np.sessions = !np.sessions;
                                                        this.update_dropbox_prefs(np, cx);
                                                    })),
                                                )
                                                .child(
                                                    dbx_chip(
                                                        "dbx-p-sv",
                                                        "Saved",
                                                        "Sync bookmarks, highlights, and saved notes",
                                                        dprefs.saved_items,
                                                    )
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        let mut np = dprefs;
                                                        np.saved_items = !np.saved_items;
                                                        this.update_dropbox_prefs(np, cx);
                                                    })),
                                                )
                                                .child(
                                                    dbx_chip(
                                                        "dbx-p-rp",
                                                        "Reading Path",
                                                        "Sync Reading Path settings, exclusions & manual order",
                                                        dprefs.reading_plan,
                                                    )
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        let mut np = dprefs;
                                                        np.reading_plan = !np.reading_plan;
                                                        this.update_dropbox_prefs(np, cx);
                                                    })),
                                                ),
                                        ))
                                        .child(grp(
                                            "STUDY & VOCABULARY",
                                            div()
                                                .flex()
                                                .flex_wrap()
                                                .gap(px(6.0))
                                                .child(
                                                    dbx_chip(
                                                        "dbx-p-vc",
                                                        "Vocabulary",
                                                        "Sync known words, lookups, word lists, and read books",
                                                        dprefs.vocabulary,
                                                    )
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        let mut np = dprefs;
                                                        np.vocabulary = !np.vocabulary;
                                                        this.update_dropbox_prefs(np, cx);
                                                    })),
                                                )
                                                .child(
                                                    dbx_chip(
                                                        "dbx-p-sw",
                                                        "Saved words",
                                                        "Sync your Saved Words notebook & CSV vocabulary entries",
                                                        dprefs.saved_words,
                                                    )
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        let mut np = dprefs;
                                                        np.saved_words = !np.saved_words;
                                                        this.update_dropbox_prefs(np, cx);
                                                    })),
                                                )
                                                .when(cfg!(feature = "lastingtales"), |row| {
                                                    row.child(
                                                        dbx_chip(
                                                            "dbx-p-lt",
                                                            "LastingTales",
                                                            "Sync LastingTales book links, chapter offsets & settings",
                                                            dprefs.lastingtales,
                                                        )
                                                        .on_click(cx.listener(move |this, _, _, cx| {
                                                            let mut np = dprefs;
                                                            np.lastingtales = !np.lastingtales;
                                                            this.update_dropbox_prefs(np, cx);
                                                        })),
                                                    )
                                                }),
                                        ))
                                        .child(grp(
                                            "READER & SETTINGS",
                                            div()
                                                .flex()
                                                .flex_wrap()
                                                .gap(px(6.0))
                                                .child(
                                                    dbx_chip("dbx-p-th", "Theme", "Sync reader colour theme & custom themes", dprefs.theme && dprefs.custom_themes)
                                                        .on_click(cx.listener(move |this, _, _, cx| {
                                                            let mut np = dprefs;
                                                            let next = !(np.theme && np.custom_themes);
                                                            np.theme = next;
                                                            np.custom_themes = next;
                                                            this.update_dropbox_prefs(np, cx);
                                                        })),
                                                )
                                                .child(
                                                    dbx_chip("dbx-p-ty", "Typography", "Sync font family, size & spacing", dprefs.typography && dprefs.direction)
                                                        .on_click(cx.listener(move |this, _, _, cx| {
                                                            let mut np = dprefs;
                                                            let next = !(np.typography && np.direction);
                                                            np.typography = next;
                                                            np.direction = next;
                                                            this.update_dropbox_prefs(np, cx);
                                                        })),
                                                )
                                                .child(
                                                    dbx_chip("dbx-p-rpf", "Reader prefs", "Sync highlights, furigana, VN settings & fonts", dprefs.reader_prefs)
                                                        .on_click(cx.listener(move |this, _, _, cx| {
                                                            let mut np = dprefs;
                                                            np.reader_prefs = !np.reader_prefs;
                                                            this.update_dropbox_prefs(np, cx);
                                                        })),
                                                )
                                                .child(
                                                    dbx_chip("dbx-p-pop", "Popup & Dicts", "Sync popup display, dict order & enabled state", dprefs.popup_settings && dprefs.dict_order && dprefs.dict_enabled)
                                                        .on_click(cx.listener(move |this, _, _, cx| {
                                                            let mut np = dprefs;
                                                            let next = !(np.popup_settings && np.dict_order && np.dict_enabled);
                                                            np.popup_settings = next;
                                                            np.dict_order = next;
                                                            np.dict_enabled = next;
                                                            this.update_dropbox_prefs(np, cx);
                                                        })),
                                                )
                                                .child(
                                                    dbx_chip("dbx-p-ak", "Anki config", "Sync Anki templates, decks & scan rules", dprefs.anki_settings)
                                                        .on_click(cx.listener(move |this, _, _, cx| {
                                                            let mut np = dprefs;
                                                            np.anki_settings = !np.anki_settings;
                                                            this.update_dropbox_prefs(np, cx);
                                                        })),
                                                )
                                                .children([
                                                    ("dbx-p-pr1", "Progress goals", "Dated goals and outcomes", 1u8),
                                                    ("dbx-p-pr2", "Reading history", "Private reading positions. Requires Sessions", 2u8),
                                                    ("dbx-p-pr4", "Word history", "Potentially large. Includes lookups, saved words and encounters. Requires Sessions, Vocabulary and Saved words", 4u8),
                                                    ("dbx-p-pr8", "Anki history", "Private Anki word status changes. Requires Vocabulary", 8u8),
                                                ].into_iter().map(|(id,label,hint,bit)|{

                                                    dbx_chip(id,label,hint,dprefs.progress & bit != 0)
                                                        .on_click(cx.listener(move |this,_,_,cx|{
                                                            let mut next = dprefs;
                                                            next.progress ^= bit;
                                                            this.update_dropbox_prefs(next,cx);
                                                        }))
                                                }))
                                                .child(
                                                    dbx_chip("dbx-p-tr", "Goals & Speeds", "Sync daily goals, history, speeds & tracker", dprefs.tracker && dprefs.goal_history && dprefs.reading_speeds)
                                                        .on_click(cx.listener(move |this, _, _, cx| {
                                                            let mut np = dprefs;
                                                            let next = !(np.tracker && np.goal_history && np.reading_speeds);
                                                            np.tracker = next;
                                                            np.goal_history = next;
                                                            np.reading_speeds = next;
                                                            this.update_dropbox_prefs(np, cx);
                                                        })),
                                                )
                                                .child(
                                                    dbx_chip("dbx-p-cc", "Columns & Shelf", "Sync custom columns, shelf metadata, catalogues & overrides", dprefs.custom_columns && dprefs.shelf)
                                                        .on_click(cx.listener(move |this, _, _, cx| {
                                                            let mut np = dprefs;
                                                            let next = !(np.custom_columns && np.shelf);
                                                            np.custom_columns = next;
                                                            np.shelf = next;
                                                            np.hidden_recent = next;
                                                            np.analysis_overrides = next;
                                                            np.catalogues = next;
                                                            np.skip_hapax = next;
                                                            this.update_dropbox_prefs(np, cx);
                                                        })),
                                                )
                                                .child(
                                                    dbx_chip("dbx-p-sl", "Languages", "Sync studied language selection", dprefs.studied_languages)
                                                        .on_click(cx.listener(move |this, _, _, cx| {
                                                            let mut np = dprefs;
                                                            np.studied_languages = !np.studied_languages;
                                                            this.update_dropbox_prefs(np, cx);
                                                        })),
                                                )
                                                .child(
                                                    dbx_chip("dbx-p-tp", "TTS prefs", "Sync portable Azure voices, speeds & rates (no keys)", dprefs.tts_prefs)
                                                        .on_click(cx.listener(move |this, _, _, cx| {
                                                            let mut np = dprefs;
                                                            np.tts_prefs = !np.tts_prefs;
                                                            this.update_dropbox_prefs(np, cx);
                                                        })),
                                                )
                                                .child(
                                                    dbx_chip("dbx-p-bsr", "Style ratings", "Sync cached AI writing-style difficulty ratings", dprefs.book_style_ratings)
                                                        .on_click(cx.listener(move |this, _, _, cx| {
                                                            let mut np = dprefs;
                                                            np.book_style_ratings = !np.book_style_ratings;
                                                            this.update_dropbox_prefs(np, cx);
                                                        })),
                                                )
                                                .child(
                                                    dbx_chip("dbx-p-udo", "User dict", "Sync custom segmentation word overrides", dprefs.user_dict_overrides)
                                                        .on_click(cx.listener(move |this, _, _, cx| {
                                                            let mut np = dprefs;
                                                            np.user_dict_overrides = !np.user_dict_overrides;
                                                            this.update_dropbox_prefs(np, cx);
                                                        })),
                                                )
                                                .child(
                                                    dbx_chip(
                                                        "dbx-p-xl",
                                                        "Cross-device layout",
                                                        "Optional: share font size, margins & spread across desktop, phone, and e-reader",
                                                        dprefs.sync_layout_across_form_factors,
                                                    )
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        let mut np = dprefs;
                                                        np.sync_layout_across_form_factors =
                                                            !np.sync_layout_across_form_factors;
                                                        this.update_dropbox_prefs(np, cx);
                                                    })),
                                                ),
                                        ))
                                        .child(grp(
                                            "OPTIONAL ASSETS & LAYOUT",
                                            div()
                                                .flex()
                                                .flex_wrap()
                                                .gap(px(6.0))
                                                .child(
                                                    dbx_chip(
                                                        "dbx-p-aa",
                                                        "App theme",
                                                        "Optional (off by default): sync app UI theme, seasonal toggle & mascot schedule",
                                                        dprefs.app_appearance,
                                                    )
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        let mut np = dprefs;
                                                        np.app_appearance = !np.app_appearance;
                                                        this.update_dropbox_prefs(np, cx);
                                                    })),
                                                )
                                                .child(
                                                    dbx_chip(
                                                        "dbx-p-ms",
                                                        "Mascot & sound",
                                                        "Optional: sync mascot preferences and goal celebration sound",
                                                        dprefs.mascot_sound,
                                                    )
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        let mut np = dprefs;
                                                        np.mascot_sound = !np.mascot_sound;
                                                        this.update_dropbox_prefs(np, cx);
                                                    })),
                                                )
                                                .child(
                                                    dbx_chip(
                                                        "dbx-p-cl",
                                                        "Column layout",
                                                        "Optional: sync Library column visibility and order",
                                                        dprefs.column_layout,
                                                    )
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        let mut np = dprefs;
                                                        np.column_layout = !np.column_layout;
                                                        this.update_dropbox_prefs(np, cx);
                                                    })),
                                                )
                                                .child(
                                                    dbx_chip(
                                                        "dbx-p-sc",
                                                        "Shortcuts",
                                                        "Optional: sync custom keyboard shortcuts",
                                                        dprefs.shortcuts,
                                                    )
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        let mut np = dprefs;
                                                        np.shortcuts = !np.shortcuts;
                                                        this.update_dropbox_prefs(np, cx);
                                                    })),
                                                )
                                                .child(
                                                    dbx_chip(
                                                        "dbx-p-ft",
                                                        "Fonts",
                                                        "Optional: sync custom imported reader fonts",
                                                        dprefs.custom_fonts,
                                                    )
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        let mut np = dprefs;
                                                        np.custom_fonts = !np.custom_fonts;
                                                        this.update_dropbox_prefs(np, cx);
                                                    })),
                                                )
                                                .child(
                                                    dbx_chip(
                                                        "dbx-p-vn",
                                                        "VN backgrounds",
                                                        "Optional: sync custom Visual Novel background images",
                                                        dprefs.vn_backgrounds,
                                                    )
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        let mut np = dprefs;
                                                        np.vn_backgrounds = !np.vn_backgrounds;
                                                        this.update_dropbox_prefs(np, cx);
                                                    })),
                                                )
                                                .child(
                                                    dbx_chip(
                                                        "dbx-p-db",
                                                        "Dictionaries",
                                                        "Optional: sync Yomitan dictionary manifest / bundles",
                                                        dprefs.dict_bundles,
                                                    )
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        let mut np = dprefs;
                                                        np.dict_bundles = !np.dict_bundles;
                                                        this.update_dropbox_prefs(np, cx);
                                                    })),
                                                ),
                                        ))
                                }),
                        )
                    }),
            )
            .when(connected, |root| {
                let cloud_ids: std::collections::HashSet<&str> = app
                    .dropbox_cloud_books
                    .iter()
                    .map(|c| c.book_id.as_str())
                    .collect();
                let local_only: Vec<(String, String, String)> = app
                    .store
                    .books
                    .iter()
                    .filter(|b| !cloud_ids.contains(b.id.as_str()) && b.path.is_file())
                    .take(20)
                    .map(|b| (b.id.clone(), b.title.clone(), b.format.clone()))
                    .collect();
                let mut ccard = card(th)
                    .p(px(18.0))
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .child(kicker(
                                format!("CLOUD BOOKS ({})", app.dropbox_cloud_books.len()),
                                th.muted,
                            ))
                            .child(
                                button(
                                    "dbx-cloud-refresh",
                                    if app.dropbox_cloud_loading {
                                        "Loading…"
                                    } else {
                                        "Refresh cloud books"
                                    },
                                    Some(Icon::ArrowClockwise),
                                    ButtonVariant::Secondary,
                                    app.dropbox_cloud_loading,
                                    th,
                                )
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.refresh_dropbox_cloud_books(cx);
                                })),
                            ),
                    );
                if app.dropbox_cloud_books.is_empty() {
                    ccard = ccard.child(
                        div()
                            .text_size(gpui::rems(12.0 / 16.0))
                            .text_color(th.muted)
                            .child("Click “Refresh cloud books” to browse EPUB/TXT files stored in your Dropbox App Folder or manually upload/download individual books."),
                    );
                } else {
                    for (ci, entry) in app.dropbox_cloud_books.iter().take(30).enumerate() {
                        let busy = app.dropbox_cloud_busy_id.as_deref() == Some(entry.book_id.as_str());
                        let mb = entry.size_bytes as f64 / 1_048_576.0;
                        let entry_c = entry.clone();
                        ccard = ccard.child(
                            div()
                                .px(px(10.0))
                                .py(px(7.0))
                                .rounded(px(7.0))
                                .bg(th.mantle)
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
                                        .gap(px(1.0))
                                        .child(
                                            div()
                                                .truncate()
                                                .text_size(gpui::rems(12.5 / 16.0))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(th.text)
                                                .child(entry.title.clone()),
                                        )
                                        .child(
                                            div()
                                                .text_size(gpui::rems(11.0 / 16.0))
                                                .text_color(th.muted)
                                                .child(format!("{} · {:.1} MB", entry.format, mb)),
                                        ),
                                )
                                .child(if entry.local_present {
                                    pill_badge("In library ✓", th.green, th.green_ink, th.dark)
                                        .into_any_element()
                                } else {
                                    button(
                                        gpui::SharedString::from(format!("dbx-dl-book-{ci}")),
                                        if busy { "Downloading…" } else { "Download" },
                                        Some(Icon::Download),
                                        ButtonVariant::Primary,
                                        app.dropbox_cloud_busy_id.is_some(),
                                        th,
                                    )
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.download_dropbox_cloud_book(entry_c.clone(), cx);
                                    }))
                                    .into_any_element()
                                }),
                        );
                    }
                }
                if !app.dropbox_cloud_books.is_empty() && !local_only.is_empty() {
                    ccard = ccard.child(
                        div()
                            .pt(px(6.0))
                            .border_t_1()
                            .border_color(th.hairline)
                            .child(kicker(
                                format!("LOCAL BOOKS NOT YET IN CLOUD ({})", local_only.len()),
                                th.muted,
                            )),
                    );
                    for (ui, (bid, title, fmt)) in local_only.into_iter().enumerate() {
                        let busy = app.dropbox_cloud_busy_id.as_deref() == Some(bid.as_str());
                        let bid_c = bid.clone();
                        ccard = ccard.child(
                            div()
                                .px(px(10.0))
                                .py(px(6.0))
                                .rounded(px(7.0))
                                .bg(th.mantle)
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(10.0))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(gpui::rems(12.0 / 16.0))
                                        .text_color(th.subtext1)
                                        .child(format!("{title} ({fmt})")),
                                )
                                .child(
                                    button(
                                        gpui::SharedString::from(format!("dbx-ul-book-{ui}")),
                                        if busy { "Uploading…" } else { "Upload" },
                                        Some(Icon::Export),
                                        ButtonVariant::Secondary,
                                        app.dropbox_cloud_busy_id.is_some(),
                                        th,
                                    )
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.upload_local_book_to_dropbox(bid_c.clone(), cx);
                                    })),
                                ),
                        );
                    }
                }
                root.child(ccard)
            })
        }
    };

    let body = body.when(!app.sync_conflicts.is_empty(), |root| {
        let mut ccard = card(th)
            .p(px(16.0))
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(kicker(
                format!("POSITION CONFLICTS ({})", app.sync_conflicts.len()),
                th.peach_ink,
            ));
        for (ci, conf) in app.sync_conflicts.iter().enumerate() {
            let bid_d = conf.book_id.clone();
            let bid_r = conf.book_id.clone();
            ccard = ccard.child(
                div()
                    .p(px(10.0))
                    .rounded(px(8.0))
                    .bg(th.mantle)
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
                            .child(
                                div()
                                    .text_size(gpui::rems(12.5 / 16.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(th.text)
                                    .truncate()
                                    .child(conf.title.clone()),
                            )
                            .child(
                                div()
                                    .text_size(gpui::rems(11.0 / 16.0))
                                    .text_color(th.muted)
                                    .child(format!(
                                        "Desktop Ch. {} vs. {} Ch. {}",
                                        conf.local_chapter, conf.source_device, conf.remote_chapter
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(6.0))
                            .child(
                                button(
                                    ("cf-desk", ci),
                                    "Keep desktop",
                                    None,
                                    ButtonVariant::Secondary,
                                    false,
                                    th,
                                )
                                .h(th.sz(24.0))
                                .px(px(8.0))
                                .text_size(gpui::rems(11.0 / 16.0))
                                .on_click({
                                    let dev_d = conf.source_device.clone();
                                    cx.listener(move |this, _, _, cx| {
                                        this.resolve_sync_conflict(
                                            bid_d.clone(),
                                            dev_d.clone(),
                                            false,
                                            cx,
                                        );
                                    })
                                }),
                            )
                            .child(
                                button(
                                    ("cf-rem", ci),
                                    "Use remote",
                                    None,
                                    ButtonVariant::Primary,
                                    false,
                                    th,
                                )
                                .h(th.sz(24.0))
                                .px(px(8.0))
                                .text_size(gpui::rems(11.0 / 16.0))
                                .on_click({
                                    let dev_r = conf.source_device.clone();
                                    cx.listener(move |this, _, _, cx| {
                                        this.resolve_sync_conflict(
                                            bid_r.clone(),
                                            dev_r.clone(),
                                            true,
                                            cx,
                                        );
                                    })
                                }),
                            ),
                    ),
            );
        }
        root.child(ccard)
    });

    modal_frame(
        760.0,
        Some(560.0),
        "Sync & Devices",
        None,
        modal_close_btn(th, cx),
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .px(px(24.0))
                    .py(px(12.0))
                    .border_b_1()
                    .border_color(th.hairline)
                    .bg(th.mantle)
                    .child(
                        segmented_track(th)
                            .child(
                                segmented_item(
                                    "sync-lan",
                                    "Android LAN (QR)",
                                    tab == SyncTab::AndroidLan,
                                    th,
                                )
                                .flex_1()
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.open_sync_modal(SyncTab::AndroidLan, cx);
                                    },
                                )),
                            )
                            .child(
                                segmented_item(
                                    "sync-dbx",
                                    "Dropbox Cloud",
                                    tab == SyncTab::Dropbox,
                                    th,
                                )
                                .flex_1()
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.sync_tab = SyncTab::Dropbox;
                                        cx.notify();
                                    },
                                )),
                            ),
                    ),
            )
            .child(
                div()
                    .id("sync-body-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p(px(24.0))
                    .child(body),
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
    let du_enabled = app.store.settings.duchinese.enabled;
    let tab = if !du_enabled && app.catalogue_tab == CatalogueTab::DuChinese {
        CatalogueTab::Jjwxc
    } else {
        app.catalogue_tab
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
                                        None,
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
                                        None,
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
                                    Some(Icon::ArrowClockwise),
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
                                        None,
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
                                    Icon::CaretUp
                                } else {
                                    Icon::CaretDown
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
                                        d.child(icon(Icon::BookOpen, 14.0, false, th.muted))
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
                                                Some(Icon::SpeakerHigh),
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
                                                Some(Icon::BookOpen),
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
                                                None,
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
                                            None,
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
                                            None,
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
                                Some(Icon::MagnifyingGlass),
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
                let notes_changed = novel.saved_notes.is_some_and(|n| n != app.jj_include_notes);

                let mut ch_list = div()
                    .id("jj-chapter-list")
                    .max_h(px(260.0))
                    .overflow_y_scroll()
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
                                                Icon::Check,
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
                                    d.child(pill_badge("Locked", th.surface2, th.muted, th.dark))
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
                let dl_label = if sel_count == 0 && notes_changed {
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
                                sel_count == 0 && !notes_changed,
                                th,
                            )
                            .when(
                                sel_count > 0 || notes_changed,
                                |b| {
                                    b.on_click(cx.listener(|this, _, _, cx| {
                                        this.download_jjwxc_selected(cx);
                                    }))
                                },
                            ),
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
                                            Some(Icon::ListChecks),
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
                                            Some(Icon::BookOpen),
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
                                    Some(Icon::ArrowClockwise),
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
            use hanstat_reading_core::catalogues::slow_chinese as sc;
            let query = app.slow_search.read(cx).value.trim().to_lowercase();
            let search = app.slow_search.update(cx, |inp, cx| {
                inp.render_with_theme(th, window, cx).into_any_element()
            });
            let mut links = div().flex().gap(px(8.0));
            for (id, label, url) in [
                ("sc-site", "Archive ↗", sc::SITE),
                ("sc-about", "About ↗", sc::ABOUT),
                ("sc-license", "CC BY-NC-ND 4.0 ↗", sc::LICENSE),
            ] {
                links = links.child(
                    button(id, label, None, ButtonVariant::Secondary, false, th)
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
                                                None,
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
                                            Some(Icon::Download),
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
                                "Publisher ↗",
                                None,
                                ButtonVariant::Secondary,
                                false,
                                th,
                            )
                            .on_click(cx.listener(|_, _, _, cx| {
                                cx.open_url(hanstat_reading_core::catalogues::duru::PUBLISHER)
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
                                    d.child(icon(Icon::Check, 11.0, true, th.on_accent))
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
                                        Some(if in_lib {
                                            Icon::BookOpen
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
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            if in_lib {
                                                this.active_modal = None;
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
                            .child(
                                segmented_item("ct-jj", "JJWXC", tab == CatalogueTab::Jjwxc, th)
                                    .flex_1()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.catalogue_tab = CatalogueTab::Jjwxc;
                                        if !this.jj_session_checked {
                                            this.check_jjwxc_session_status(cx);
                                        }
                                        cx.notify();
                                    })),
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
                            .child(
                                segmented_item("ct-kr", "두루책방", tab == CatalogueTab::Duru, th)
                                    .flex_1()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.catalogue_tab = CatalogueTab::Duru;
                                        cx.notify();
                                    })),
                            ),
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
                    .w(px(300.0))
                    .flex_none()
                    .h_full()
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
                            .child(
                                div()
                                    .text_size(gpui::rems(11.0 / 16.0))
                                    .text_color(preview_rth.accent())
                                    .child("Aa"),
                            ),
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
                            .items_center()
                            .justify_between()
                            .child(div().when(is_editing, |d| {
                                let id_del = edit_id.clone().unwrap_or_default();
                                d.child(
                                    button(
                                        "ct-del",
                                        "Delete theme",
                                        None,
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
                                            Some(Icon::Check),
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
                                None,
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
                            for (pi, &preset) in crate::tts_engine::VOICE_DESIGN_PRESETS
                                .iter()
                                .enumerate()
                            {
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
                                        button("vd-replay", "Replay", Some(Icon::Play), ButtonVariant::Secondary, false, th)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.audition_designed_voice_sample(cx);
                                            })),
                                    )
                                    .child(
                                        button("vd-save", "Save Voice", Some(Icon::Check), ButtonVariant::Primary, false, th)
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

fn modal_close_btn(th: &YeduTheme, cx: &mut Context<YeduApp>) -> gpui::AnyElement {
    icon_button("extra-modal-close", Icon::X, false, None, th)
        .on_click(cx.listener(|this, _, win, cx| {
            this.close_active_modal(Some(win), cx);
        }))
        .into_any_element()
}

/// Paint a crisp QR code matrix onto a GPUI `canvas` inside a light quiet-zone card.
fn render_qr_canvas(payload: &str, size_px: f32, th: &YeduTheme) -> Div {
    thread_local! {
        static QR_CACHE: std::cell::RefCell<Option<(String, Option<std::sync::Arc<QrCode>>)>> =
            const { std::cell::RefCell::new(None) };
    }
    let qr: Option<std::sync::Arc<QrCode>> = QR_CACHE.with(|c| {
        if let Some((k, v)) = c.borrow().as_ref()
            && k == payload
        {
            return v.clone();
        }
        let built = QrCode::encode_text(payload, QrCodeEcc::Medium)
            .ok()
            .map(std::sync::Arc::new);
        *c.borrow_mut() = Some((payload.to_owned(), built.clone()));
        built
    });
    let dark_fg: gpui::Hsla = gpui::rgba(0x11111bff).into();
    let light_bg: gpui::Hsla = gpui::rgba(0xffffffff).into();

    div()
        .flex_none()
        .w(px(size_px))
        .h(px(size_px))
        .p(px(14.0))
        .rounded(px(12.0))
        .bg(light_bg)
        .border_1()
        .border_color(with_alpha(th.mauve, 0.40))
        .child(
            canvas(
                move |_, _, _| (),
                move |bounds: Bounds<Pixels>, _, window, _| {
                    let Some(code) = &qr else {
                        return;
                    };
                    let n = code.size();
                    if n <= 0 {
                        return;
                    }
                    let side = f32::from(bounds.size.width).min(f32::from(bounds.size.height));
                    let cell = side / (n as f32);
                    let ox =
                        f32::from(bounds.origin.x) + ((f32::from(bounds.size.width) - side) * 0.5);
                    let oy =
                        f32::from(bounds.origin.y) + ((f32::from(bounds.size.height) - side) * 0.5);
                    for y in 0..n {
                        let y0 = (oy + y as f32 * cell).floor();
                        let y1 = (oy + (y + 1) as f32 * cell).ceil();
                        for x in 0..n {
                            if code.get_module(x, y) {
                                let x0 = (ox + x as f32 * cell).floor();
                                let x1 = (ox + (x + 1) as f32 * cell).ceil();
                                window.paint_quad(fill(
                                    Bounds::new(
                                        point(px(x0), px(y0)),
                                        size(px((x1 - x0).max(1.0)), px((y1 - y0).max(1.0))),
                                    ),
                                    dark_fg,
                                ));
                            }
                        }
                    }
                },
            )
            .size_full(),
        )
}

fn load_dropbox_status() -> (bool, String) {
    let p = hanstat::models::app_dir()
        .join("dropbox")
        .join("config.json");
    let Ok(raw) = std::fs::read_to_string(p) else {
        return (false, "Desktop".to_owned());
    };
    let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) else {
        return (false, "Desktop".to_owned());
    };
    let connected = val
        .get("connected")
        .and_then(|b| b.as_bool())
        .unwrap_or(false);
    let name = val
        .get("device_name")
        .and_then(|s| s.as_str())
        .unwrap_or("Desktop")
        .to_owned();
    (connected, name)
}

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

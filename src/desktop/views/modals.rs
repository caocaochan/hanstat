//! Complete Split-Pane Modals: all 12 Settings pages (100% feature parity,
//! redesigned cleanly in Catppuccin GPUI) + Daily Goal Editor (Minutes +
//! Characters + Listening), plus routing to the 9-page Vocabulary Manager
//! (`vocab_modal.rs`) and extra modals (`extra_modals.rs`).

use super::anki_picker::{AnkiSchema, Choice};
use crate::app::{
    AboutTab, ActiveModal, AnkiSettingsTab, DictSettingsTab, ReaderLayoutMode, SettingsPage,
    SyncTab, YeduApp,
};
use crate::components::{
    ButtonVariant, button, card, divider_h, icon_button, kicker, modal_frame, pill_badge,
    segmented_item, segmented_track, text_input, tip, toggle_switch,
};
use crate::dict_popup::LookupModifier;
use crate::icons::{Icon, icon};
use crate::mascot;
use crate::motion;
use crate::reader_state::{FuriganaMode, WordHighlightMode};
use crate::store::fmt_int;
use crate::sync_backend::is_dropbox_connected;
use crate::theme::{READER_THEMES, ReaderThemeGpui, YeduTheme, with_alpha};
use crate::tts_engine::{
    AZURE_REGIONS, LOCAL_SPEAKERS, TtsSource, VoiceLangSlot, audio_cache_bytes, clear_audio_cache,
};
use gpui::{
    AnimationExt, Context, CursorStyle, Div, FontWeight, ObjectFit, Stateful, Window, div, img,
    prelude::*, px, rgb,
};
use hanstat::plan::{DuChineseOut, Mode as PlanMode, Objective as PlanObjective};
use hanstat::reading_stats as rs;
use hanstat::settings::{MascotDesign, Theme as SavedTheme};
use hanstat_reading_core::lang::Lang;

pub fn render_modal_overlay(
    app: &mut YeduApp,
    window: &Window,
    cx: &mut Context<YeduApp>,
) -> Option<Stateful<Div>> {
    let modal = app.active_modal?;
    let th = app.theme();
    let reduce = app.reduce_motion;

    let dialog = match modal {
        ActiveModal::Settings => render_settings_modal(app, &th, window, cx),
        ActiveModal::Vocabulary => {
            crate::views::vocab_modal::render_vocab_modal(app, &th, window, cx)
        }
        ActiveModal::GoalEditor => render_goal_modal(app, &th, cx),
        ActiveModal::BookReport => crate::views::extra_modals::render_report_modal(app, &th, cx),
        ActiveModal::AudiobookExport => {
            crate::views::extra_modals::render_audiobook_export_modal(app, &th, cx)
        }
        ActiveModal::QuoteCard => {
            crate::views::extra_modals::render_quote_modal(app, &th, window, cx)
        }
        ActiveModal::Sync => crate::views::extra_modals::render_sync_modal(app, &th, cx),
        ActiveModal::Catalogues => {
            crate::views::extra_modals::render_catalogues_modal(app, &th, window, cx)
        }
        ActiveModal::WhatsNew => crate::views::extra_modals::render_whats_new_modal(app, &th, cx),
        ActiveModal::CustomThemeEditor => {
            crate::views::extra_modals::render_custom_theme_modal(app, &th, window, cx)
        }
        ActiveModal::VoiceDesigner => {
            crate::views::extra_modals::render_voice_designer_modal(app, &th, window, cx)
        }
        ActiveModal::ReadingDates => render_reading_dates(app, &th, window, cx),
        ActiveModal::EditSeries => render_edit_series(app, &th, window, cx),
        ActiveModal::ComicEpub => {
            let content = div()
                .p(px(20.0))
                .text_color(th.subtext1)
                .child("Its pages are pictures. As a comic, 夜读 can read the text in them.");
            let footer = div()
                .flex()
                .justify_end()
                .gap(px(8.0))
                .child(
                    button(
                        "comic-epub-book",
                        "Add as book",
                        None,
                        ButtonVariant::Secondary,
                        false,
                        &th,
                    )
                    .on_click(cx.listener(|app, _, _, cx| app.resolve_comic_epub(false, cx))),
                )
                .child(
                    button(
                        "comic-epub-comic",
                        "Open as comic",
                        None,
                        ButtonVariant::Primary,
                        false,
                        &th,
                    )
                    .on_click(cx.listener(|app, _, _, cx| app.resolve_comic_epub(true, cx))),
                );
            let close = icon_button("comic-epub-close", Icon::X, false, None, &th).on_click(
                cx.listener(|app, _, window, cx| app.close_active_modal(Some(window), cx)),
            );
            modal_frame(
                460.0,
                None,
                "This EPUB is a comic",
                None,
                close.into_any_element(),
                content.into_any_element(),
                Some(footer.into_any_element()),
                &th,
            )
        }
        ActiveModal::ComicDetails => crate::views::comics::render_details(app, &th, window, cx)?,
        ActiveModal::RemoveComics => crate::views::comics::render_removing(app, &th, cx)?,
        ActiveModal::DuplicateBook => {
            let pending = app.duplicate_book.as_ref()?;
            let content = div().p(px(20.0)).text_color(th.subtext1).child(format!(
                "“{}” is already in your Library. Replace the existing edition to carry over your place, reading stats, saved items, read mark and custom fields.", pending.title));
            let footer = div()
                .flex()
                .justify_end()
                .gap(px(8.0))
                .child(
                    button(
                        "dup-skip",
                        "Skip",
                        None,
                        ButtonVariant::Secondary,
                        false,
                        &th,
                    )
                    .on_click(
                        cx.listener(|app, _, window, cx| app.close_active_modal(Some(window), cx)),
                    ),
                )
                .child(
                    button(
                        "dup-both",
                        "Keep both",
                        None,
                        ButtonVariant::Secondary,
                        false,
                        &th,
                    )
                    .on_click(cx.listener(|app, _, _, cx| app.resolve_duplicate(false, cx))),
                )
                .child(
                    button(
                        "dup-replace",
                        "Replace",
                        None,
                        ButtonVariant::Danger,
                        false,
                        &th,
                    )
                    .on_click(cx.listener(|app, _, _, cx| app.resolve_duplicate(true, cx))),
                );
            let close = icon_button("dup-close", Icon::X, false, None, &th).on_click(
                cx.listener(|app, _, window, cx| app.close_active_modal(Some(window), cx)),
            );
            modal_frame(
                460.0,
                None,
                "Book already in Library",
                None,
                close.into_any_element(),
                content.into_any_element(),
                Some(footer.into_any_element()),
                &th,
            )
        }
        ActiveModal::ResetBookConfirm => render_reset_book_confirm_modal(app, &th, cx),
        ActiveModal::DeleteBooksConfirm => app.render_delete_books_confirm_dialog(cx),
        ActiveModal::SetupWizard => crate::views::wizard::render_wizard_modal(app, &th, cx),
        ActiveModal::SessionSummary => {
            crate::views::session_summary::render_session_summary_modal(app, &th, cx)
        }
        ActiveModal::AnkiCardPreview => render_anki_card_preview_modal(app, &th, window, cx),
        ActiveModal::BookAudioDashboard => render_book_audio_dashboard_modal(app, &th, cx),
        ActiveModal::BookAnalysisOptions => render_book_analysis_options_modal(app, &th, cx),
        #[cfg(feature = "lastingtales")]
        ActiveModal::LastingTales => {
            crate::lastingtales::render_lastingtales_modal(app, &th, window, cx)
        }
    };

    let block_scrim_dismiss = matches!(modal, ActiveModal::SetupWizard)
        && (matches!(app.wizard.mode, crate::views::wizard::WizardMode::FirstRun)
            || app.wizard.downloads_started);

    Some(
        div()
            .id("modal-scrim")
            .occlude()
            .absolute()
            .inset_0()
            .bg(th.scrim)
            .flex()
            .items_center()
            .justify_center()
            .p(px(24.0))
            .on_scroll_wheel(|_, _, cx| {
                cx.stop_propagation();
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                if !block_scrim_dismiss {
                    this.close_active_modal(Some(window), cx);
                }
            }))
            .child(
                dialog
                    .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .with_animation(
                        ("modal-enter", app.modal_epoch),
                        motion::editorial(reduce),
                        move |el, t| {
                            let dy = if reduce { 0.0 } else { (1.0 - t) * 12.0 };
                            el.opacity(t).mt(px(dy))
                        },
                    ),
            ),
    )
}

pub(crate) fn parse_reading_dates(
    start: &str,
    end: &str,
    today: i32,
) -> Result<(Option<i32>, i32), String> {
    let parse = |s: &str| {
        let d = s
            .trim()
            .parse::<jiff::civil::Date>()
            .map_err(|_| "Enter a valid date in YYYY-MM-DD format.")?;
        let day = rs::days_from_civil(d.year() as i64, d.month() as i64, d.day() as i64) as i32;
        if d.year() < 1900 || day > today || rs::date(day) != s.trim() {
            return Err("Use YYYY-MM-DD between 1900-01-01 and the current reading day.");
        }
        Ok(day)
    };
    let end = parse(end)?;
    let start = (!start.trim().is_empty())
        .then(|| parse(start))
        .transpose()?;
    if start.is_some_and(|d| d > end) {
        return Err("The start date must be on or before the finish date.".into());
    }
    Ok((start, end))
}

fn render_reading_dates(
    app: &YeduApp,
    th: &YeduTheme,
    window: &Window,
    cx: &mut Context<YeduApp>,
) -> Div {
    let Some(form) = &app.reading_dates else {
        return div();
    };
    let heading = if form.editing {
        "Edit reading dates"
    } else {
        "Mark as read"
    };
    let body = div()
        .p(px(20.0))
        .flex()
        .flex_col()
        .gap(px(14.0))
        .text_color(th.text)
        .child(div().font_weight(FontWeight::MEDIUM).truncate().child(form.title.clone()))
        .child(
            div()
                .flex()
                .gap(px(12.0))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(div().text_size(th.sz(12.0)).text_color(th.subtext1).child("Started (optional)"))
                        .child(text_input(&form.start, th, window, cx)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(div().text_size(th.sz(12.0)).text_color(th.subtext1).child("Finished"))
                        .child(text_input(&form.end, th, window, cx)),
                ),
        )
        .child(
            div()
                .text_size(th.sz(12.0))
                .line_height(th.sz(18.0))
                .text_color(th.muted)
                .child("Use YYYY-MM-DD. Untracked characters are spread across these dates. Leave Started blank to count them on the finish date."),
        )
        .when_some(form.error.clone(), |d, e| {
            d.child(div().text_size(th.sz(12.0)).text_color(th.red_ink).child(e))
        });

    let footer = div()
        .flex()
        .flex_wrap()
        .gap(px(8.0))
        .justify_end()
        .when(form.editing, |d| {
            d.child(
                button(
                    "dates-unmark",
                    "Unmark read",
                    None,
                    ButtonVariant::Danger,
                    false,
                    th,
                )
                .on_click(cx.listener(|this, _, _, cx| this.save_reading_dates(true, cx))),
            )
        })
        .child(
            button(
                "dates-cancel",
                "Cancel",
                None,
                ButtonVariant::Secondary,
                false,
                th,
            )
            .on_click(cx.listener(|this, _, window, cx| {
                this.close_active_modal(Some(window), cx);
            })),
        )
        .child(
            button(
                "dates-save",
                if form.editing { "Save" } else { "Mark read" },
                None,
                ButtonVariant::Primary,
                false,
                th,
            )
            .on_click(cx.listener(|this, _, _, cx| this.save_reading_dates(false, cx))),
        );

    let close_btn = icon_button("dates-close-x", Icon::X, false, None, th)
        .on_click(cx.listener(|this, _, window, cx| {
            this.close_active_modal(Some(window), cx);
        }))
        .into_any_element();

    modal_frame(
        460.0,
        None,
        heading,
        None,
        close_btn,
        body.into_any_element(),
        Some(footer.into_any_element()),
        th,
    )
}

fn render_edit_series(
    app: &YeduApp,
    th: &YeduTheme,
    window: &Window,
    cx: &mut Context<YeduApp>,
) -> Div {
    let Some(form) = &app.book_series_edit else {
        return div();
    };
    let body = div()
        .p(px(20.0))
        .flex()
        .flex_col()
        .gap(px(14.0))
        .text_color(th.text)
        .child(div().font_weight(FontWeight::MEDIUM).truncate().child(form.title.clone()))
        .child(
            div()
                .flex()
                .gap(px(12.0))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(div().text_size(th.sz(12.0)).text_color(th.subtext1).child("Series name"))
                        .child(text_input(&form.series, th, window, cx)),
                )
                .child(
                    div()
                        .w(px(110.0))
                        .flex_none()
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(div().text_size(th.sz(12.0)).text_color(th.subtext1).child("Volume #"))
                        .child(text_input(&form.volume, th, window, cx)),
                ),
        )
        .child(
            div()
                .text_size(th.sz(12.0))
                .line_height(th.sz(18.0))
                .text_color(th.muted)
                .child("Manual series overrides sync across Desktop and Android and are honored by the Series column and Reading Path."),
        )
        .when_some(form.error.clone(), |d, e| {
            d.child(div().text_size(th.sz(12.0)).text_color(th.red_ink).child(e))
        });

    let footer = div()
        .flex()
        .flex_wrap()
        .gap(px(8.0))
        .justify_end()
        .when(form.has_existing, |d| {
            d.child(
                button(
                    "series-clear",
                    "Clear series",
                    None,
                    ButtonVariant::Danger,
                    false,
                    th,
                )
                .on_click(cx.listener(|this, _, _, cx| this.save_book_series(true, cx))),
            )
        })
        .child(
            button(
                "series-cancel",
                "Cancel",
                None,
                ButtonVariant::Secondary,
                false,
                th,
            )
            .on_click(cx.listener(|this, _, window, cx| {
                this.close_active_modal(Some(window), cx);
            })),
        )
        .child(
            button(
                "series-save",
                "Save",
                None,
                ButtonVariant::Primary,
                false,
                th,
            )
            .on_click(cx.listener(|this, _, _, cx| this.save_book_series(false, cx))),
        );

    let close_btn = icon_button("series-close-x", Icon::X, false, None, th)
        .on_click(cx.listener(|this, _, window, cx| {
            this.close_active_modal(Some(window), cx);
        }))
        .into_any_element();

    modal_frame(
        460.0,
        None,
        "Edit book series",
        None,
        close_btn,
        body.into_any_element(),
        Some(footer.into_any_element()),
        th,
    )
}

#[test]
fn validate_reading_dates() {
    let today = rs::days_from_civil(2024, 3, 1) as i32;
    assert_eq!(
        parse_reading_dates("2024-02-29", "2024-03-01", today),
        Ok((Some(today - 1), today))
    );
    assert_eq!(
        parse_reading_dates("", "2024-03-01", today),
        Ok((None, today))
    );
    assert!(parse_reading_dates("2023-02-29", "2024-03-01", today).is_err());
    assert!(parse_reading_dates("2024-03-01", "2024-02-29", today).is_err());
    assert!(parse_reading_dates("", "2024-03-02", today).is_err());
}

fn render_reset_book_confirm_modal(
    app: &YeduApp,
    th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> Div {
    let Some(info) = app.reset_book_confirm.clone() else {
        return div();
    };
    let has_stats =
        info.read_secs >= 1.0 || info.read_chars > 0 || info.listen_secs >= 1.0 || info.finished;
    let heading = if info.from_stats_delete {
        "Delete reading stats?"
    } else {
        "Reset reading data"
    };
    let confirm_label = if info.from_stats_delete {
        "Delete"
    } else {
        "Reset"
    };
    let body = if has_stats {
        let mut bits = Vec::new();
        if info.read_secs >= 1.0 {
            bits.push(crate::store::fmt_duration(info.read_secs));
        }
        if info.read_chars > 0 {
            bits.push(format!("{} chars", fmt_int(info.read_chars)));
        }
        if info.listen_secs >= 1.0 {
            bits.push(format!(
                "{} listening",
                crate::store::fmt_duration(info.listen_secs)
            ));
        }
        let stats_note = if bits.is_empty() {
            "all recorded reading stats".to_owned()
        } else {
            bits.join(" · ")
        };
        if info.in_library {
            if info.from_stats_delete {
                format!(
                    "Delete all reading stats for “{}”? This removes {stats_note} and resets your saved page to the start. This can’t be undone.",
                    info.title
                )
            } else {
                format!(
                    "Reset all reading data for “{}”? This removes {stats_note} and resets your saved page to the start. This can’t be undone.",
                    info.title
                )
            }
        } else {
            format!(
                "Delete all reading stats for “{}”? This removes {stats_note} from your reading history. This can’t be undone.",
                info.title
            )
        }
    } else if info.in_library {
        format!(
            "Reset reading progress for “{}”? Your saved page will be reset to the start and it will be taken off Recently read.",
            info.title
        )
    } else {
        format!(
            "Delete reading history for “{}”? This can’t be undone.",
            info.title
        )
    };
    let body = if app.store.known.read_book(&info.id).is_some() {
        format!(
            "{body} The read mark stays. Unmark the book separately to remove its backfilled characters."
        )
    } else {
        body
    };
    let sync_note = match (info.in_library, app.is_sync_active()) {
        (true, true) => {
            if info.from_stats_delete {
                "The book stays in your Library. This will also remove its reading stats on synced devices."
            } else {
                "The book stays in your Library. This will also reset it on synced devices."
            }
        }
        (true, false) => "The book stays in your Library.",
        (false, true) => "This will also remove its reading stats on synced devices.",
        (false, false) => "This permanently removes the reader sessions.",
    };

    let content = div()
        .p(px(20.0))
        .flex()
        .flex_col()
        .gap(px(12.0))
        .child(
            div()
                .text_size(th.sz(13.0))
                .line_height(th.sz(20.0))
                .text_color(th.subtext1)
                .child(body),
        )
        .child(
            div()
                .text_size(th.sz(12.0))
                .text_color(th.muted)
                .child(sync_note),
        );

    let footer = div()
        .flex()
        .justify_end()
        .gap(px(8.0))
        .child(
            button(
                "reset-bk-cancel",
                "Cancel",
                None,
                ButtonVariant::Secondary,
                false,
                th,
            )
            .on_click(cx.listener(|this, _, window, cx| {
                this.close_active_modal(Some(window), cx);
            })),
        )
        .child(
            button(
                "reset-bk-confirm",
                confirm_label,
                None,
                ButtonVariant::Danger,
                false,
                th,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.confirm_reset_book(cx);
            })),
        );

    let close_btn = icon_button("reset-bk-x", Icon::X, false, None, th)
        .on_click(cx.listener(|this, _, window, cx| {
            this.close_active_modal(Some(window), cx);
        }))
        .into_any_element();

    modal_frame(
        440.0,
        None,
        heading,
        None,
        close_btn,
        content.into_any_element(),
        Some(footer.into_any_element()),
        th,
    )
}

fn setting_row(
    title: impl Into<gpui::SharedString>,
    desc: impl Into<gpui::SharedString>,
    control: impl IntoElement,
    th: &YeduTheme,
) -> Div {
    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(th.sz(14.0))
        .px(px(16.0))
        .py(px(12.0))
        .border_b_1()
        .border_color(with_alpha(th.hairline, 0.55))
        .child(
            div()
                .flex_1()
                .min_w(th.sz(180.0))
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(
                    div()
                        .text_size(th.sz(13.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(th.text)
                        .child(title.into()),
                )
                .child(
                    div()
                        .w_full()
                        .text_size(th.sz(12.0))
                        .text_color(th.muted)
                        .child(desc.into()),
                ),
        )
        .child(div().flex_none().max_w_full().child(control))
}

/// Stacked setting row for multi-option pill/swatch grids that wrap across
/// multiple lines. Placing a `flex_wrap()` container in a full-width column
/// below the label prevents Taffy from shrinking it to min-content width and
/// overflowing into subsequent rows.
fn setting_block(
    title: impl Into<gpui::SharedString>,
    desc: impl Into<gpui::SharedString>,
    control: impl IntoElement,
    th: &YeduTheme,
) -> Div {
    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .px(px(16.0))
        .py(px(12.0))
        .border_b_1()
        .border_color(with_alpha(th.hairline, 0.55))
        .child(
            div()
                .w_full()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(
                    div()
                        .text_size(th.sz(13.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(th.text)
                        .child(title.into()),
                )
                .child(
                    div()
                        .w_full()
                        .text_size(th.sz(12.0))
                        .text_color(th.muted)
                        .child(desc.into()),
                ),
        )
        .child(div().w_full().min_w_0().child(control))
}

fn fmt_mb(bytes: u64) -> String {
    if bytes >= 1_000_000_000 {
        format!("{:.2} GB", bytes as f64 / 1_000_000_000.0)
    } else if bytes >= 1_000_000 {
        format!("{:.1} MB", bytes as f64 / 1_000_000.0)
    } else if bytes >= 1_000 {
        format!("{:.0} KB", bytes as f64 / 1_000.0)
    } else {
        format!("{bytes} B")
    }
}

fn fmt_hhmm(mins: u16) -> String {
    let h = (mins / 60) % 24;
    let m = mins % 60;
    format!("{h:02}:{m:02}")
}

const SETTINGS_PAGES: &[(Option<&str>, SettingsPage, &str, Icon)] = &[
    (
        Some("INTERFACE"),
        SettingsPage::Appearance,
        "Appearance",
        Icon::Palette,
    ),
    (None, SettingsPage::Shortcuts, "Shortcuts", Icon::Star),
    (
        Some("READING & STUDY"),
        SettingsPage::Reading,
        "Reading",
        Icon::BookOpen,
    ),
    (None, SettingsPage::Reader, "Reader", Icon::Columns),
    (
        None,
        SettingsPage::Dictionary,
        "Dictionary",
        Icon::MagnifyingGlass,
    ),
    (None, SettingsPage::Audio, "Read aloud", Icon::Play),
    (None, SettingsPage::Analysis, "Analysis", Icon::Lightbulb),
    (None, SettingsPage::Path, "Reading path", Icon::ListChecks),
    (None, SettingsPage::Comics, "Comics", Icon::Comic),
    (
        Some("INTEGRATIONS"),
        SettingsPage::Anki,
        "Anki",
        Icon::Cards,
    ),
    #[cfg(feature = "lastingtales")]
    (
        None,
        SettingsPage::LastingTales,
        "LastingTales",
        Icon::BookBookmark,
    ),
    (
        Some("APP"),
        SettingsPage::Storage,
        "Storage & models",
        Icon::FloppyDisk,
    ),
    (None, SettingsPage::System, "System", Icon::Gear),
    (None, SettingsPage::About, "About & updates", Icon::Info),
];

#[cfg(all(test, not(feature = "lastingtales")))]
pub fn settings_page_labels() -> Vec<&'static str> {
    SETTINGS_PAGES
        .iter()
        .map(|&(_, _, label, _)| label)
        .collect()
}

fn render_settings_modal(
    app: &YeduApp,
    th: &YeduTheme,
    window: &Window,
    cx: &mut Context<YeduApp>,
) -> Div {
    let pages = SETTINGS_PAGES;

    let page_title = pages
        .iter()
        .find(|&&(_, p, _, _)| p == app.settings_page)
        .map(|&(_, _, label, _)| label)
        .unwrap_or("Settings");

    let mut rail = div()
        .id("settings-rail-scroll")
        .w(th.sz(220.0))
        .flex_none()
        .h_full()
        .overflow_y_scroll()
        .bg(th.mantle)
        .border_r_1()
        .border_color(th.hairline)
        .p(px(12.0))
        .flex()
        .flex_col()
        .gap(px(2.0));

    for (idx, &(group, page, label, ic)) in pages.iter().enumerate() {
        if let Some(group_lbl) = group {
            rail = rail.child(
                div()
                    .px(px(10.0))
                    .pt(if idx == 0 { px(2.0) } else { px(12.0) })
                    .pb(px(4.0))
                    .child(kicker(group_lbl, th.muted)),
            );
        }
        let active = app.settings_page == page;
        let bg = if active {
            with_alpha(th.mauve, if th.dark { 0.18 } else { 0.13 })
        } else {
            with_alpha(th.mantle, 0.0)
        };
        let fg = if active { th.mauve_ink } else { th.subtext1 };
        let hover = th.hover_fill;
        rail = rail.child(
            div()
                .id(("set-nav", page as usize))
                .flex()
                .items_center()
                .overflow_hidden()
                .gap(th.sz(9.0))
                .h(th.sz(31.0))
                .px(th.sz(10.0))
                .rounded(px(8.0))
                .bg(bg)
                .cursor(CursorStyle::PointingHand)
                .hover(move |s| if !active { s.bg(hover) } else { s })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.select_settings_page(page, cx);
                    this.reset_stats_armed = false;
                    this.chinese_ui_font_dropdown_open = false;
                    this.settings_dict_theme_open = false;
                    this.settings_dict_lang_open = None;
                    this.settings_tts_lang_open = false;
                    this.settings_scroll
                        .set_offset(gpui::point(px(0.0), px(0.0)));
                    this.sync_numeric_inputs(cx);
                    cx.notify();
                }))
                .child({
                    #[cfg(feature = "lastingtales")]
                    let is_lt = page == SettingsPage::LastingTales;
                    #[cfg(not(feature = "lastingtales"))]
                    let is_lt = false;
                    if page == SettingsPage::Anki {
                        crate::icons::anki_icon(14.5, fg)
                    } else if is_lt {
                        #[cfg(feature = "lastingtales")]
                        {
                            crate::lastingtales::lt_icon(14.5, fg)
                        }
                        #[cfg(not(feature = "lastingtales"))]
                        {
                            icon(ic, 14.5, active, fg)
                        }
                    } else {
                        icon(ic, 14.5, active, fg)
                    }
                })
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(th.sz(13.0))
                        .font_weight(if active {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::MEDIUM
                        })
                        .text_color(fg)
                        .child(label),
                ),
        );
    }

    let content: Div = match app.settings_page {
        SettingsPage::Appearance => render_settings_appearance(app, th, window, cx),
        SettingsPage::Reading => render_settings_reading(app, th, window, cx),
        SettingsPage::Reader => render_settings_reader(app, th, cx),
        SettingsPage::Dictionary => render_settings_dictionary(app, th, window, cx),
        SettingsPage::Anki => render_settings_anki(app, th, window, cx),
        SettingsPage::Audio => render_settings_audio(app, th, window, cx),
        SettingsPage::Analysis => render_settings_analysis(app, th, cx),
        SettingsPage::Path => render_settings_path(app, th, window, cx),
        SettingsPage::Comics => render_settings_comics(app, th, cx),
        SettingsPage::Shortcuts => render_settings_shortcuts(app, th, cx),
        #[cfg(feature = "lastingtales")]
        SettingsPage::LastingTales => {
            crate::lastingtales::render_settings_lastingtales(app, th, cx)
        }
        SettingsPage::Storage => render_settings_storage(app, th, cx),
        SettingsPage::System => render_settings_system(app, th, cx),
        SettingsPage::About => render_settings_about(app, th, cx),
    };

    crate::components::modal_frame_with_rail(
        940.0,
        660.0,
        rail.into_any_element(),
        page_title,
        None,
        icon_button("settings-close-x", Icon::X, false, None, th)
            .on_click(cx.listener(|this, _, window, cx| {
                this.close_active_modal(Some(window), cx);
            }))
            .into_any_element(),
        div()
            .id(("settings-content-scroll", app.settings_page as usize))
            .track_scroll(&app.settings_scroll)
            .flex_1()
            .w_full()
            .min_w_0()
            .min_h_0()
            .overflow_y_scroll()
            .p(px(22.0))
            .child(content.w_full().min_w_0())
            .into_any_element(),
        th,
    )
    .when_some(app.anki_picker.as_ref(), |d, picker| {
        d.child(picker.render(app, th, window, cx))
    })
}

/// Where the chosen app icon shows (`crate::app_icon` has the details).
const APP_ICON_WHERE: &str = if cfg!(windows) {
    "Shown on the window, taskbar and Alt+Tab. Pinned shortcuts and Explorer keep the default."
} else if cfg!(target_os = "macos") {
    "Shown in the Dock while 夜读 is open. Finder keeps the default."
} else {
    "Shown in the app grid, dock and window list. Some desktops update it only after you sign in again."
};

/// The toolbar menu, Settings and first run all save a single theme choice.
pub(crate) fn appearance_picker(
    app: &YeduApp,
    th: &YeduTheme,
    menu: bool,
    cx: &mut Context<YeduApp>,
) -> Div {
    let mut list = div().w_full().flex();
    list = if menu {
        list.flex_col()
    } else {
        list.flex_wrap()
    };
    for (i, choice) in SavedTheme::ALL.into_iter().enumerate() {
        if menu && matches!(choice, SavedTheme::Light | SavedTheme::YeduSystem) {
            list = list.child(div().py(th.sz(4.)).child(divider_h(th)));
        }
        let active = choice == app.store.settings.theme;
        let light = YeduTheme::for_app(choice, false);
        let dark = YeduTheme::for_app(choice, true);
        let dots = div().flex().gap(th.sz(3.)).children(
            [light.base, dark.mauve, dark.teal]
                .into_iter()
                .map(|color| {
                    div()
                        .size(th.sz(11.))
                        .rounded_full()
                        .bg(color)
                        .border_1()
                        .border_color(with_alpha(th.text, 0.18))
                }),
        );
        let hover = th.hover_fill;
        let row = div()
            .id(("app-theme", i))
            .w_full()
            .min_h(th.sz(32.))
            .flex()
            .items_center()
            .gap(th.sz(9.))
            .px(th.sz(8.))
            .rounded(px(7.))
            .cursor(CursorStyle::PointingHand)
            .text_size(th.sz(12.5))
            .text_color(th.text)
            .when(active, |row| {
                row.bg(th.active_fill).text_color(th.mauve_ink)
            })
            .hover(move |el| el.bg(hover))
            .child(dots)
            .child(div().flex_1().child(choice.title()))
            .when(active, |row| {
                row.child(icon(Icon::Check, 14., false, th.mauve_ink))
            })
            .on_click(cx.listener(move |this, _, _, cx| this.set_theme_mode(choice, cx)));
        let cell = if menu {
            div().w_full()
        } else {
            div().w(th.sz(240.)).max_w_full()
        };
        list = list.child(cell.flex_none().p(px(2.)).child(row));
    }
    list
}

fn render_settings_appearance(
    app: &YeduApp,
    th: &YeduTheme,
    window: &Window,
    cx: &mut Context<YeduApp>,
) -> Div {
    let selected_design = app.store.settings.mascot_design;
    let active_mascot_lang = app
        .mascot_picker_lang
        .unwrap_or_else(|| selected_design.lang());
    let night_preview = mascot::is_night_now(&app.store.settings);

    let mut mascot_lang_track = segmented_track(th).flex_wrap();
    let (studied_m, other_m) = app.store.settings.partition_languages(&[]);
    let mascot_lang_order: Vec<Lang> = studied_m.into_iter().chain(other_m).collect();
    for lang in mascot_lang_order {
        let spec = lang.spec();
        mascot_lang_track = mascot_lang_track.child(
            segmented_item(
                ("mascot-lang", lang.index()),
                spec.native,
                active_mascot_lang == lang,
                th,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.mascot_picker_lang = Some(lang);
                cx.notify();
            })),
        );
    }

    let mut mascot_chips = div().flex().flex_wrap().gap(px(10.0));
    for &d in MascotDesign::for_lang(active_mascot_lang) {
        let active = selected_design == d;
        let preview = mascot::preview_image(d, night_preview);
        let bg = if active {
            with_alpha(th.mauve, if th.dark { 0.20 } else { 0.14 })
        } else {
            th.mantle
        };
        let border = if active { th.mauve } else { th.hairline };
        let hover_bg = th.hover_fill;
        mascot_chips = mascot_chips.child(
            div()
                .id(("mascot-design", d.number() as usize))
                .w(th.sz(104.0))
                .py(px(10.0))
                .px(px(8.0))
                .rounded(px(10.0))
                .bg(bg)
                .border_1()
                .border_color(border)
                .cursor(CursorStyle::PointingHand)
                .hover(move |s| if !active { s.bg(hover_bg) } else { s })
                .flex()
                .flex_col()
                .items_center()
                .gap(px(6.0))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.store.settings.mascot_design = d;
                    this.mascot_picker_lang = Some(d.lang());
                    let _ = this.store.settings.save();
                    cx.notify();
                }))
                .when_some(preview, |card_el, rimg| {
                    card_el.child(
                        img(rimg)
                            .w(px(70.0))
                            .h(px(78.0))
                            .object_fit(ObjectFit::Contain),
                    )
                })
                .child(
                    div()
                        .text_size(th.sz(11.5))
                        .font_weight(if active {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::MEDIUM
                        })
                        .text_color(if active { th.mauve_ink } else { th.subtext1 })
                        .child(d.name()),
                ),
        );
    }

    let mut app_icon_chips = div().flex().flex_wrap().gap(px(10.0));
    for (i, icon) in hanstat::settings::AppIcon::ALL.into_iter().enumerate() {
        let active = app.store.settings.app_icon == icon;
        let hover_bg = th.hover_fill;
        app_icon_chips = app_icon_chips.child(
            div()
                .id(("app-icon", i))
                .w(th.sz(96.0))
                .py(px(10.0))
                .px(px(6.0))
                .rounded(px(10.0))
                .bg(if active {
                    with_alpha(th.mauve, if th.dark { 0.20 } else { 0.14 })
                } else {
                    th.mantle
                })
                .border_1()
                .border_color(if active { th.mauve } else { th.hairline })
                .cursor(CursorStyle::PointingHand)
                .hover(move |s| if !active { s.bg(hover_bg) } else { s })
                .flex()
                .flex_col()
                .items_center()
                .gap(px(6.0))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.set_app_icon(icon, window, cx);
                }))
                .when_some(crate::app_icon::preview_image(icon), |el, tile| {
                    el.child(
                        img(tile)
                            .w(th.sz(56.0))
                            .h(th.sz(56.0))
                            .object_fit(ObjectFit::Contain),
                    )
                })
                .child(
                    div()
                        .text_size(th.sz(11.5))
                        .font_weight(if active {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::MEDIUM
                        })
                        .text_color(if active { th.mauve_ink } else { th.subtext1 })
                        .child(icon.label()),
                ),
        );
    }

    let mut emblem_chips = div().flex().flex_wrap().gap(px(10.0));
    for (i, style) in hanstat::settings::EmblemStyle::ALL.into_iter().enumerate() {
        let active = app.store.settings.emblem_style == style;
        let hover_bg = th.hover_fill;
        let mut row = div().flex().gap(px(6.0));
        for name in ["books-1", "hours-2", "authors-3"] {
            if let Some(art) = crate::emblems::emblem(style, name, 56.0) {
                row = row.child(img(art).w(th.sz(52.0)).h(th.sz(52.0)))
            }
        }
        emblem_chips = emblem_chips.child(
            div()
                .id(("emblem-style", i))
                .py(px(10.0))
                .px(px(12.0))
                .rounded(px(10.0))
                .bg(if active {
                    with_alpha(th.mauve, if th.dark { 0.20 } else { 0.14 })
                } else {
                    th.mantle
                })
                .border_1()
                .border_color(if active { th.mauve } else { th.hairline })
                .cursor(CursorStyle::PointingHand)
                .hover(move |s| if !active { s.bg(hover_bg) } else { s })
                .flex()
                .flex_col()
                .items_center()
                .gap(px(6.0))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.store.settings.emblem_style = style;
                    let _ = this.store.settings.save();
                    cx.notify();
                }))
                .child(row)
                .child(
                    div()
                        .text_size(th.sz(11.5))
                        .font_weight(if active {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::MEDIUM
                        })
                        .text_color(if active { th.mauve_ink } else { th.subtext1 })
                        .child(style.label()),
                ),
        );
    }

    let cur_scale = app.store.settings.text_scale();
    let cur_pct = (cur_scale * 100.0).round() as i32;
    let night_start = app.store.settings.night_start();
    let night_end = app.store.settings.night_end();

    div()
        .flex()
        .flex_col()
        .gap(px(16.0))
        .child(
            card(th)
                .flex()
                .flex_col()
                .child(setting_block(
                    "App theme",
                    "System follows your device using Yedu Day and Night or Catppuccin Latte and Mocha.",
                    appearance_picker(app, th, false, cx),
                    th,
                ))
                .child(setting_row(
                    "Interface scale (75%–150%)",
                    "Scale menus, controls, and interface text across the desktop window",
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            button("scale-dec", "−", None, ButtonVariant::Secondary, false, th)
                                .h(th.sz(26.0))
                                .px(px(9.0))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.store.settings.ui_text =
                                        (this.store.settings.text_scale() - 0.05).clamp(0.75, 1.50);
                                    let _ = this.store.settings.save();
                                    cx.notify();
                                })),
                        )
                        .child(
                            div()
                                .min_w(th.sz(48.0))
                                .flex()
                                .justify_center()
                                .text_size(th.sz(12.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(th.text)
                                .child(format!("{cur_pct}%")),
                        )
                        .child(
                            button("scale-inc", "+", None, ButtonVariant::Secondary, false, th)
                                .h(th.sz(26.0))
                                .px(px(9.0))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.store.settings.ui_text =
                                        (this.store.settings.text_scale() + 0.05).clamp(0.75, 1.50);
                                    let _ = this.store.settings.save();
                                    cx.notify();
                                })),
                        )
                        .when((cur_scale - 1.0).abs() > 0.01, |row| {
                            row.child(
                                button("scale-rst", "Reset", None, ButtonVariant::Ghost, false, th)
                                    .h(th.sz(26.0))
                                    .px(px(8.0))
                                    .text_size(th.sz(11.5))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.store.settings.ui_text = 1.0;
                                        let _ = this.store.settings.save();
                                        cx.notify();
                                    })),
                            )
                        }),
                    th,
                ))
                .child({
                    let chosen_zh = app
                        .store
                        .settings
                        .chinese_ui_font
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty());
                    let shown_label = chosen_zh
                        .map(|name| {
                            app.reader_fonts
                                .iter()
                                .find(|f| f.chinese && f.name.eq_ignore_ascii_case(name))
                                .map(|f| f.label())
                                .unwrap_or_else(|| name.to_owned())
                        })
                        .unwrap_or_else(|| "Default".to_owned());
                    let is_open = app.chinese_ui_font_dropdown_open;
                    let item_hover = th.hover_fill;
                    let item_active_bg = with_alpha(th.blue, 0.16);
                    let trigger = div()
                        .id("set-zh-ui-font-btn")
                        .w(th.sz(240.0))
                        .h(th.sz(30.0))
                        .px(px(10.0))
                        .rounded(px(7.0))
                        .bg(th.surface0)
                        .border_1()
                        .border_color(if is_open { th.blue } else { th.hairline })
                        .cursor(CursorStyle::PointingHand)
                        .hover(move |s| s.bg(item_hover))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(6.0))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.chinese_ui_font_dropdown_open =
                                !this.chinese_ui_font_dropdown_open;
                            cx.notify();
                        }))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(th.sz(12.5))
                                .text_color(th.text)
                                .child(shown_label),
                        )
                        .child(icon(
                            if is_open {
                                Icon::CaretUp
                            } else {
                                Icon::CaretDown
                            },
                            11.5,
                            false,
                            th.muted,
                        ));

                    let mut section = div().flex().flex_col().child(setting_row(
                        "Chinese UI font",
                        "Font used for Chinese book titles and chapter lists (other UI keeps its current font)",
                        trigger,
                        th,
                    ));

                    if is_open {
                        let zh_fonts: Vec<_> =
                            app.reader_fonts.iter().filter(|f| f.chinese).collect();
                        let is_default_sel = chosen_zh.is_none();
                        let mut menu = div()
                            .id("set-zh-ui-font-menu")
                            .mt(px(4.0))
                            .mb(px(8.0))
                            .max_h(px(220.0))
                            .overflow_y_scroll()
                            .p(px(4.0))
                            .rounded(px(8.0))
                            .bg(th.surface0)
                            .border_1()
                            .border_color(th.hairline)
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
                            .child(
                                div()
                                    .id("set-zh-ui-font-opt-default")
                                    .px(px(8.0))
                                    .py(px(6.0))
                                    .rounded(px(6.0))
                                    .bg(if is_default_sel {
                                        item_active_bg
                                    } else {
                                        with_alpha(th.surface0, 0.0)
                                    })
                                    .cursor(CursorStyle::PointingHand)
                                    .hover(move |s| s.bg(item_hover))
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(6.0))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.set_chinese_ui_font(None, cx);
                                    }))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .text_size(th.sz(12.5))
                                            .font_weight(if is_default_sel {
                                                FontWeight::SEMIBOLD
                                            } else {
                                                FontWeight::NORMAL
                                            })
                                            .text_color(if is_default_sel {
                                                th.blue_ink
                                            } else {
                                                th.subtext1
                                            })
                                            .child("Default"),
                                    )
                                    .when(is_default_sel, |d| {
                                        d.child(icon(Icon::Check, 11.5, false, th.blue_ink))
                                    }),
                            );

                        for (fi, fam) in zh_fonts.iter().enumerate() {
                            let fam_name = fam.name.clone();
                            let fam_label = fam.label();
                            let selected =
                                chosen_zh.is_some_and(|e| e.eq_ignore_ascii_case(&fam_name));
                            menu = menu.child(
                                div()
                                    .id(("set-zh-ui-font-opt", fi))
                                    .px(px(8.0))
                                    .py(px(6.0))
                                    .rounded(px(6.0))
                                    .bg(if selected {
                                        item_active_bg
                                    } else {
                                        with_alpha(th.surface0, 0.0)
                                    })
                                    .cursor(CursorStyle::PointingHand)
                                    .hover(move |s| s.bg(item_hover))
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(6.0))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.set_chinese_ui_font(Some(fam_name.clone()), cx);
                                    }))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .text_size(th.sz(12.5))
                                            .font_weight(if selected {
                                                FontWeight::SEMIBOLD
                                            } else {
                                                FontWeight::NORMAL
                                            })
                                            .text_color(if selected { th.blue_ink } else { th.text })
                                            .child(fam_label),
                                    )
                                    .when(selected, |d| {
                                        d.child(icon(Icon::Check, 11.5, false, th.blue_ink))
                                    }),
                            );
                        }

                        if !app.reader_fonts_scanned {
                            menu = menu.child(
                                div()
                                    .px(px(8.0))
                                    .py(px(4.0))
                                    .text_size(th.sz(11.0))
                                    .text_color(th.muted)
                                    .child("Scanning installed Chinese fonts…"),
                            );
                        }

                        section = section.child(menu);
                    }
                    section
                })
                .child(setting_row(
                    "Reduced motion",
                    "Replace slide & spring transitions with calm instant crossfades",
                    toggle_switch("set-reduce-motion", app.reduce_motion, th).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.reduce_motion = !this.reduce_motion;
                            this.store.settings.reduce_motion = this.reduce_motion;
                            let _ = this.store.settings.save();
                            cx.notify();
                        }),
                    ),
                    th,
                ))
                .child(setting_row(
                    "Seasonal effects",
                    "Snow on Home and a Santa hat for the mascot throughout December",
                    toggle_switch("set-seasonal-effects", app.store.settings.seasonal_effects, th)
                        .on_click(cx.listener(|this, _, _, cx| {
                            let settings = &mut this.store.settings;
                            settings.seasonal_effects = !settings.seasonal_effects;
                            let _ = settings.save();
                            cx.notify();
                        })),
                    th,
                ))
                .child(setting_row(
                    "Floating mascot",
                    "Show the animated pixel companion in the lower-right corner",
                    toggle_switch("set-mascot", app.store.settings.mascot, th).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.store.settings.mascot = !this.store.settings.mascot;
                            let _ = this.store.settings.save();
                            cx.notify();
                        }),
                    ),
                    th,
                ))
                .when(app.store.settings.mascot, |c| {
                    c.child(setting_row(
                    "Keep mascot visible in Reader",
                    "Show the mascot while reading instead of only on goal cheers",
                    toggle_switch(
                        "set-mascot-reader",
                        app.store.settings.mascot_in_reader,
                        th,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.store.settings.mascot_in_reader =
                            !this.store.settings.mascot_in_reader;
                        let _ = this.store.settings.save();
                        crate::sync_backend::touch_sync_settings(&["mascot_sound"]);
                        cx.notify();
                    })),
                    th,
                ))
                .child({
                    let cur_scale = app.store.settings.mascot_scale_clamped();
                    let min_s = hanstat::settings::MASCOT_SCALE_MIN;
                    let max_s = hanstat::settings::MASCOT_SCALE_MAX;
                    let track_w = 144.0_f32;
                    let steps = (max_s - min_s) as f32;
                    let frac = (cur_scale - min_s) as f32 / steps;
                    let fill_w = frac * track_w;

                    let mut stops = div()
                        .relative()
                        .w(px(track_w))
                        .h(th.sz(24.0))
                        .flex()
                        .items_center()
                        .child(
                            div()
                                .absolute()
                                .left_0()
                                .right_0()
                                .top(th.sz(10.0))
                                .h(px(4.0))
                                .rounded_full()
                                .bg(th.surface1),
                        )
                        .child(
                            div()
                                .absolute()
                                .left_0()
                                .top(th.sz(10.0))
                                .w(px(fill_w))
                                .h(px(4.0))
                                .rounded_full()
                                .bg(th.mauve),
                        );

                    for step in min_s..=max_s {
                        let s_frac = (step - min_s) as f32 / steps;
                        let cx_pos = s_frac * track_w;
                        let active = step == cur_scale;
                        let reached = step <= cur_scale;
                        stops = stops.child(
                            div()
                                .id(("mascot-scale-stop", step as usize))
                                .absolute()
                                .left(px((cx_pos - 14.0).clamp(-4.0, track_w - 24.0)))
                                .top_0()
                                .w(px(28.0))
                                .h(th.sz(24.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor(CursorStyle::PointingHand)
                                .tooltip(tip(format!("{step}× pixel-crisp ({}×{} px)", 70 * step as u32, 78 * step as u32), th.dark))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.store.settings.mascot_scale = step;
                                    let _ = this.store.settings.save();
                                    crate::sync_backend::touch_sync_settings(&["app_appearance", "mascot_sound"]);
                                    cx.notify();
                                }))
                                .child(if active {
                                    div()
                                        .w(px(14.0))
                                        .h(px(14.0))
                                        .rounded_full()
                                        .bg(th.mauve)
                                        .border_2()
                                        .border_color(th.base)
                                        .shadow(th.card_shadow())
                                } else {
                                    div()
                                        .w(px(6.0))
                                        .h(px(6.0))
                                        .rounded_full()
                                        .bg(if reached { th.mauve } else { th.surface2 })
                                }),
                        );
                    }

                    setting_row(
                        "Mascot size",
                        "Integer pixel-art scaling (no smooth blur) from 1× to 5×",
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                button(
                                    "mascot-scale-down",
                                    "−",
                                    None,
                                    ButtonVariant::Secondary,
                                    cur_scale <= min_s,
                                    th,
                                )
                                .w(th.sz(26.0))
                                .h(th.sz(26.0))
                                .px(px(0.0))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    let cur = this.store.settings.mascot_scale_clamped();
                                    if cur > min_s {
                                        this.store.settings.mascot_scale = cur - 1;
                                        let _ = this.store.settings.save();
                                        crate::sync_backend::touch_sync_settings(&["app_appearance", "mascot_sound"]);
                                        cx.notify();
                                    }
                                })),
                            )
                            .child(stops)
                            .child(
                                button(
                                    "mascot-scale-up",
                                    "+",
                                    None,
                                    ButtonVariant::Secondary,
                                    cur_scale >= max_s,
                                    th,
                                )
                                .w(th.sz(26.0))
                                .h(th.sz(26.0))
                                .px(px(0.0))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    let cur = this.store.settings.mascot_scale_clamped();
                                    if cur < max_s {
                                        this.store.settings.mascot_scale = cur + 1;
                                        let _ = this.store.settings.save();
                                        crate::sync_backend::touch_sync_settings(&["app_appearance", "mascot_sound"]);
                                        cx.notify();
                                    }
                                })),
                            )
                            .child(
                                div()
                                    .w(th.sz(34.0))
                                    .text_right()
                                    .text_size(th.sz(12.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(th.mauve_ink)
                                    .child(format!("{cur_scale}×")),
                            ),
                        th,
                    )
                })
                .child(setting_row(
                    "Auto-shuffle mascot design",
                    format!(
                        "Rotate through all {} mascot designs automatically on launch or periodically",
                        MascotDesign::ALL.len()
                    ),
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .when(app.store.settings.mascot_shuffle, |row| {
                            const SHUFFLE_22: [u16; 22] = [
                                0, 5, 10, 15, 30, 45, 60, 120, 180, 240, 360, 480, 720, 1440,
                                2880, 4320, 5760, 7200, 8640, 10080, 20160, 40320,
                            ];
                            let every = app.store.settings.mascot_shuffle_every;
                            let cur_idx = SHUFFLE_22
                                .iter()
                                .enumerate()
                                .min_by_key(|&(_, &m)| m.abs_diff(every))
                                .map(|(i, _)| i)
                                .unwrap_or(0);
                            let label = hanstat_reading_core::mascot::shuffle_label(every as u32);
                            row.child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(4.0))
                                    .child(
                                        button("msh-dec", "−", None, ButtonVariant::Secondary, cur_idx == 0, th)
                                            .h(th.sz(26.0))
                                            .px(px(7.0))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                let next = SHUFFLE_22[cur_idx.saturating_sub(1)];
                                                this.store.settings.mascot_shuffle_every = next;
                                                let _ = this.store.settings.save();
                                                crate::sync_backend::touch_sync_settings(&["mascot_sound"]);
                                                cx.notify();
                                            })),
                                    )
                                    .child(
                                        div()
                                            .px(px(6.0))
                                            .text_size(th.sz(11.5))
                                            .text_color(th.text)
                                            .child(format!("{label} ({}/22)", cur_idx + 1)),
                                    )
                                    .child(
                                        button("msh-inc", "+", None, ButtonVariant::Secondary, cur_idx + 1 >= SHUFFLE_22.len(), th)
                                            .h(th.sz(26.0))
                                            .px(px(7.0))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                let next = SHUFFLE_22[(cur_idx + 1).min(SHUFFLE_22.len() - 1)];
                                                this.store.settings.mascot_shuffle_every = next;
                                                let _ = this.store.settings.save();
                                                crate::sync_backend::touch_sync_settings(&["mascot_sound"]);
                                                cx.notify();
                                            })),
                                    ),
                            )
                        })
                        .child(
                            toggle_switch(
                                "set-mascot-shuffle",
                                app.store.settings.mascot_shuffle,
                                th,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.store.settings.mascot_shuffle =
                                    !this.store.settings.mascot_shuffle;
                                let _ = this.store.settings.save();
                                crate::sync_backend::touch_sync_settings(&["mascot_sound"]);
                                cx.notify();
                            })),
                        ),
                    th,
                ))
                .child(setting_row(
                    "Mascot night hours (囊萤夜读)",
                    if night_start == night_end {
                        "Equal dusk & dawn = always night fireflies"
                    } else {
                        "Exact-minute dusk and dawn schedule for night firefly sprite sheet"
                    },
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(2.0))
                                .child(
                                    button("dusk-m15", "−15m", None, ButtonVariant::Secondary, false, th)
                                        .h(th.sz(24.0))
                                        .px(px(5.0))
                                        .text_size(th.sz(10.5))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.store.settings.mascot_night =
                                                (this.store.settings.night_start() + 24 * 60 - 15) % (24 * 60);
                                            let _ = this.store.settings.save();
                                            crate::sync_backend::touch_sync_settings(&["mascot_sound"]);
                                            cx.notify();
                                        })),
                                )
                                .child(
                                    button("dusk-m1", "−1", None, ButtonVariant::Secondary, false, th)
                                        .h(th.sz(24.0))
                                        .px(px(5.0))
                                        .text_size(th.sz(10.5))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.store.settings.mascot_night =
                                                (this.store.settings.night_start() + 24 * 60 - 1) % (24 * 60);
                                            let _ = this.store.settings.save();
                                            crate::sync_backend::touch_sync_settings(&["mascot_sound"]);
                                            cx.notify();
                                        })),
                                )
                                .child(
                                    div()
                                        .px(px(4.0))
                                        .text_size(th.sz(11.5))
                                        .text_color(th.text)
                                        .child(format!("Dusk {}", fmt_hhmm(night_start))),
                                )
                                .child(
                                    button("dusk-p1", "+1", None, ButtonVariant::Secondary, false, th)
                                        .h(th.sz(24.0))
                                        .px(px(5.0))
                                        .text_size(th.sz(10.5))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.store.settings.mascot_night =
                                                (this.store.settings.night_start() + 1) % (24 * 60);
                                            let _ = this.store.settings.save();
                                            crate::sync_backend::touch_sync_settings(&["mascot_sound"]);
                                            cx.notify();
                                        })),
                                )
                                .child(
                                    button("dusk-p15", "+15m", None, ButtonVariant::Secondary, false, th)
                                        .h(th.sz(24.0))
                                        .px(px(5.0))
                                        .text_size(th.sz(10.5))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.store.settings.mascot_night =
                                                (this.store.settings.night_start() + 15) % (24 * 60);
                                            let _ = this.store.settings.save();
                                            crate::sync_backend::touch_sync_settings(&["mascot_sound"]);
                                            cx.notify();
                                        })),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(2.0))
                                .child(
                                    button("dawn-m15", "−15m", None, ButtonVariant::Secondary, false, th)
                                        .h(th.sz(24.0))
                                        .px(px(5.0))
                                        .text_size(th.sz(10.5))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.store.settings.mascot_night_end =
                                                (this.store.settings.night_end() + 24 * 60 - 15) % (24 * 60);
                                            let _ = this.store.settings.save();
                                            crate::sync_backend::touch_sync_settings(&["mascot_sound"]);
                                            cx.notify();
                                        })),
                                )
                                .child(
                                    button("dawn-m1", "−1", None, ButtonVariant::Secondary, false, th)
                                        .h(th.sz(24.0))
                                        .px(px(5.0))
                                        .text_size(th.sz(10.5))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.store.settings.mascot_night_end =
                                                (this.store.settings.night_end() + 24 * 60 - 1) % (24 * 60);
                                            let _ = this.store.settings.save();
                                            crate::sync_backend::touch_sync_settings(&["mascot_sound"]);
                                            cx.notify();
                                        })),
                                )
                                .child(
                                    div()
                                        .px(px(4.0))
                                        .text_size(th.sz(11.5))
                                        .text_color(th.text)
                                        .child(format!("Dawn {}", fmt_hhmm(night_end))),
                                )
                                .child(
                                    button("dawn-p1", "+1", None, ButtonVariant::Secondary, false, th)
                                        .h(th.sz(24.0))
                                        .px(px(5.0))
                                        .text_size(th.sz(10.5))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.store.settings.mascot_night_end =
                                                (this.store.settings.night_end() + 1) % (24 * 60);
                                            let _ = this.store.settings.save();
                                            crate::sync_backend::touch_sync_settings(&["mascot_sound"]);
                                            cx.notify();
                                        })),
                                )
                                .child(
                                    button("dawn-p15", "+15m", None, ButtonVariant::Secondary, false, th)
                                        .h(th.sz(24.0))
                                        .px(px(5.0))
                                        .text_size(th.sz(10.5))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.store.settings.mascot_night_end =
                                                (this.store.settings.night_end() + 15) % (24 * 60);
                                            let _ = this.store.settings.save();
                                            crate::sync_backend::touch_sync_settings(&["mascot_sound"]);
                                            cx.notify();
                                        })),
                                ),
                        ),
                    th,
                ))
                .child({
                    let d = app.store.settings.mascot_design;
                    let d_num = d.number();
                    let greeting = hanstat_reading_core::mascot::line_text(d_num, 16);
                    let cheer = hanstat_reading_core::mascot::goal_met_text(d_num);
                    let is_night_now = crate::mascot::is_night_now(&app.store.settings);
                    div()
                        .px(px(16.0))
                        .py(px(12.0))
                        .border_t_1()
                        .border_color(th.hairline)
                        .bg(th.mantle)
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(12.0))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(12.0))
                                .when_some(crate::mascot::preview_image(d, is_night_now), |r, img| {
                                    r.child(
                                        gpui::img(img)
                                            .w(px(50.0))
                                            .h(px(56.0))
                                            .object_fit(gpui::ObjectFit::Contain),
                                    )
                                })
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(3.0))
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(px(6.0))
                                                .child(
                                                    div()
                                                        .text_size(th.sz(13.0))
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .text_color(th.text)
                                                        .child(hanstat_reading_core::mascot::design_name(d_num)),
                                                )
                                                .child(pill_badge(
                                                    if is_night_now { "Night" } else { "Day" },
                                                    if is_night_now { th.blue } else { th.yellow },
                                                    if is_night_now { th.blue_ink } else { th.yellow_ink },
                                                    th.dark,
                                                )),
                                        )
                                        .child(
                                            div()
                                                .text_size(th.sz(11.5))
                                                .text_color(th.subtext1)
                                                .child(format!("“{greeting}”")),
                                        )
                                        .child(
                                            div()
                                                .text_size(th.sz(11.0))
                                                .text_color(th.muted)
                                                .child(format!("Goal cheer: “{cheer}”")),
                                        ),
                                ),
                        )
                        .child(
                            button("mascot-preview-cheer", "Preview cheer", Some(Icon::Play), ButtonVariant::Secondary, false, th)
                                .h(th.sz(28.0))
                                .px(px(10.0))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    let d = this.store.settings.mascot_design;
                                    let (txt, secs, voice) = crate::mascot::play_goal_met_voice(d, None, "", "", true);
                                    let settings = this.store.settings.clone();
                                    this.mascot_view.update(cx, |mv, cx| {
                                        mv.state.trigger_cheer(txt, secs, voice, &settings);
                                        cx.notify();
                                    });
                                })),
                        )
                })
                .child(setting_row(
                    "Mascot position",
                    "Drag the mascot anywhere in the window; saved automatically",
                    button(
                        "mascot-reset-pos",
                        if app.store.settings.mascot_pos.is_some() {
                            "Reset to lower-right"
                        } else {
                            "Lower-right (default)"
                        },
                        None,
                        ButtonVariant::Secondary,
                        app.store.settings.mascot_pos.is_none(),
                        th,
                    )
                    .h(th.sz(26.0))
                    .px(px(9.0))
                    .text_size(th.sz(11.5))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.store.settings.mascot_pos = None;
                        let _ = this.store.settings.save();
                        this.push_toast("Reset mascot to lower-right corner", cx);
                    })),
                    th,
                ))
                }),
        )
        .child(
            card(th)
                .p(px(16.0))
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(kicker("APP ICON", th.muted))
                .child(
                    div()
                        .text_size(th.sz(12.0))
                        .text_color(th.muted)
                        .child(APP_ICON_WHERE),
                )
                .child(app_icon_chips),
        )
        .child(
            card(th)
                .p(px(16.0))
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(kicker("ACHIEVEMENT EMBLEMS", th.muted))
                .child(
                    div()
                        .text_size(th.sz(12.0))
                        .text_color(th.muted)
                        .child("How earned achievements are drawn in Progress. What you earned stays the same."),
                )
                .child(emblem_chips),
        )
        .when(app.store.settings.mascot, |root| {
            root.child(
                card(th)
                    .p(px(16.0))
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
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(kicker("MASCOT DESIGN", th.muted))
                                    .child(
                                        div()
                                            .text_size(th.sz(11.5))
                                            .text_color(th.subtext1)
                                            .child(format!(
                                                "{} · {}",
                                                selected_design.name(),
                                                selected_design.lang().spec().native,
                                            )),
                                    ),
                            )
                            .child(pill_badge(
                                if night_preview { "Night preview" } else { "Day preview" },
                                if night_preview { th.blue } else { th.yellow },
                                if night_preview { th.blue_ink } else { th.yellow_ink },
                                th.dark,
                            )),
                    )
                    .child(div().flex().child(mascot_lang_track))
                    .child(mascot_chips),
            )
            .child({
            let mut lines_card = card(th)
                .p(px(16.0))
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(kicker(
                            format!(
                                "CUSTOM MASCOT LINES ({})",
                                app.mascot_custom_lines.len()
                            ),
                            th.muted,
                        ))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .text_size(th.sz(11.5))
                                        .text_color(th.muted)
                                        .child("Voice TTS"),
                                )
                                .child(
                                    toggle_switch("mline-synth", app.mascot_line_synth, th)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.mascot_line_synth = !this.mascot_line_synth;
                                            cx.notify();
                                        })),
                                ),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            div().flex_1().min_w_0().child(text_input(&app.mascot_line_input, th, window, cx)),
                        )
                        .child(
                            button(
                                "mline-add",
                                if app.mascot_line_busy { "Creating…" } else { "+ Add line" },
                                None,
                                ButtonVariant::Primary,
                                app.mascot_line_busy,
                                th,
                            )
                            .h(th.sz(30.0))
                            .px(px(10.0))
                            .text_size(th.sz(11.5))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.add_custom_mascot_line_bg(cx);
                            })),
                        ),
                );
            if app.mascot_custom_lines.is_empty() {
                lines_card = lines_card.child(
                    div()
                        .text_size(th.sz(12.0))
                        .text_color(th.muted)
                        .child("Add your own encouraging quotes, optionally voiced with your active Read aloud voice."),
                );
            } else {
                for (li, line) in app.mascot_custom_lines.iter().enumerate() {
                    let clip = line.clip_path();
                    let has_clip = clip.exists();
                    let lid = line.id.clone();
                    lines_card = lines_card.child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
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
                                    .gap(px(2.0))
                                    .child(
                                        div()
                                            .text_size(th.sz(12.5))
                                            .text_color(th.text)
                                            .truncate()
                                            .child(line.text.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_size(th.sz(10.5))
                                            .text_color(th.muted)
                                            .child(line.voice_label.clone()),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .when(has_clip, |r| {
                                        r.child(
                                            button(
                                                ("mline-play", li),
                                                "Play",
                                                Some(Icon::Play),
                                                ButtonVariant::Secondary,
                                                false,
                                                th,
                                            )
                                            .h(th.sz(24.0))
                                            .px(px(8.0))
                                            .text_size(th.sz(11.0))
                                            .on_click(cx.listener(move |_, _, _, _| {
                                                if let Ok(bytes) = std::fs::read(&clip) {
                                                    mascot::play_opus_bytes_bg(bytes);
                                                }
                                            })),
                                        )
                                    })
                                    .child(
                                        button(
                                            ("mline-del", li),
                                            "Delete",
                                            None,
                                            ButtonVariant::Ghost,
                                            false,
                                            th,
                                        )
                                        .h(th.sz(24.0))
                                        .px(px(7.0))
                                        .text_size(th.sz(11.0))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.delete_custom_mascot_line(&lid, cx);
                                        })),
                                    ),
                            ),
                    );
                }
            }
            lines_card
            })
        })
}

fn render_settings_reading(
    app: &YeduApp,
    th: &YeduTheme,
    window: &Window,
    cx: &mut Context<YeduApp>,
) -> Div {
    let goal_str = match app.store.summary.goal {
        Some(g) if g.minutes > 0 && g.chars > 0 => {
            format!("{} min · {} chars / day", g.minutes, fmt_int(g.chars))
        }
        Some(g) if g.minutes > 0 => format!("{} min / day", g.minutes),
        Some(g) if g.chars > 0 => format!("{} chars / day", fmt_int(g.chars)),
        _ => "Off".to_owned(),
    };
    let (
        auto_start,
        idle_mins,
        day_start_hour,
        goal_listening,
        speed_audio,
        goal_glow,
        goal_sound,
        session_summary_popup,
    ) = rs::with(|st| {
        (
            st.settings.auto_start,
            st.settings.idle_mins,
            st.settings.day_start_hour,
            st.settings.goal_listening,
            st.settings.speed_audio,
            st.settings.goal_glow,
            st.settings.goal_sound,
            st.settings.session_summary_popup,
        )
    });

    div()
        .flex()
        .flex_col()
        .gap(px(16.0))
        .child(
            card(th)
                .flex()
                .flex_col()
                .child(setting_row(
                    "Start counting reading time",
                    "Start timing automatically when a book opens, or wait until you press P",
                    segmented_track(th)
                        .child(
                            segmented_item("set-timer-auto", "When book opens", auto_start, th)
                                .on_click(cx.listener(|_, _, _, cx| {
                                    rs::update_meta(|st| st.settings.auto_start = true);
                                    let _ = rs::save();
                                    crate::sync_backend::touch_sync_settings(&["tracker"]);
                                    cx.notify();
                                })),
                        )
                        .child(
                            segmented_item("set-timer-manual", "Manually (P)", !auto_start, th)
                                .on_click(cx.listener(|_, _, _, cx| {
                                    rs::update_meta(|st| st.settings.auto_start = false);
                                    let _ = rs::save();
                                    crate::sync_backend::touch_sync_settings(&["tracker"]);
                                    cx.notify();
                                })),
                        ),
                    th,
                ))
                .child(setting_row(
                    "Pause timer after idle",
                    "Automatically pause reading time after this many minutes without input",
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            button("set-idle-dec", "−", None, ButtonVariant::Secondary, idle_mins <= 1, th)
                                .w(th.sz(26.0))
                                .h(th.sz(26.0))
                                .px(px(0.0))
                                .when(idle_mins > 1, |b| {
                                    b.on_click(cx.listener(|_, _, _, cx| {
                                        rs::update_meta(|st| {
                                            st.settings.idle_mins =
                                                st.settings.idle_mins.saturating_sub(1).max(1);
                                        });
                                        let _ = rs::save();
                                        crate::sync_backend::touch_sync_settings(&["tracker"]);
                                        cx.notify();
                                    }))
                                }),
                        )
                        .child(
                            div()
                                .min_w(th.sz(54.0))
                                .text_center()
                                .text_size(th.sz(12.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(th.text)
                                .child(format!("{idle_mins} min")),
                        )
                        .child(
                            button("set-idle-inc", "+", None, ButtonVariant::Secondary, idle_mins >= 60, th)
                                .w(th.sz(26.0))
                                .h(th.sz(26.0))
                                .px(px(0.0))
                                .when(idle_mins < 60, |b| {
                                    b.on_click(cx.listener(|_, _, _, cx| {
                                        rs::update_meta(|st| {
                                            st.settings.idle_mins =
                                                (st.settings.idle_mins + 1).min(60);
                                        });
                                        let _ = rs::save();
                                        crate::sync_backend::touch_sync_settings(&["tracker"]);
                                        cx.notify();
                                    }))
                                }),
                        ),
                    th,
                ))
                .child(setting_row(
                    "New day starts at",
                    "Local hour when streaks and daily totals roll over (helpful for late-night reading)",
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            button("set-daystart-dec", "−", None, ButtonVariant::Secondary, false, th)
                                .w(th.sz(26.0))
                                .h(th.sz(26.0))
                                .px(px(0.0))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    rs::update_meta(|st| {
                                        st.settings.day_start_hour =
                                            (st.settings.day_start_hour + 23) % 24;
                                    });
                                    let _ = rs::save();
                                    crate::sync_backend::touch_sync_settings(&["tracker"]);
                                    this.store.refresh_reading_summary();
                                    cx.notify();
                                })),
                        )
                        .child(
                            div()
                                .min_w(th.sz(54.0))
                                .text_center()
                                .text_size(th.sz(12.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(th.text)
                                .child(format!("{day_start_hour:02}:00")),
                        )
                        .child(
                            button("set-daystart-inc", "+", None, ButtonVariant::Secondary, false, th)
                                .w(th.sz(26.0))
                                .h(th.sz(26.0))
                                .px(px(0.0))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    rs::update_meta(|st| {
                                        st.settings.day_start_hour =
                                            (st.settings.day_start_hour + 1) % 24;
                                    });
                                    let _ = rs::save();
                                    crate::sync_backend::touch_sync_settings(&["tracker"]);
                                    this.store.refresh_reading_summary();
                                    cx.notify();
                                })),
                        ),
                    th,
                ))
                .child(setting_row(
                    "Daily reading goal",
                    if goal_listening {
                        "Includes Read aloud listening · edit minutes, characters & listening"
                    } else {
                        "Set a daily minutes target, character target, or both"
                    },
                    button(
                        "set-goal-btn",
                        goal_str,
                        None,
                        ButtonVariant::Secondary,
                        false,
                        th,
                    )
                    .h(th.sz(28.0))
                    .px(px(10.0))
                    .on_click(cx.listener(|this, _, _, cx| this.open_goal_modal(cx))),
                    th,
                ))
                .child(setting_row(
                    "Count listening toward reading speed",
                    "Blend Read aloud pace into your measured 30-day reading speed",
                    toggle_switch("set-speed-audio", speed_audio, th).on_click(cx.listener(
                        |this, _, _, cx| {
                            rs::update_meta(|st| {
                                st.settings.speed_audio = !st.settings.speed_audio;
                            });
                            let _ = rs::save();
                            crate::sync_backend::touch_sync_settings(&["tracker"]);
                            this.store.refresh_reading_summary();
                            cx.notify();
                        },
                    )),
                    th,
                ))
                .child(setting_row(
                    "Goal met celebration",
                    "Show the rainbow glow bar and chime when you reach today's reading goal",
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.0))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(5.0))
                                .child(
                                    div()
                                        .text_size(th.sz(11.5))
                                        .text_color(th.muted)
                                        .child("Glow"),
                                )
                                .child(toggle_switch("set-goal-glow", goal_glow, th).on_click(
                                    cx.listener(|_, _, _, cx| {
                                        rs::update_meta(|st| {
                                            st.settings.goal_glow = !st.settings.goal_glow;
                                        });
                                        let _ = rs::save();
                                        cx.notify();
                                    }),
                                )),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(5.0))
                                .child(
                                    div()
                                        .text_size(th.sz(11.5))
                                        .text_color(th.muted)
                                        .child("Sound"),
                                )
                                .child(toggle_switch("set-goal-sound", goal_sound, th).on_click(
                                    cx.listener(|_, _, _, cx| {
                                        rs::update_meta(|st| {
                                            st.settings.goal_sound = !st.settings.goal_sound;
                                        });
                                        let _ = rs::save();
                                        cx.notify();
                                    }),
                                )),
                        ),
                    th,
                ))
                .child({
                    let goal_voice = rs::with(|st| st.settings.goal_sound_voice.clone());
                    let has_custom = goal_voice.is_some()
                        && hanstat::models::app_dir().join("goal-sound.opus").is_file();
                    let goal_inp = app.goal_sound_text_input.update(cx, |i, cx| {
                        i.render_with_theme(th, window, cx).into_any_element()
                    });
                    div()
                        .px(px(16.0))
                        .py(px(12.0))
                        .border_t_1()
                        .border_color(th.hairline)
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
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(2.0))
                                        .child(
                                            div()
                                                .text_size(th.sz(13.0))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(th.text)
                                                .child("Custom daily-goal sound"),
                                        )
                                        .child(
                                            div()
                                                .text_size(th.sz(11.5))
                                                .text_color(th.muted)
                                                .child(if has_custom {
                                                    format!(
                                                        "Active custom sound ({})",
                                                        goal_voice.as_deref().unwrap_or("custom")
                                                    )
                                                } else {
                                                    "Import an audio file (.opus/.wav/.mp3/.ogg) or synthesise cheer text with TTS".to_owned()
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
                                                "gs-import",
                                                "Import audio…",
                                                Some(Icon::FolderOpen),
                                                ButtonVariant::Secondary,
                                                false,
                                                th,
                                            )
                                            .h(th.sz(26.0))
                                            .px(px(9.0))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.import_custom_goal_sound(cx);
                                            })),
                                        )
                                        .child(
                                            button(
                                                "gs-preview",
                                                "Preview",
                                                Some(Icon::Play),
                                                ButtonVariant::Secondary,
                                                false,
                                                th,
                                            )
                                            .h(th.sz(26.0))
                                            .px(px(9.0))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.preview_goal_sound(cx);
                                            })),
                                        )
                                        .when(has_custom, |row| {
                                            row.child(
                                                button(
                                                    "gs-reset",
                                                    "Reset",
                                                    None,
                                                    ButtonVariant::Ghost,
                                                    false,
                                                    th,
                                                )
                                                .h(th.sz(26.0))
                                                .px(px(8.0))
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.reset_custom_goal_sound(cx);
                                                })),
                                            )
                                        }),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap(px(8.0))
                                .child(div().flex_1().min_w(th.sz(220.0)).child(goal_inp))
                                .child(
                                    button(
                                        "gs-synth",
                                        if app.goal_sound_synth_busy {
                                            "Synthesising…"
                                        } else {
                                            "Synthesise with TTS"
                                        },
                                        Some(Icon::SpeakerHigh),
                                        ButtonVariant::Secondary,
                                        app.goal_sound_synth_busy,
                                        th,
                                    )
                                    .h(th.sz(28.0))
                                    .px(px(10.0))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.synthesize_custom_goal_sound(cx);
                                    })),
                                ),
                        )
                })
                .child(setting_row(
                    "Reading session summary popup",
                    "Show a summary card when you stop tracking or leave the reader after more than 5 minutes",
                    toggle_switch("set-session-summary-popup", session_summary_popup, th).on_click(
                        cx.listener(|_, _, _, cx| {
                            rs::update_meta(|st| {
                                st.settings.session_summary_popup =
                                    !st.settings.session_summary_popup;
                            });
                            let _ = rs::save();
                            crate::sync_backend::touch_sync_settings(&["tracker"]);
                            cx.notify();
                        }),
                    ),
                    th,
                ))
                .children(hanstat_reading_core::lang::Lang::ALL.into_iter().enumerate().map(|(li, lang)| {
                    let sp = app.store.settings.speed(lang);
                    let measured = rs::with(|st| {
                        let today = rs::local_day(rs::now(), st.settings.day_start_hour);
                        st.measured_speed_of(today, lang)
                    });
                    let unit_short = match lang.spec().count_unit {
                        hanstat_reading_core::lang::CountUnit::Syllables => "syl/min",
                        hanstat_reading_core::lang::CountUnit::Words => "wpm",
                        _ => "ch/min",
                    };
                    let subtitle = match measured {
                        Some(m) => format!(
                            "30-day measured: {:.0} {unit_short} · toggle to override manually",
                            m
                        ),
                        None => format!(
                            "No 30-day measured speed yet (default {:.0} {unit_short})",
                            sp.cpm
                        ),
                    };
                    setting_row(
                        format!("{} reading speed", lang.name()),
                        subtitle,
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .when(sp.by_hand, |row| {
                                row.child(
                                    button(("lang-sp-dec", li), "−10", None, ButtonVariant::Secondary, false, th)
                                        .h(th.sz(26.0))
                                        .px(px(8.0))
                                        .tooltip(tip("Decrease by 10 (Shift+click for 50)", th.dark))
                                        .on_click(cx.listener(move |this, ev: &gpui::ClickEvent, _, cx| {
                                            let step = if ev.modifiers().shift { 50.0 } else { 10.0 };
                                            let mut cur = this.store.settings.speed(lang);
                                            cur.cpm = (cur.cpm - step).max(30.0);
                                            this.store.settings.set_speed(lang, cur);
                                            let _ = this.store.settings.save();
                                            crate::sync_backend::touch_sync_settings(&["reading_speeds"]);
                                            this.store.refresh_reading_summary();
                                            cx.notify();
                                        })),
                                )
                                .child(
                                    div()
                                        .text_size(th.sz(12.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(th.text)
                                        .child(format!("{:.0} {unit_short}", sp.cpm)),
                                )
                                .child(
                                    button(("lang-sp-inc", li), "+10", None, ButtonVariant::Secondary, false, th)
                                        .h(th.sz(26.0))
                                        .px(px(8.0))
                                        .tooltip(tip("Increase by 10 (Shift+click for 50)", th.dark))
                                        .on_click(cx.listener(move |this, ev: &gpui::ClickEvent, _, cx| {
                                            let step = if ev.modifiers().shift { 50.0 } else { 10.0 };
                                            let mut cur = this.store.settings.speed(lang);
                                            cur.cpm = (cur.cpm + step).min(1500.0);
                                            this.store.settings.set_speed(lang, cur);
                                            let _ = this.store.settings.save();
                                            crate::sync_backend::touch_sync_settings(&["reading_speeds"]);
                                            this.store.refresh_reading_summary();
                                            cx.notify();
                                        })),
                                )
                            })
                            .child(
                                toggle_switch(("set-lang-sp-hand", li), sp.by_hand, th)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        let mut cur = this.store.settings.speed(lang);
                                        cur.by_hand = !cur.by_hand;
                                        this.store.settings.set_speed(lang, cur);
                                        let _ = this.store.settings.save();
                                        crate::sync_backend::touch_sync_settings(&["reading_speeds"]);
                                        this.store.refresh_reading_summary();
                                        cx.notify();
                                    })),
                            ),
                        th,
                    )
                })),
        )
        .child(
            card(th).flex().flex_col().child(setting_row(
                "Reset all reading statistics",
                if app.is_sync_active() {
                    "Creates a backup copy first, then clears all reading sessions, daily totals, and streaks across synced devices"
                } else {
                    "Creates a backup copy first, then clears all reading sessions, daily totals, and streaks"
                },
                button(
                    "reset-stats-btn",
                    if app.reset_stats_armed {
                        "Click again to confirm reset"
                    } else {
                        "Reset all reading stats…"
                    },
                    None,
                    if app.reset_stats_armed {
                        ButtonVariant::Danger
                    } else {
                        ButtonVariant::Secondary
                    },
                    false,
                    th,
                )
                .h(th.sz(28.0))
                .px(px(10.0))
                .on_click(cx.listener(|this, _, _, cx| {
                    if !this.reset_stats_armed {
                        this.reset_stats_armed = true;
                        cx.notify();
                    } else {
                        this.reset_stats_armed = false;
                        match rs::reset_all() {
                            Ok(_) => {
                                let mut ts = hanstat::android_lan_core::tombstones::LocalSyncTombstones::load();
                                ts.record_stats_reset(
                                    hanstat::android_lan_core::tombstones::now_unix_ms(),
                                );
                                let _ = ts.save();
                                this.store.refresh_reading_summary();
                                this.trigger_dropbox_sync_soon(cx);
                                this.push_toast("Reading statistics reset (backup saved)", cx);
                            }
                            Err(e) => this.push_toast(format!("Reset failed: {e}"), cx),
                        }
                    }
                })),
                th,
            )),
        )
}

fn render_settings_reader(app: &YeduApp, th: &YeduTheme, cx: &mut Context<YeduApp>) -> Div {
    let bb = app.bottom_bar;
    type BarItem = (
        &'static str,
        &'static str,
        bool,
        fn(&mut crate::reader_state::BottomBarConfig),
    );
    let bar_items: &[BarItem] = &[
        ("bb-pg", "Page number", bb.page_number, |b| {
            b.page_number = !b.page_number
        }),
        ("bb-gb", "Daily goal bar", bb.goal_bar, |b| {
            b.goal_bar = !b.goal_bar
        }),
        ("bb-st", "Session time", bb.session_time, |b| {
            b.session_time = !b.session_time
        }),
        ("bb-ct", "Chapter time left", bb.chapter_time_left, |b| {
            b.chapter_time_left = !b.chapter_time_left
        }),
        ("bb-sc", "Session characters", bb.session_chars, |b| {
            b.session_chars = !b.session_chars
        }),
        ("bb-bt", "Book time left", bb.book_time_left, |b| {
            b.book_time_left = !b.book_time_left
        }),
        ("bb-sp", "Reading speed (cpm)", bb.session_speed, |b| {
            b.session_speed = !b.session_speed
        }),
        ("bb-cc", "Chapter characters", bb.chapter_chars, |b| {
            b.chapter_chars = !b.chapter_chars
        }),
        ("bb-bc", "Book characters", bb.book_chars, |b| {
            b.book_chars = !b.book_chars
        }),
        ("bb-cp", "Chapter read %", bb.chapter_percent, |b| {
            b.chapter_percent = !b.chapter_percent
        }),
        ("bb-bp", "Book read %", bb.book_percent, |b| {
            b.book_percent = !b.book_percent
        }),
    ];

    let mut bar_grid = div().flex().flex_wrap().gap(px(8.0));
    for &(id, label, on, flip) in bar_items {
        bar_grid = bar_grid.child(
            button(
                id,
                label,
                if on { Some(Icon::Check) } else { None },
                if on {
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
                flip(&mut this.bottom_bar);
                this.save_reader_prefs();
                cx.notify();
            })),
        );
    }

    div()
        .flex()
        .flex_col()
        .gap(px(16.0))
        .child(
            card(th)
                .flex()
                .flex_col()
                .child(setting_row(
                    "Default page layout",
                    "Horizontal single page, 2-page spread, traditional vertical, or Visual Novel",
                    segmented_track(th)
                        .child(
                            segmented_item(
                                "sr-1",
                                "1 Page",
                                app.reader_layout == ReaderLayoutMode::SinglePage,
                                th,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.set_reader_layout(ReaderLayoutMode::SinglePage, cx);
                            })),
                        )
                        .child(
                            segmented_item(
                                "sr-2",
                                "2 Pages",
                                app.reader_layout == ReaderLayoutMode::TwoPageSpread,
                                th,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.set_reader_layout(ReaderLayoutMode::TwoPageSpread, cx);
                            })),
                        )
                        .child(
                            segmented_item(
                                "sr-scr",
                                "Scroll",
                                app.reader_layout == ReaderLayoutMode::ContinuousScroll,
                                th,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.set_reader_layout(ReaderLayoutMode::ContinuousScroll, cx);
                            })),
                        )
                        .child(
                            segmented_item(
                                "sr-v",
                                "Vertical",
                                app.reader_layout == ReaderLayoutMode::Vertical,
                                th,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.set_reader_layout(ReaderLayoutMode::Vertical, cx);
                            })),
                        )
                        .child(
                            segmented_item(
                                "sr-vn",
                                "VN",
                                app.reader_layout == ReaderLayoutMode::VisualNovel,
                                th,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.set_reader_layout(ReaderLayoutMode::VisualNovel, cx);
                            })),
                        ),
                    th,
                ))
                .child(setting_row(
                    "Mouse wheel turns pages",
                    "Scroll up or down to move back or forward a page",
                    toggle_switch("sr-wheel", app.reader_prefs.mouse_wheel, th).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.reader_prefs.mouse_wheel = !this.reader_prefs.mouse_wheel;
                            this.save_reader_prefs();
                            cx.notify();
                        }),
                    ),
                    th,
                ))
                .child(setting_row(
                    "Click margins to turn pages",
                    "Click left or right of the page column to turn back or forward",
                    toggle_switch("sr-margins", app.reader_prefs.click_margins, th).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.reader_prefs.click_margins = !this.reader_prefs.click_margins;
                            this.save_reader_prefs();
                            cx.notify();
                        }),
                    ),
                    th,
                ))
                .child(setting_row(
                    "Auto-hide Reader top bar (Focus mode)",
                    "Hide the top toolbar while reading and reveal it when moving the pointer to the top edge (F)",
                    toggle_switch("sr-autohide", app.reader_prefs.autohide_bar, th).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.reader_prefs.autohide_bar = !this.reader_prefs.autohide_bar;
                            this.reader_bar_hovered = false;
                            this.save_reader_prefs();
                            cx.notify();
                        }),
                    ),
                    th,
                ))
                .child(
                    div()
                        .px(px(16.0))
                        .pt(px(12.0))
                        .pb(px(4.0))
                        .border_t_1()
                        .border_color(th.hairline)
                        .child(kicker("EAST ASIAN", th.muted)),
                )
                .child(setting_row(
                    "Squeeze adjacent punctuation",
                    "Tighten CJK pairs like 。」 and ，「, or Korean brackets & middle dots",
                    toggle_switch("sr-squeeze", app.reader_prefs.squeeze_punct, th).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.reader_prefs.squeeze_punct = !this.reader_prefs.squeeze_punct;
                            this.reader_pages_cache_key = None;
                            this.save_reader_prefs();
                            cx.notify();
                        }),
                    ),
                    th,
                ))
                .child(setting_row(
                    "Space around Latin letters & digits",
                    "Add subtle breathing room between Chinese/Japanese and Latin text",
                    toggle_switch("sr-latin", app.reader_prefs.latin_gap, th).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.reader_prefs.latin_gap = !this.reader_prefs.latin_gap;
                            this.reader_pages_cache_key = None;
                            this.save_reader_prefs();
                            cx.notify();
                        }),
                    ),
                    th,
                ))
                .child(setting_row(
                    "Korean line breaks",
                    "Auto breaks between words, inside one only when that sets much better",
                    hanstat_reading_core::typeset::KoBreaks::ALL
                        .into_iter()
                        .fold(segmented_track(th), |track, mode| {
                            track.child(
                                segmented_item(
                                    gpui::SharedString::from(format!("sr-kob-{mode:?}")),
                                    mode.title(),
                                    app.reader_prefs.ko_breaks == mode,
                                    th,
                                )
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.reader_prefs.ko_breaks = mode;
                                        this.reader_pages_cache_key = None;
                                        this.save_reader_prefs();
                                        cx.notify();
                                    },
                                )),
                            )
                        }),
                    th,
                ))
                .child(setting_row(
                    "Korean paragraph indent",
                    "First-line 1 em indent for Korean body paragraphs when the book doesn't set one",
                    hanstat_reading_core::typeset::KoIndent::ALL
                        .into_iter()
                        .fold(segmented_track(th), |track, mode| {
                            track.child(
                                segmented_item(
                                    gpui::SharedString::from(format!("sr-koi-{mode:?}")),
                                    mode.title(),
                                    app.reader_prefs.ko_indent == mode,
                                    th,
                                )
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.reader_prefs.ko_indent = mode;
                                        this.reader_pages_cache_key = None;
                                        this.save_reader_prefs();
                                        cx.notify();
                                    },
                                )),
                            )
                        }),
                    th,
                ))
                .child(
                    div()
                        .px(px(16.0))
                        .pt(px(12.0))
                        .pb(px(4.0))
                        .border_t_1()
                        .border_color(th.hairline)
                        .child(kicker("LATIN", th.muted)),
                )
                .child(setting_row(
                    "Latin hyphenation",
                    "Language-aware hyphenation for English, German, French, and Spanish books",
                    hanstat_reading_core::typeset::HyphenationMode::ALL
                        .into_iter()
                        .fold(segmented_track(th), |track, mode| {
                            track.child(
                                segmented_item(
                                    gpui::SharedString::from(format!("sr-lhyph-{mode:?}")),
                                    mode.title(),
                                    app.reader_prefs.latin_hyphenation == mode,
                                    th,
                                )
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.reader_prefs.latin_hyphenation = mode;
                                        this.reader_pages_cache_key = None;
                                        this.save_reader_prefs();
                                        cx.notify();
                                    },
                                )),
                            )
                        }),
                    th,
                ))
                .child(setting_row(
                    "Optical margin alignment",
                    "Hang opening/closing quotes, periods, commas, and hyphens slightly past the margin",
                    toggle_switch("sr-opt-margins", app.reader_prefs.latin_optical_margins, th)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.reader_prefs.latin_optical_margins =
                                !this.reader_prefs.latin_optical_margins;
                            this.reader_pages_cache_key = None;
                            this.save_reader_prefs();
                            cx.notify();
                        })),
                    th,
                ))
                .child(
                    div()
                        .px(px(16.0))
                        .pt(px(12.0))
                        .pb(px(4.0))
                        .border_t_1()
                        .border_color(th.hairline)
                        .child(kicker("TRANSLATION & HIGHLIGHTING", th.muted)),
                )
                .child(setting_block(
                    "Inline translation target",
                    "Target language for local offline reader translations (Auto translates non-English books into English)",
                    div().w_full().flex().flex_wrap().items_center().gap(px(6.0)).children(
                        hanstat::llm::TranslationTarget::ALL
                            .into_iter()
                            .map(|target| {
                                let active = app.reader_prefs.translation_target == target;
                                button(
                                    gpui::SharedString::from(format!("sr-tr-{target:?}")),
                                    target.label(),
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
                                    this.reader_prefs.translation_target = target;
                                    this.save_reader_prefs();
                                    cx.notify();
                                }))
                            }),
                    ),
                    th,
                ))
                .child(setting_row(
                    crate::reader_state::WORD_FORMS_LABEL,
                    crate::reader_state::WORD_FORMS_HELP,
                    toggle_switch("set-word-forms", app.store.known.match_word_forms, th)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.set_match_word_forms(!this.store.known.match_word_forms, cx);
                        })),
                    th,
                ))
                .child(setting_row(
                    "Word-status underlines",
                    "Subtly underline unknown words or colour-code by Anki status while reading",
                    segmented_track(th)
                        .child(
                            segmented_item(
                                "swh-off",
                                "Off",
                                app.reader_word_highlights == WordHighlightMode::Off,
                                th,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.reader_word_highlights = WordHighlightMode::Off;
                                this.save_reader_prefs();
                                cx.notify();
                            })),
                        )
                        .child(
                            segmented_item(
                                "swh-unk",
                                "Unknown",
                                app.reader_word_highlights == WordHighlightMode::UnknownOnly,
                                th,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.reader_word_highlights = WordHighlightMode::UnknownOnly;
                                this.save_reader_prefs();
                                cx.notify();
                            })),
                        )
                        .child(
                            segmented_item(
                                "swh-anki",
                                "Anki",
                                app.reader_word_highlights == WordHighlightMode::ByAnkiStatus,
                                th,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.reader_word_highlights = WordHighlightMode::ByAnkiStatus;
                                this.save_reader_prefs();
                                cx.notify();
                            })),
                        ),
                    th,
                ))
                .child(setting_row(
                    "Japanese furigana",
                    "Generated readings above kanji in Japanese books (book ruby always wins)",
                    segmented_track(th)
                        .child(
                            segmented_item(
                                "sfuri-unk",
                                FuriganaMode::UnknownOnly.label(),
                                app.reader_furigana == FuriganaMode::UnknownOnly,
                                th,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.reader_furigana = FuriganaMode::UnknownOnly;
                                this.save_reader_prefs();
                                cx.notify();
                            })),
                        )
                        .child(
                            segmented_item(
                                "sfuri-all",
                                FuriganaMode::AllKanji.label(),
                                app.reader_furigana == FuriganaMode::AllKanji,
                                th,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.reader_furigana = FuriganaMode::AllKanji;
                                this.save_reader_prefs();
                                cx.notify();
                            })),
                        )
                        .child(
                            segmented_item(
                                "sfuri-off",
                                FuriganaMode::Off.label(),
                                app.reader_furigana == FuriganaMode::Off,
                                th,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.reader_furigana = FuriganaMode::Off;
                                this.save_reader_prefs();
                                cx.notify();
                            })),
                        ),
                    th,
                )),
        )
        .child(
            card(th)
                .p(px(16.0))
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(kicker("READER BOTTOM BAR (ALL 11 ITEMS)", th.muted))
                .child(bar_grid),
        )
}

fn render_settings_dictionary(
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
                Some(Icon::Download),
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
                Some(Icon::Download),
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
                Some(Icon::ArrowClockwise),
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
            Some(Icon::ArrowClockwise),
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

    if let Some(del_c) = &app.dict_delete_confirm {
        let id_yes = del_c.id.clone();
        let title_yes = del_c.title.clone();
        list_card = list_card.child(
            div()
                .px(px(12.0))
                .py(px(10.0))
                .rounded(px(8.0))
                .bg(with_alpha(th.red, 0.14))
                .border_1()
                .border_color(with_alpha(th.red, 0.45))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(10.0))
                .child(
                    div()
                        .flex_1()
                        .text_size(th.sz(12.0))
                        .text_color(th.text)
                        .child(format!(
                            "Remove dictionary “{}” from disk? This cannot be undone.",
                            del_c.title
                        )),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            button(
                                "d-del-cancel",
                                "Cancel",
                                None,
                                ButtonVariant::Secondary,
                                false,
                                th,
                            )
                            .h(th.sz(26.0))
                            .px(px(10.0))
                            .text_size(th.sz(11.5))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.dict_delete_confirm = None;
                                cx.notify();
                            })),
                        )
                        .child(
                            button(
                                "d-del-confirm",
                                "Delete",
                                None,
                                ButtonVariant::Danger,
                                false,
                                th,
                            )
                            .h(th.sz(26.0))
                            .px(px(10.0))
                            .text_size(th.sz(11.5))
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.dict_delete_confirm = None;
                                    match this.dict_engine.delete_dict(&id_yes) {
                                        Ok(()) => this.push_toast(
                                            format!("Deleted dictionary “{title_yes}”"),
                                            cx,
                                        ),
                                        Err(e) => this.push_toast(e, cx),
                                    }
                                },
                            )),
                        ),
                ),
        );
    }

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
        let groups: [(Lang, &str, &str, Vec<crate::dict_popup::DictMetaRow>); 7] = [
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
                    .child(icon(Icon::List, 14.0, false, th.muted))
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
                                "✓",
                                None,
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
                    for (li, &target_lang) in Lang::ALL.iter().enumerate() {
                        let id_set = d.id.clone();
                        let is_cur = target_lang == lang;
                        lang_picker = lang_picker.child(
                            button(
                                ("d-lang-opt", uid * 16 + li),
                                target_lang.name(),
                                if is_cur { Some(Icon::Check) } else { None },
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
                                                format!(
                                                    "{} {}",
                                                    lang.name(),
                                                    if lang_open { "▴" } else { "▾" }
                                                ),
                                                None,
                                                if lang_override.is_some() {
                                                    ButtonVariant::Secondary
                                                } else {
                                                    ButtonVariant::Ghost
                                                },
                                                false,
                                                th,
                                            )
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
                                                "▲",
                                                None,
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
                                                "▼",
                                                None,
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
                                                if details_open { "Details ▴" } else { "Details ▾" },
                                                None,
                                                ButtonVariant::Ghost,
                                                false,
                                                th,
                                            )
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
                                                "×",
                                                None,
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
                                                this.dict_delete_confirm =
                                                    Some(crate::app::DictDeleteConfirm {
                                                        id: id_del.clone(),
                                                        title: title_del.clone(),
                                                    });
                                                cx.notify();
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
                format!("Starter ({})", hanstat_dict::defaults::ALL.len()),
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
                                button("dict-scan-dec", "−", None, ButtonVariant::Secondary, false, th)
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
                                button("dict-scan-inc", "+", None, ButtonVariant::Secondary, false, th)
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
                    "Close the dictionary popup automatically after the pointer leaves the text (stays open while hovering the popup)",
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
                                        "−",
                                        None,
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
                                        "+",
                                        None,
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
                .child(setting_row(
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
                                if cfg.tone_colors { Some(Icon::Check) } else { None },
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
                                    Some(Icon::Check)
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
                .child(setting_row(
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
                .child(setting_row(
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
                                if cfg.pitch_line { Some(Icon::Check) } else { None },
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
                                if cfg.pitch_colors { Some(Icon::Check) } else { None },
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
                                if cfg.pitch_colors_word { Some(Icon::Check) } else { None },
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
                        )
,
                    th,
                ))
                .child(setting_row(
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
                                if cfg.gender_colors { Some(Icon::Check) } else { None },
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
                                    Some(Icon::Check)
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
                .when(cfg.gender_colors || cfg.gender_colors_word, |d| {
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
                    "Show level pills such as “HSK 5”, “TOCFL Level 1” or “NIKL 2” under the headword",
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
                        let same_active =
                            matches!(cur_pt.as_str(), "" | "same" | "pages");
                        let active_label = if same_active {
                            "Same as pages".to_owned()
                        } else if let Some(t) = READER_THEMES.iter().find(|t| t.id == cur_pt) {
                            t.name.to_owned()
                        } else if let Some(ct) = app.custom_themes.iter().find(|t| t.id == cur_pt) {
                            ct.name.clone()
                        } else {
                            cur_pt.clone()
                        };
                        let mut prow = div().w_full().flex().flex_wrap().items_center().gap(px(6.0));
                        prow = prow.child(
                            button(
                                "dict-ptheme-same",
                                "Same as pages",
                                if same_active { Some(Icon::Check) } else { None },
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
                                        d.child(icon(Icon::Check, 11.0, false, t.accent()))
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
                                        d.child(icon(Icon::Check, 11.0, false, rt.accent()))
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
                                    format!(
                                        "{active_label} {}",
                                        if app.settings_dict_theme_open { "▴" } else { "▾" }
                                    ),
                                    None,
                                    ButtonVariant::Secondary,
                                    false,
                                    th,
                                )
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
                                button("dict-fs-dn", "A−", None, ButtonVariant::Secondary, false, th)
                                    .h(th.sz(26.0))
                                    .px(px(9.0))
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
                                button("dict-fs-up", "A+", None, ButtonVariant::Secondary, false, th)
                                    .h(th.sz(26.0))
                                    .px(px(9.0))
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
                .when(cfg.tone_colors || cfg.tone_colors_word, |c| {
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
                                            "−",
                                            None,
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
                                            "+",
                                            None,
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
                .when(cfg.pitch_colors || cfg.pitch_colors_word, |c| {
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
                                            "−",
                                            None,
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
                                            "+",
                                            None,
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
        let extra_langs = app.store.book_langs();
        let (active_langs, other_langs) = app.store.settings.partition_languages(&extra_langs);
        let ordered_specs: Vec<(usize, &'static hanstat_dict::defaults::DefaultDict, bool)> =
            hanstat_dict::defaults::ALL
                .iter()
                .enumerate()
                .filter(|(_, s)| active_langs.contains(&s.lang))
                .map(|(i, s)| (i, s, true))
                .chain(
                    hanstat_dict::defaults::ALL
                        .iter()
                        .enumerate()
                        .filter(|(_, s)| other_langs.contains(&s.lang))
                        .map(|(i, s)| (i, s, false)),
                )
                .collect();
        let mut shown_other_hdr = false;
        for (si, spec, is_primary) in ordered_specs {
            if !is_primary && !shown_other_hdr {
                shown_other_hdr = true;
                starter_card = starter_card
                    .child(div().pt(px(6.0)).child(kicker("OTHER LANGUAGES", th.muted)));
            }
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
                    .child(icon(Icon::Check, 12.0, false, th.green_ink))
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
            DictSettingsTab::Installed => list_card,
            DictSettingsTab::Starter => starter_card,
        })
}

fn render_settings_anki(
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
                                        "+",
                                        None,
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
                                .child(anki_language_track(lang, th, cx))
                                .child(
                                    button(
                                        "ac-fetch",
                                        if loading { "Loading…" } else { "Refresh" },
                                        Some(Icon::ArrowClockwise),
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
                                    None,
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
                                        .child(if app.anki_fields_open { "▾" } else { "▸" })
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
                                                    None,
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
                                .child(if app.anki_markers_open { "▾" } else { "▸" })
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
                                .child(if app.anki_conn_open { "▾" } else { "▸" })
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

fn render_anki_collection(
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
                                Some(Icon::FolderOpen),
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
                                Some(Icon::ArrowClockwise),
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
                                None,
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
                                    None,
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
fn anki_language_track(
    lang: hanstat_reading_core::lang::Lang,
    th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> Div {
    use hanstat_reading_core::lang::Lang;
    let mut track = segmented_track(th);
    for (id, label, l) in [
        ("ac-zh", "中文", Lang::Zh),
        ("ac-ko", "한국어", Lang::Ko),
        ("ac-ja", "日本語", Lang::Ja),
        ("ac-en", "English", Lang::En),
        ("ac-de", "Deutsch", Lang::De),
        ("ac-fr", "Français", Lang::Fr),
        ("ac-es", "Español", Lang::Es),
    ] {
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
fn edit_anki_source(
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

fn render_anki_decks_and_fields(
    app: &YeduApp,
    th: &YeduTheme,
    window: &Window,
    cx: &mut Context<YeduApp>,
) -> Div {
    let Some(info) = &app.anki_info else {
        return crate::components::placeholder_message(
            Icon::Cards,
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
                                        with_alpha(th_r.mauve, if th_r.dark { 0.14 } else { 0.10 })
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
                                                    Icon::Check,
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
                                            .text_color(if *on { th_r.text } else { th_r.subtext1 })
                                            .truncate()
                                            .child(d.name.clone()),
                                    )
                                    .into_any_element()
                            })
                            .collect()
                    },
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
                                    .overflow_x_scroll();
                                for (fi, (field, on)) in fields.iter().enumerate() {
                                    let nt_clone = nt.clone();
                                    let f_clone = field.clone();
                                    let ent = ent_models.clone();
                                    f_chips = f_chips.child(
                                        button(
                                            ("set-anki-ntf", (*ni) * 100 + fi),
                                            field.clone(),
                                            if *on { Some(Icon::Check) } else { None },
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
                                        .on_click(
                                            move |_, _, cx| {
                                                let nt_c = nt_clone.clone();
                                                let f_c = f_clone.clone();
                                                ent.update(cx, |this, cx| {
                                                    edit_anki_source(this, cx, |s| {
                                                        let on = s.field_selected(&nt_c, &f_c);
                                                        s.set_field(&nt_c, &f_c, !on);
                                                    });
                                                });
                                            },
                                        ),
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
                        .child(anki_language_track(lang, th, cx)),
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

fn render_settings_audio(
    app: &YeduApp,
    th: &YeduTheme,
    window: &Window,
    cx: &mut Context<YeduApp>,
) -> Div {
    let cfg = &app.tts.config;
    let slot = cfg.active_slot;
    let spd = cfg.playback_speed;
    let src = cfg.source;
    let (_cache_bytes, _cache_files) = audio_cache_bytes();

    // Language profile picker (compact dropdown instead of cramped 7-item segmented track)
    let mut slot_list = div().flex().flex_wrap().gap(px(5.0)).pt(px(6.0));
    for (i, &sl) in VoiceLangSlot::ALL.iter().enumerate() {
        slot_list = slot_list.child(
            button(
                ("tts-slot", i),
                sl.label(),
                if slot == sl { Some(Icon::Check) } else { None },
                if slot == sl {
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
                this.tts.config.switch_slot(sl);
                this.tts_pause_for_popup = this.tts.config.pause_for_popup;
                this.reload_cached_azure_voices_for_active_slot();
                this.settings_tts_lang_open = false;
                let next_instruct = this.tts.config.local_instruct.clone();
                this.local_instruct_input.update(cx, |inp, cx| {
                    inp.set_value(next_instruct);
                    cx.notify();
                });
                cx.notify();
            })),
        );
    }
    let slot_seg = div()
        .flex()
        .flex_col()
        .items_end()
        .child(
            button(
                "tts-slot-toggle",
                format!(
                    "{} {}",
                    slot.label(),
                    if app.settings_tts_lang_open {
                        "▴"
                    } else {
                        "▾"
                    }
                ),
                Some(Icon::Globe),
                ButtonVariant::Secondary,
                false,
                th,
            )
            .h(th.sz(28.0))
            .px(px(11.0))
            .on_click(cx.listener(|this, _, _, cx| {
                this.settings_tts_lang_open = !this.settings_tts_lang_open;
                cx.notify();
            })),
        )
        .when(app.settings_tts_lang_open, |d| d.child(slot_list));

    // Azure region pills
    let mut region_row = div().flex().flex_wrap().gap(px(5.0));
    for (i, &reg) in AZURE_REGIONS.iter().enumerate() {
        let active = cfg.region.eq_ignore_ascii_case(reg);
        region_row = region_row.child(
            button(
                ("az-reg", i),
                reg,
                None,
                if active {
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
                this.tts.config.region = reg.to_owned();
                this.tts.config.save();
                this.reload_cached_azure_voices_for_active_slot();
                this.azure_region_input.update(cx, |inp, cx| {
                    inp.set_value(reg);
                    cx.notify();
                });
                cx.notify();
            })),
        );
    }

    // Azure voices: live/cached fetched list (uncapped!) or curated presets
    let active_az_voice = cfg.active_azure_voice().to_owned();
    let mut az_voice_row = div()
        .id("az-live-voices-scroll")
        .flex()
        .flex_wrap()
        .gap(px(6.0))
        .max_h(px(220.0))
        .overflow_y_scroll();
    if !app.azure_live_voices.is_empty() {
        for (i, (vid, vlabel)) in app.azure_live_voices.iter().enumerate() {
            let active = active_az_voice == *vid;
            let vid_c = vid.clone();
            az_voice_row = az_voice_row.child(
                button(
                    ("az-live-v", i),
                    vlabel.clone(),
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
                .text_size(th.sz(11.0))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.tts.config.source = TtsSource::Azure;
                    this.tts.config.set_active_azure_voice(vid_c.clone());
                    this.tts.config.save();
                    this.preview_selected_voice(cx);
                    cx.notify();
                })),
            );
        }
    } else {
        for (i, &(vid, vlabel)) in slot.preset_azure_voices().iter().enumerate() {
            let active = active_az_voice == vid;
            az_voice_row = az_voice_row.child(
                button(
                    ("az-voice", i),
                    vlabel,
                    None,
                    if active {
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
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.tts.config.source = TtsSource::Azure;
                    this.tts.config.set_active_azure_voice(vid.to_owned());
                    this.tts.config.save();
                    this.preview_selected_voice(cx);
                    cx.notify();
                })),
            );
        }
    }
    az_voice_row = az_voice_row.child(
        button(
            "az-fetch-all",
            "Fetch all voices…",
            Some(Icon::ArrowClockwise),
            ButtonVariant::Ghost,
            false,
            th,
        )
        .h(th.sz(26.0))
        .px(px(9.0))
        .text_size(th.sz(11.0))
        .on_click(cx.listener(|this, _, _, cx| {
            this.fetch_live_azure_voices(cx);
        })),
    );

    // Local Qwen3-TTS voices grid (Custom designed + 9 built-in speakers)
    let active_sp = cfg.local_speaker.clone();
    let active_des = cfg.local_designed.clone();
    let saved_voices = cfg.saved_local_voices.clone();
    let mut voice_grid = div().flex().flex_wrap().gap(px(8.0));

    for (i, sv) in saved_voices.iter().enumerate() {
        let is_sel = active_des.as_deref() == Some(sv.id.as_str());
        let id_c = sv.id.clone();
        let id_exp = sv.id.clone();
        let name_exp = sv.name.clone();
        let bg = if is_sel {
            with_alpha(th.mauve, if th.dark { 0.20 } else { 0.14 })
        } else {
            th.mantle
        };
        let border = if is_sel { th.mauve } else { th.hairline };
        let hover_bg = th.hover_fill;
        let (exp_bg, exp_border, exp_fg, exp_hover_bg, exp_hover_border, exp_hover_fg) = if is_sel {
            (
                with_alpha(th.mauve, if th.dark { 0.14 } else { 0.10 }),
                with_alpha(th.mauve, if th.dark { 0.34 } else { 0.28 }),
                th.mauve_ink,
                with_alpha(th.mauve, if th.dark { 0.28 } else { 0.20 }),
                with_alpha(th.mauve, 0.55),
                th.mauve_ink,
            )
        } else {
            (
                with_alpha(th.surface1, if th.dark { 0.22 } else { 0.18 }),
                with_alpha(th.hairline, 0.8),
                th.subtext1,
                th.hover_fill,
                th.surface2,
                th.text,
            )
        };
        let card_w = th.sz(210.0);
        let text_w = (card_w - px(22.0)).max(px(0.0));
        voice_grid = voice_grid.child(
            div()
                .id(("loc-saved-v", i))
                .w(card_w)
                .overflow_hidden()
                .p(px(10.0))
                .rounded(px(9.0))
                .bg(bg)
                .border_1()
                .border_color(border)
                .cursor(CursorStyle::PointingHand)
                .hover(move |s| if !is_sel { s.bg(hover_bg) } else { s })
                .flex()
                .flex_col()
                .justify_between()
                .gap(px(6.0))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.tts.config.source = TtsSource::Local;
                    this.tts.config.local_designed = Some(id_c.clone());
                    this.tts.config.save();
                    this.preview_selected_voice(cx);
                    cx.notify();
                }))
                .child(
                    div()
                        .w(text_w)
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(
                            div()
                                .w(text_w)
                                .text_size(th.sz(12.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(if is_sel { th.mauve_ink } else { th.text })
                                .truncate()
                                .child(sv.name.clone()),
                        )
                        .child(
                            div()
                                .w(text_w)
                                .text_size(th.sz(11.0))
                                .text_color(th.muted)
                                .truncate()
                                .child(if sv.description.is_empty() {
                                    "Saved VoiceDesign sample".to_owned()
                                } else {
                                    sv.description.clone()
                                }),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(6.0))
                        .child(pill_badge("Custom", th.peach, th.peach_ink, th.dark))
                        .child(
                            div()
                                .id(("loc-saved-v-export", i))
                                .flex_none()
                                .flex()
                                .items_center()
                                .gap(px(4.0))
                                .px(gpui::rems(7.0 / 16.0))
                                .py(gpui::rems(2.0 / 16.0))
                                .rounded(px(6.0))
                                .border_1()
                                .border_color(exp_border)
                                .bg(exp_bg)
                                .text_size(gpui::rems(11.0 / 16.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(exp_fg)
                                .whitespace_nowrap()
                                .cursor(CursorStyle::PointingHand)
                                .hover(move |s| {
                                    s.bg(exp_hover_bg)
                                        .border_color(exp_hover_border)
                                        .text_color(exp_hover_fg)
                                })
                                .tooltip(tip("Export as .voice file", th.dark))
                                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                                    cx.stop_propagation();
                                })
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.export_local_voice_dialog(
                                        id_exp.clone(),
                                        name_exp.clone(),
                                        cx,
                                    );
                                }))
                                .child(icon(Icon::Export, 11.5, false, exp_fg))
                                .child("Export"),
                        ),
                ),
        );
    }

    for (i, &(sp_id, sp_name, sp_lang, sp_desc)) in LOCAL_SPEAKERS.iter().enumerate() {
        let is_sel = active_des.is_none() && active_sp == sp_id;
        let bg = if is_sel {
            with_alpha(th.mauve, if th.dark { 0.20 } else { 0.14 })
        } else {
            th.mantle
        };
        let border = if is_sel { th.mauve } else { th.hairline };
        let hover_bg = th.hover_fill;
        voice_grid = voice_grid.child(
            div()
                .id(("loc-sp", i))
                .w(th.sz(210.0))
                .overflow_hidden()
                .p(px(10.0))
                .rounded(px(9.0))
                .bg(bg)
                .border_1()
                .border_color(border)
                .cursor(CursorStyle::PointingHand)
                .hover(move |s| if !is_sel { s.bg(hover_bg) } else { s })
                .flex()
                .flex_col()
                .gap(px(3.0))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.tts.config.source = TtsSource::Local;
                    this.tts.config.local_designed = None;
                    this.tts.config.local_speaker = sp_id.to_owned();
                    this.tts.config.save();
                    this.preview_selected_voice(cx);
                    cx.notify();
                }))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(6.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(th.sz(12.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(if is_sel { th.mauve_ink } else { th.text })
                                .child(sp_name),
                        )
                        .child(pill_badge(sp_lang, th.blue, th.blue_ink, th.dark)),
                )
                .child(
                    div()
                        .text_size(th.sz(11.0))
                        .text_color(th.muted)
                        .child(sp_desc),
                ),
        );
    }

    div()
        .flex()
        .flex_col()
        .gap(px(16.0))
        .child(
            card(th)
                .flex()
                .flex_col()
                .child(setting_row(
                    "Book language profile",
                    "Configure voices independently for each supported language",
                    slot_seg,
                    th,
                ))
                .child(setting_row(
                    "Read aloud source",
                    "Use Azure AI Speech neural voices, local Qwen3-TTS GPU synthesis, or offline OS System TTS",
                    segmented_track(th)
                        .child(
                            segmented_item("tts-src-az", "Azure Neural", src == TtsSource::Azure, th)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.tts.config.source = TtsSource::Azure;
                                    this.tts.config.save();
                                    cx.notify();
                                })),
                        )
                        .child(
                            segmented_item(
                                "tts-src-loc",
                                "Local Qwen3-TTS",
                                src == TtsSource::Local,
                                th,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.tts.config.source = TtsSource::Local;
                                this.tts.config.save();
                                cx.notify();
                            })),
                        )
                        .child(
                            segmented_item(
                                "tts-src-sys",
                                "System TTS",
                                src == TtsSource::System,
                                th,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.tts.config.source = TtsSource::System;
                                this.tts.config.save();
                                this.load_system_voices_async(cx);
                                cx.notify();
                            })),
                        ),
                    th,
                ))
                .child(setting_row(
                    "Playback speed",
                    "Real-time audio speed multiplier in the Reader (0.5×–2.0×)",
                    segmented_track(th)
                        .child(
                            segmented_item("tts-s075", "0.75×", (spd - 0.75).abs() < 0.05, th)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.tts.set_speed(0.75);
                                    cx.notify();
                                })),
                        )
                        .child(
                            segmented_item("tts-s100", "1.0×", (spd - 1.0).abs() < 0.05, th)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.tts.set_speed(1.0);
                                    cx.notify();
                                })),
                        )
                        .child(
                            segmented_item("tts-s125", "1.25×", (spd - 1.25).abs() < 0.05, th)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.tts.set_speed(1.25);
                                    cx.notify();
                                })),
                        )
                        .child(
                            segmented_item("tts-s150", "1.5×", (spd - 1.5).abs() < 0.05, th)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.tts.set_speed(1.5);
                                    cx.notify();
                                })),
                        )
                        .child(
                            segmented_item("tts-s175", "1.75×", (spd - 1.75).abs() < 0.05, th)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.tts.set_speed(1.75);
                                    cx.notify();
                                })),
                        ),
                    th,
                ))
                .child(setting_row(
                    "Pause while popup dictionary is open",
                    if app.store.settings.duchinese.enabled {
                        "Applies to Azure Neural, Local Qwen3-TTS, and DuChinese native audio"
                    } else {
                        "Applies to Azure Neural, Local Qwen3-TTS, and native chapter audio"
                    },
                    toggle_switch("set-tts-pause-pop", app.tts_pause_for_popup, th).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.tts_pause_for_popup = !this.tts_pause_for_popup;
                            this.tts.config.pause_for_popup = this.tts_pause_for_popup;
                            this.tts.config.save();
                            cx.notify();
                        }),
                    ),
                    th,
                ))
                .child(setting_row(
                    if app.store.settings.duchinese.enabled {
                        "Prefer DuChinese / native chapter narration"
                    } else {
                        "Prefer native chapter narration"
                    },
                    if app.store.settings.duchinese.enabled {
                        "Play recorded human narration (DuChinese, Slow Chinese, EPUB SMIL) when available"
                    } else {
                        "Play recorded human narration (Slow Chinese, 두루책방, EPUB SMIL) when available"
                    },
                    toggle_switch("set-tts-du-pref", cfg.prefer_duchinese_audio, th).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.tts.config.prefer_duchinese_audio =
                                !this.tts.config.prefer_duchinese_audio;
                            this.tts.config.save();
                            cx.notify();
                        }),
                    ),
                    th,
                )),
        )
        // Show only the active Read aloud provider card (Local Qwen3-TTS OR Azure Neural)
        .when(src == TtsSource::Local, |root| {
            root.child(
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
                            .child(kicker("LOCAL QWEN3-TTS VOICES", th.muted))
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(
                                        button(
                                            "loc-design-voice",
                                            "+ Design a voice…",
                                            None,
                                            ButtonVariant::Primary,
                                            false,
                                            th,
                                        )
                                        .h(th.sz(24.0))
                                        .px(px(9.0))
                                        .text_size(th.sz(11.0))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.open_voice_designer(cx);
                                        })),
                                    )
                                    .child(
                                        button(
                                            "loc-import-voices",
                                            "Import voices…",
                                            Some(Icon::FolderOpen),
                                            ButtonVariant::Secondary,
                                            false,
                                            th,
                                        )
                                        .h(th.sz(24.0))
                                        .px(px(9.0))
                                        .text_size(th.sz(11.0))
                                        .tooltip(tip("Import .voice files", th.dark))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.import_local_voices_dialog(cx);
                                        })),
                                    )
                                    .child(pill_badge(
                                        if cfg.local_models_ready {
                                            "Models ready"
                                        } else {
                                            "Models not downloaded"
                                        },
                                        if cfg.local_models_ready {
                                            th.green
                                        } else {
                                            th.surface2
                                        },
                                        if cfg.local_models_ready {
                                            th.green_ink
                                        } else {
                                            th.muted
                                        },
                                        th.dark,
                                    ))
                                    .child(pill_badge(
                                        format!("Selected: {}", cfg.active_local_voice_name()),
                                        th.mauve,
                                        th.mauve_ink,
                                        th.dark,
                                    ))
                                    .when(
                                        app.voice_preview_active
                                            .as_deref()
                                            .is_some_and(|id| id.starts_with("local:")),
                                        |row| {
                                            row.child(pill_badge(
                                                if app.voice_preview_generating {
                                                    "Generating preview…"
                                                } else {
                                                    "Playing preview"
                                                },
                                                th.blue,
                                                th.blue_ink,
                                                th.dark,
                                            ))
                                        },
                                    ),
                            ),
                    )
                    .child(voice_grid)
                    .child(
                        div()
                            .pt(px(6.0))
                            .border_t_1()
                            .border_color(with_alpha(th.hairline, 0.5))
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div().flex_1().min_w_0().child(text_input(&app.local_instruct_input, th, window, cx)),
                            )
                            .child(
                                button(
                                    "loc-save-instruct",
                                    "Save style prompt",
                                    None,
                                    ButtonVariant::Secondary,
                                    false,
                                    th,
                                )
                                .h(th.sz(30.0))
                                .px(px(10.0))
                                .text_size(th.sz(11.5))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    let txt = this
                                        .local_instruct_input
                                        .read(cx)
                                        .value
                                        .trim()
                                        .to_owned();
                                    this.tts.config.local_instruct = txt;
                                    this.tts.config.save();
                                    this.push_toast("Saved Qwen3-TTS style instruction", cx);
                                })),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .id("loc-engine-toggle")
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .cursor(CursorStyle::PointingHand)
                                    .text_size(th.sz(12.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(th.muted)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.settings_tts_engine_open = !this.settings_tts_engine_open;
                                        cx.notify();
                                    }))
                                    .child(if app.settings_tts_engine_open { "▾" } else { "▸" })
                                    .child("Local engine & GPU controls"),
                            )
                            .when(app.settings_tts_engine_open, |d| {
                                d.child(
                                    div()
                                        .flex()
                                        .flex_wrap()
                                        .items_center()
                                        .gap(px(10.0))
                                        .text_size(th.sz(11.5))
                                        .text_color(th.subtext1)
                                        .child(format!("Parallel batch: {}", cfg.local_parallel))
                                        .child(
                                            button("loc-par-dec", "Batch −", None, ButtonVariant::Ghost, false, th)
                                                .h(th.sz(22.0))
                                                .px(px(7.0))
                                                .text_size(th.sz(11.0))
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.tts.config.local_parallel =
                                                        this.tts.config.local_parallel.saturating_sub(1).max(1);
                                                    this.tts.config.save();
                                                    cx.notify();
                                                })),
                                        )
                                        .child(
                                            button("loc-par-inc", "Batch +", None, ButtonVariant::Ghost, false, th)
                                                .h(th.sz(22.0))
                                                .px(px(7.0))
                                                .text_size(th.sz(11.0))
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.tts.config.local_parallel =
                                                        (this.tts.config.local_parallel + 1).min(8);
                                                    this.tts.config.save();
                                                    cx.notify();
                                                })),
                                        )
                                        .child(pill_badge(
                                            crate::tts_engine::local_server_status_label(),
                                            th.blue,
                                            th.blue_ink,
                                            th.dark,
                                        ))
                                        .child(
                                            button("loc-unload-gpu", "Unload GPU", None, ButtonVariant::Secondary, false, th)
                                                .h(th.sz(22.0))
                                                .px(px(8.0))
                                                .text_size(th.sz(11.0))
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    crate::tts_engine::unload_local_server();
                                                    this.push_toast("Unloaded local Qwen3-TTS GPU server", cx);
                                                })),
                                        ),
                                )
                            }),
                    ),
            )
        })
        .when(src == TtsSource::Azure, |root| {
            root.child(
                card(th)
                    .p(px(16.0))
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(kicker("AZURE AI SPEECH CONFIGURATION", th.muted))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .when(
                                        app.voice_preview_active
                                            .as_deref()
                                            .is_some_and(|id| id.starts_with("azure:")),
                                        |row| {
                                            row.child(pill_badge(
                                                if app.voice_preview_generating {
                                                    "Generating preview…"
                                                } else {
                                                    "Playing preview"
                                                },
                                                th.blue,
                                                th.blue_ink,
                                                th.dark,
                                            ))
                                        },
                                    )
                                    .child(pill_badge(
                                        if cfg.has_azure_key {
                                            "Key stored securely"
                                        } else {
                                            "No key saved"
                                        },
                                        if cfg.has_azure_key {
                                            th.green
                                        } else {
                                            th.surface2
                                        },
                                        if cfg.has_azure_key {
                                            th.green_ink
                                        } else {
                                            th.muted
                                        },
                                        th.dark,
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div().flex_1().min_w_0().child(text_input(&app.azure_key_input, th, window, cx)),
                            )
                            .child(
                                button(
                                    "az-save-key",
                                    "Save key",
                                    None,
                                    ButtonVariant::Primary,
                                    false,
                                    th,
                                )
                                .h(th.sz(30.0))
                                .px(px(10.0))
                                .text_size(th.sz(11.5))
                                .on_click(cx.listener(|this, _, win, cx| {
                                    let k = this.azure_key_input.read(cx).value.trim().to_owned();
                                    if !k.is_empty() {
                                        match this.tts.config.save_azure_key(&k) {
                                            Ok(()) => {
                                                this.azure_key_input
                                                    .update(cx, |i, cx| i.clear(win, cx));
                                                this.push_toast("Azure Speech key saved securely", cx);
                                            }
                                            Err(e) => this.push_toast(e, cx),
                                        }
                                    }
                                })),
                            )
                            .when(cfg.has_azure_key, |row| {
                                row.child(
                                    button(
                                        "az-rm-key",
                                        "Remove",
                                        None,
                                        ButtonVariant::Ghost,
                                        false,
                                        th,
                                    )
                                    .h(th.sz(30.0))
                                    .px(px(8.0))
                                    .text_size(th.sz(11.5))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        match this.tts.config.save_azure_key("") {
                                            Ok(()) => this.push_toast("Azure Speech key removed", cx),
                                            Err(e) => this.push_toast(
                                                format!("Could not remove Azure key: {e}"),
                                                cx,
                                            ),
                                        }
                                    })),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .text_size(th.sz(11.5))
                                    .text_color(th.muted)
                                    .child(format!("Region (current: {})", cfg.region)),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .child(text_input(&app.azure_region_input, th, window, cx)),
                                    )
                                    .child(
                                        button(
                                            "az-save-region",
                                            "Apply region",
                                            None,
                                            ButtonVariant::Secondary,
                                            false,
                                            th,
                                        )
                                        .h(th.sz(30.0))
                                        .px(px(10.0))
                                        .text_size(th.sz(11.5))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            let r = this
                                                .azure_region_input
                                                .read(cx)
                                                .value
                                                .trim()
                                                .to_ascii_lowercase();
                                            if hanstat::tts_core::azure::valid_region(&r) {
                                                this.tts.config.region = r;
                                                this.tts.config.save();
                                                this.reload_cached_azure_voices_for_active_slot();
                                                this.push_toast("Azure region updated", cx);
                                            } else {
                                                this.push_toast(
                                                    "Invalid Azure region (use e.g. eastus, westeurope)",
                                                    cx,
                                                );
                                            }
                                            cx.notify();
                                        })),
                                    ),
                            )
                            .child(region_row),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .text_size(th.sz(11.5))
                                    .text_color(th.muted)
                                    .child(format!(
                                        "{} voice ({})",
                                        slot.label(),
                                        cfg.active_azure_voice()
                                    )),
                            )
                            .child(az_voice_row),
                    )
                    .child({
                        let az_rate = cfg.azure_rate;
                        let mut rate_row = div().flex().flex_wrap().items_center().gap(px(5.0));
                        rate_row = rate_row.child(
                            button(
                                "az-rate-dec",
                                "−5%",
                                None,
                                ButtonVariant::Secondary,
                                false,
                                th,
                            )
                            .h(th.sz(24.0))
                            .px(px(7.0))
                            .text_size(th.sz(11.0))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.tts.config.azure_rate =
                                    (this.tts.config.azure_rate - 5).clamp(-50, 100);
                                this.tts.config.save();
                                cx.notify();
                            })),
                        );
                        for (i, &preset) in [-50, -25, -10, 0, 10, 25, 50, 100].iter().enumerate() {
                            let lbl = if preset == 0 {
                                "0%".to_owned()
                            } else {
                                format!("{preset:+}%")
                            };
                            rate_row = rate_row.child(
                                button(
                                    ("az-rate-p", i),
                                    lbl,
                                    None,
                                    if az_rate == preset {
                                        ButtonVariant::Primary
                                    } else {
                                        ButtonVariant::Secondary
                                    },
                                    false,
                                    th,
                                )
                                .h(th.sz(24.0))
                                .px(px(7.0))
                                .text_size(th.sz(11.0))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.tts.config.azure_rate = preset;
                                    this.tts.config.save();
                                    cx.notify();
                                })),
                            );
                        }
                        rate_row = rate_row.child(
                            button(
                                "az-rate-inc",
                                "+5%",
                                None,
                                ButtonVariant::Secondary,
                                false,
                                th,
                            )
                            .h(th.sz(24.0))
                            .px(px(7.0))
                            .text_size(th.sz(11.0))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.tts.config.azure_rate =
                                    (this.tts.config.azure_rate + 5).clamp(-50, 100);
                                this.tts.config.save();
                                cx.notify();
                            })),
                        );
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .text_size(th.sz(11.5))
                                    .text_color(th.muted)
                                    .child(format!(
                                        "Azure synthesis rate ({:+}% · range −50% to +100%)",
                                        az_rate
                                    )),
                            )
                            .child(rate_row)
                    }),
            )
        })
        .when(src == TtsSource::System, |root| {
            let traditional = slot == VoiceLangSlot::Traditional;
            let matched: Vec<_> = app
                .system_voices_cache
                .iter()
                .filter(|v| {
                    hanstat::tts_core::system::language_matches(&v.language, slot.lang(), traditional)
                })
                .cloned()
                .collect();
            let voices_shown = if matched.is_empty() {
                app.system_voices_cache.clone()
            } else {
                matched
            };
            let cur_sys = cfg.system_voice.clone();
            let mut vrow = div()
                .id("sys-voices-scroll")
                .flex()
                .flex_wrap()
                .gap(px(6.0))
                .max_h(px(220.0))
                .overflow_y_scroll();
            vrow = vrow.child(
                button(
                    "sys-voice-auto",
                    "OS default for language",
                    None,
                    if cur_sys.is_empty() {
                        ButtonVariant::Primary
                    } else {
                        ButtonVariant::Secondary
                    },
                    false,
                    th,
                )
                .h(th.sz(26.0))
                .px(px(9.0))
                .text_size(th.sz(11.0))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.tts.config.source = TtsSource::System;
                    this.tts.config.system_voice.clear();
                    this.tts.config.save();
                    this.preview_selected_voice(cx);
                    cx.notify();
                })),
            );
            for (i, v) in voices_shown.iter().enumerate() {
                let is_sel = cur_sys == v.id || cur_sys == v.name;
                let vid = v.id.clone();
                vrow = vrow.child(
                    button(
                        ("sys-voice", i),
                        v.label(),
                        None,
                        if is_sel {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Secondary
                        },
                        false,
                        th,
                    )
                    .h(th.sz(26.0))
                    .px(px(9.0))
                    .text_size(th.sz(11.0))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.tts.config.source = TtsSource::System;
                        this.tts.config.system_voice = vid.clone();
                        this.tts.config.save();
                        this.preview_selected_voice(cx);
                        cx.notify();
                    })),
                );
            }
            root.child(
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
                            .child(kicker("SYSTEM / OS OFFLINE TTS", th.muted))
                            .child(
                                button(
                                    "sys-voice-refresh",
                                    "Refresh OS voices",
                                    Some(Icon::ArrowClockwise),
                                    ButtonVariant::Ghost,
                                    false,
                                    th,
                                )
                                .h(th.sz(26.0))
                                .px(px(8.0))
                                .text_size(th.sz(11.0))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.system_voices_cache.clear();
                                    this.load_system_voices_async(cx);
                                })),
                            ),
                    )
                    .child(
                        div()
                            .text_size(th.sz(11.5))
                            .text_color(th.muted)
                            .child("Uses installed OS voices completely offline (Windows WinRT OneCore/SAPI, macOS AVSpeech, Linux espeak-ng). Also serves as offline fallback for Anki audio."),
                    )
                    .child(vrow),
            )
        })
}

fn render_book_audio_dashboard_modal(
    app: &YeduApp,
    th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> Div {
    let body = if app.audio_dashboard_loading {
        div()
            .py(px(24.0))
            .text_size(th.sz(13.0))
            .text_color(th.muted)
            .child("Scanning cached clips and voice profiles…")
            .into_any_element()
    } else if let Some(info) = &app.audio_dashboard {
        let mb = info.total_bytes as f64 / (1024.0 * 1024.0);
        let pct = if info.total_sentences > 0 {
            ((info.cached_files.min(info.total_sentences) as f64 / info.total_sentences as f64)
                * 100.0)
                .round() as u32
        } else {
            0
        };
        let book_id = info.book_id.clone();
        let book_id_clear = info.book_id.clone();
        let mut prof_col = div().flex().flex_col().gap(px(8.0));
        if info.profiles.is_empty() {
            prof_col = prof_col.child(
                div()
                    .text_size(th.sz(12.0))
                    .text_color(th.muted)
                    .child("No cached TTS voice profiles found for this book yet."),
            );
        } else {
            for (i, p) in info.profiles.iter().enumerate() {
                let p_pct = if p.total_sentences > 0 {
                    ((p.cached_clips as f64 / p.total_sentences as f64) * 100.0).round() as u32
                } else {
                    0
                };
                let bid = book_id.clone();
                let pid = p.profile_id.clone();
                prof_col = prof_col.child(
                    div()
                        .id(("audio-dash-prof", i))
                        .p(px(10.0))
                        .rounded(px(9.0))
                        .bg(if p.preferred {
                            with_alpha(th.teal, 0.14)
                        } else {
                            th.mantle
                        })
                        .border_1()
                        .border_color(if p.preferred { th.teal } else { th.hairline })
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(10.0))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .text_size(th.sz(12.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(th.text)
                                        .child(p.label.clone()),
                                )
                                .child(div().text_size(th.sz(11.0)).text_color(th.muted).child(
                                    format!(
                                        "{} / {} sentences ({p_pct}%) · {}",
                                        p.cached_clips,
                                        p.total_sentences,
                                        p.ext.to_uppercase()
                                    ),
                                )),
                        )
                        .child(if p.preferred {
                            pill_badge("Active", th.teal, th.teal_ink, th.dark).into_any_element()
                        } else {
                            button(
                                ("audio-dash-use", i),
                                "Use for book",
                                None,
                                ButtonVariant::Secondary,
                                false,
                                th,
                            )
                            .h(th.sz(26.0))
                            .px(px(10.0))
                            .text_size(th.sz(11.0))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.switch_book_audio_profile(bid.clone(), pid.clone(), cx);
                            }))
                            .into_any_element()
                        }),
                );
            }
        }
        div()
            .flex()
            .flex_col()
            .gap(px(14.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .child(
                        card(th)
                            .flex_1()
                            .p(px(12.0))
                            .child(kicker("CACHED CLIPS", th.muted))
                            .child(
                                div()
                                    .text_size(th.sz(18.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(th.text)
                                    .child(format!("{} ({pct}%)", info.cached_files)),
                            ),
                    )
                    .child(
                        card(th)
                            .flex_1()
                            .p(px(12.0))
                            .child(kicker("SENTENCES", th.muted))
                            .child(
                                div()
                                    .text_size(th.sz(18.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(th.text)
                                    .child(info.total_sentences.to_string()),
                            ),
                    )
                    .child(
                        card(th)
                            .flex_1()
                            .p(px(12.0))
                            .child(kicker("ON DISK", th.muted))
                            .child(
                                div()
                                    .text_size(th.sz(18.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(th.text)
                                    .child(format!("{mb:.1} MB")),
                            ),
                    ),
            )
            .child(kicker("SAVED VOICE PROFILES FOR THIS BOOK", th.muted))
            .child(prof_col)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .pt(px(6.0))
                    .border_t_1()
                    .border_color(th.hairline)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                toggle_switch("hbook-inc-book", app.hbook_export_include_book, th)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.hbook_export_include_book =
                                            !this.hbook_export_include_book;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                div()
                                    .text_size(th.sz(12.0))
                                    .text_color(th.text)
                                    .child("Include book file in .hbook export"),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                button(
                                    "audio-dash-hbook",
                                    "Export .hbook…",
                                    Some(Icon::Export),
                                    ButtonVariant::Secondary,
                                    false,
                                    th,
                                )
                                .h(th.sz(30.0))
                                .px(px(12.0))
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        let inc = this.hbook_export_include_book;
                                        this.export_book_hbook(inc, cx);
                                    },
                                )),
                            )
                            .when(info.total_bytes > 0, |row| {
                                row.child(
                                    button(
                                        "audio-dash-clear",
                                        "Clear audio",
                                        Some(Icon::Trash),
                                        ButtonVariant::Danger,
                                        false,
                                        th,
                                    )
                                    .h(th.sz(30.0))
                                    .px(px(12.0))
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            this.clear_book_audio_dashboard(
                                                book_id_clear.clone(),
                                                cx,
                                            );
                                        },
                                    )),
                                )
                            }),
                    ),
            )
            .into_any_element()
    } else {
        div()
            .py(px(20.0))
            .text_size(th.sz(12.5))
            .text_color(th.muted)
            .child("No book open.")
            .into_any_element()
    };

    let title = app
        .audio_dashboard
        .as_ref()
        .map(|d| format!("Book Audio — {}", d.book_title))
        .unwrap_or_else(|| "Book Audio Dashboard".to_owned());

    div()
        .w(th.sz(640.0))
        .max_w_full()
        .rounded(px(14.0))
        .bg(th.base)
        .border_1()
        .border_color(th.hairline)
        .shadow(th.popover_shadow())
        .flex()
        .flex_col()
        .gap(px(14.0))
        .p(px(20.0))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(th.sz(16.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(th.text)
                        .child(title),
                )
                .child(
                    icon_button("audio-dash-close", Icon::X, false, None, th).on_click(
                        cx.listener(|this, _, w, cx| this.close_active_modal(Some(w), cx)),
                    ),
                ),
        )
        .child(body)
}

static STYLE_STORE_CACHE: std::sync::Mutex<
    Option<(std::time::Instant, std::sync::Arc<hanstat::style::Store>)>,
> = std::sync::Mutex::new(None);

pub fn invalidate_style_store_cache() {
    if let Ok(mut g) = STYLE_STORE_CACHE.lock() {
        *g = None;
    }
}

fn cached_style_store() -> std::sync::Arc<hanstat::style::Store> {
    if let Ok(g) = STYLE_STORE_CACHE.lock()
        && let Some((ts, store)) = g.as_ref()
        && ts.elapsed() < std::time::Duration::from_secs(5)
    {
        return std::sync::Arc::clone(store);
    }
    let (loaded, _) = hanstat::style::Store::load();
    let arc = std::sync::Arc::new(loaded);
    if let Ok(mut g) = STYLE_STORE_CACHE.lock() {
        *g = Some((std::time::Instant::now(), std::sync::Arc::clone(&arc)));
    }
    arc
}

fn render_settings_analysis(app: &YeduApp, th: &YeduTheme, cx: &mut Context<YeduApp>) -> Div {
    let style_store = cached_style_store();
    let rated = app
        .store
        .books
        .iter()
        .filter(|b| style_store.get_for(&b.id, b.lang).is_some())
        .count();
    let total_books = app.store.books.len();
    let weight = app.store.settings.style_weight;

    let unrated = total_books.saturating_sub(rated);
    let rating_active = app.style_rater.is_some();
    let seg_cur = app.default_segmenter;

    div().flex().flex_col().gap(px(16.0)).child(
        card(th)
            .flex()
            .flex_col()
            .child(setting_row(
                "Chinese segmenter",
                "Auto uses LTP when downloaded, else built-in Jieba; Korean uses Kiwi and Japanese uses Sudachi when downloaded",
                segmented_track(th)
                    .child(
                        segmented_item(
                            "set-seg-auto",
                            "Auto",
                            seg_cur == hanstat::segment::SegmenterKind::Auto,
                            th,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.default_segmenter = hanstat::segment::SegmenterKind::Auto;
                            this.store.settings.set_segmenter_kind(this.default_segmenter);
                            let _ = this.store.settings.save();
                            cx.notify();
                        })),
                    )
                    .child(
                        segmented_item(
                            "set-seg-ltp",
                            "LTP",
                            seg_cur == hanstat::segment::SegmenterKind::Ltp,
                            th,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.default_segmenter = hanstat::segment::SegmenterKind::Ltp;
                            this.store.settings.set_segmenter_kind(this.default_segmenter);
                            let _ = this.store.settings.save();
                            cx.notify();
                        })),
                    )
                    .child(
                        segmented_item(
                            "set-seg-jieba",
                            "Jieba",
                            seg_cur == hanstat::segment::SegmenterKind::Jieba,
                            th,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.default_segmenter = hanstat::segment::SegmenterKind::Jieba;
                            this.store.settings.set_segmenter_kind(this.default_segmenter);
                            let _ = this.store.settings.save();
                            cx.notify();
                        })),
                    ),
                th,
            ))
            .child(setting_row(
                "Leave out single-occurrence words",
                "Exclude words that appear only once in a book from known-word coverage and reading path",
                toggle_switch("set-hapax", app.store.settings.skip_hapax, th).on_click(
                    cx.listener(|this, _, _, cx| {
                        this.store.settings.skip_hapax = !this.store.settings.skip_hapax;
                        let _ = this.store.settings.save();
                        crate::sync_backend::touch_sync_settings(&["skip_hapax"]);
                        if let Some(a) = &mut this.full_analysis {
                            let entry = crate::stats_engine::rebuild_book_report(
                                a,
                                &this.store.settings,
                                &this.store.known,
                            );
                            let _ = this.store.history.refresh(entry);
                            this.store.rebuild_books_from_history();
                        }
                        this.auto_refresh_done_key = None;
                        this.trigger_library_recompute(cx);
                    }),
                ),
                th,
            ))
            .child(setting_row(
                "Rate writing style with local AI",
                format!(
                    "Use Qwen3.5-4B via llama.cpp to score prose difficulty ({rated} / {total_books} books rated)"
                ),
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .when(rating_active, |r| {
                        r.child(
                            button(
                                "style-stop-btn",
                                "Stop rating",
                                None,
                                ButtonVariant::Danger,
                                false,
                                th,
                            )
                            .h(th.sz(26.0))
                            .px(px(9.0))
                            .text_size(th.sz(11.5))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.stop_style_rating(cx);
                            })),
                        )
                    })
                    .when(!rating_active && unrated > 0, |r| {
                        r.child(
                            button(
                                "style-rate-now",
                                format!("Rate {unrated} book(s)"),
                                Some(Icon::Lightbulb),
                                ButtonVariant::Secondary,
                                false,
                                th,
                            )
                            .h(th.sz(26.0))
                            .px(px(9.0))
                            .text_size(th.sz(11.5))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.start_style_rating_bg(cx);
                            })),
                        )
                    })
                    .child(
                        toggle_switch("set-style", app.store.settings.writing_style, th).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.store.settings.writing_style =
                                    !this.store.settings.writing_style;
                                let _ = this.store.settings.save();
                                if this.store.settings.writing_style {
                                    this.start_style_rating_bg(cx);
                                } else {
                                    this.stop_style_rating(cx);
                                }
                                this.trigger_library_recompute(cx);
                            }),
                        ),
                    ),
                th,
            ))
            .when_some(app.style_rater_status.clone(), |d, st| {
                d.child(
                    div()
                        .px(px(16.0))
                        .py(px(8.0))
                        .bg(with_alpha(th.blue, if th.dark { 0.14 } else { 0.10 }))
                        .border_b_1()
                        .border_color(with_alpha(th.hairline, 0.5))
                        .text_size(th.sz(12.0))
                        .text_color(th.blue_ink)
                        .child(st),
                )
            })
            .when(app.store.settings.writing_style, |c| {
                c.child(setting_row(
                "Writing-style weight in difficulty",
                "How strongly prose style shifts difficulty bands alongside vocabulary coverage",
                segmented_track(th)
                    .child(
                        segmented_item("sw-0", "0%", weight < 0.1, th).on_click(cx.listener(
                            |this, _, _, cx| {
                                this.store.settings.style_weight = 0.0;
                                let _ = this.store.settings.save();
                                this.trigger_library_recompute(cx);
                            },
                        )),
                    )
                    .child(
                        segmented_item("sw-1", "0.5×", (weight - 0.5).abs() < 0.25, th).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.store.settings.style_weight = 0.5;
                                let _ = this.store.settings.save();
                                this.trigger_library_recompute(cx);
                            }),
                        ),
                    )
                    .child(
                        segmented_item("sw-2", "1.0×", (weight - 1.0).abs() < 0.25, th).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.store.settings.style_weight = 1.0;
                                let _ = this.store.settings.save();
                                this.trigger_library_recompute(cx);
                            }),
                        ),
                    )
                    .child(
                        segmented_item("sw-3", "1.5×", weight >= 1.25, th).on_click(cx.listener(
                            |this, _, _, cx| {
                                this.store.settings.style_weight = 1.5;
                                let _ = this.store.settings.save();
                                this.trigger_library_recompute(cx);
                            },
                        )),
                    ),
                th,
                ))
            })
            .child(setting_row(
                "Review names with local LLM",
                "Confirm discovered book-specific character names with Qwen3.5-4B",
                toggle_switch("set-seg-llm", app.store.settings.llm_segmentation, th).on_click(
                    cx.listener(|this, _, _, cx| {
                        this.store.settings.llm_segmentation =
                            !this.store.settings.llm_segmentation;
                        let _ = this.store.settings.save();
                        this.auto_refresh_done_key = None;
                        if this.store.open_book.is_some() {
                            this.trigger_book_analysis(cx);
                        }
                        this.trigger_library_recompute(cx);
                    }),
                ),
                th,
            )),
    )
    .child({
        let mut models_card = card(th)
            .p(px(16.0))
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(kicker("LANGUAGE ANALYSIS MODELS", th.muted))
            .child(
                div()
                    .text_size(th.sz(12.0))
                    .text_color(th.muted)
                    .child("Models are never downloaded automatically. Without a model, Chinese uses built-in Jieba and Korean/Japanese use fast built-in fallback analysis."),
            );
        for (mi, lang) in [Lang::Zh, Lang::Ko, Lang::Ja].into_iter().enumerate() {
            if let Some(model) = hanstat::models::analysis_model_for(lang) {
                let cached = model.is_cached();
                let mb = model.total_bytes() as f64 / 1_000_000.0;
                let downloading = app.model_downloading.as_deref() == Some(model.title);
                let act: gpui::AnyElement = if cached {
                    pill_badge("Downloaded", th.green, th.green_ink, th.dark).into_any_element()
                } else {
                    button(
                        ("an-dl-model", mi),
                        if downloading {
                            "Downloading…".to_owned()
                        } else {
                            format!("Download ({mb:.0} MB)")
                        },
                        Some(Icon::Download),
                        ButtonVariant::Secondary,
                        downloading || app.model_downloading.is_some(),
                        th,
                    )
                    .h(th.sz(26.0))
                    .px(px(10.0))
                    .text_size(th.sz(11.5))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.download_model_bg(model, cx);
                    }))
                    .into_any_element()
                };
                models_card = models_card.child(setting_row(
                    format!("{} · {}", lang.name(), model.title),
                    model.description,
                    act,
                    th,
                ));
            }
        }
        models_card
    })
}

fn render_settings_path(
    app: &YeduApp,
    th: &YeduTheme,
    window: &Window,
    cx: &mut Context<YeduApp>,
) -> Div {
    let rp_pct_el = app.rp_percent_input.update(cx, |inp, cx| {
        inp.render_compact_numeric(th, window, cx)
            .into_any_element()
    });
    let rp_min_el = app.rp_min_count_input.update(cx, |inp, cx| {
        inp.render_compact_numeric(th, window, cx)
            .into_any_element()
    });
    let ps = &app.plan_settings;
    div().flex().flex_col().gap(px(16.0)).child(
        card(th)
            .flex()
            .flex_col()
            .child(setting_row(
                "Default planning mode",
                "Learn frequent words while reading, or pre-study before each book",
                segmented_track(th)
                    .child(
                        segmented_item(
                            "sp-read",
                            "Learn while reading",
                            matches!(ps.mode, PlanMode::Read),
                            th,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.plan_settings.mode = PlanMode::Read;
                            let _ = this.plan_settings.save();
                            crate::sync_backend::touch_sync_settings(&["reading_plan"]);
                            this.trigger_library_recompute(cx);
                        })),
                    )
                    .child(
                        segmented_item(
                            "sp-study",
                            "Study before each",
                            matches!(ps.mode, PlanMode::Study),
                            th,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.plan_settings.mode = PlanMode::Study;
                            let _ = this.plan_settings.save();
                            crate::sync_backend::touch_sync_settings(&["reading_plan"]);
                            this.trigger_library_recompute(cx);
                        })),
                    ),
                th,
            ))
            .child(setting_row(
                "Optimise order for",
                "Smooth out the single hardest jump (Peak) or minimise total words studied (Total)",
                segmented_track(th)
                    .child(
                        segmented_item(
                            "sp-peak",
                            "Smallest hardest step",
                            ps.objective == PlanObjective::Peak,
                            th,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.plan_settings.objective = PlanObjective::Peak;
                            let _ = this.plan_settings.save();
                            crate::sync_backend::touch_sync_settings(&["reading_plan"]);
                            this.trigger_library_recompute(cx);
                        })),
                    )
                    .child(
                        segmented_item(
                            "sp-total",
                            "Fewest total words",
                            ps.objective == PlanObjective::Total,
                            th,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.plan_settings.objective = PlanObjective::Total;
                            let _ = this.plan_settings.save();
                            crate::sync_backend::touch_sync_settings(&["reading_plan"]);
                            this.trigger_library_recompute(cx);
                        })),
                    ),
                th,
            ))
            .child(setting_row(
                "Keep series together",
                "Place multi-volume series consecutively in volume order",
                toggle_switch("sp-series", ps.keep_series, th).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.plan_settings.keep_series = !this.plan_settings.keep_series;
                        let _ = this.plan_settings.save();
                        crate::sync_backend::touch_sync_settings(&["reading_plan"]);
                        this.trigger_library_recompute(cx);
                    },
                )),
                th,
            ))
            .child(setting_row(
                "Marking a book read: share learned",
                format!(
                    "Top {}% of words ≥{}× per book, plus words ≥{}× across read books (updates already-read books)",
                    ps.read_percent, ps.read_min_count, ps.read_min_count
                ),
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        button("rp-dec", "−", None, ButtonVariant::Secondary, false, th)
                            .h(th.sz(26.0))
                            .px(px(7.0))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.plan_settings.read_percent =
                                    this.plan_settings.read_percent.saturating_sub(5).max(1);
                                this.sync_numeric_inputs(cx);
                                this.on_read_rule_changed(0, cx);
                            })),
                    )
                    .child(div().w(th.sz(54.0)).child(rp_pct_el))
                    .child(
                        button("rp-inc", "+", None, ButtonVariant::Secondary, false, th)
                            .h(th.sz(26.0))
                            .px(px(7.0))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.plan_settings.read_percent =
                                    (this.plan_settings.read_percent + 5).min(100);
                                this.sync_numeric_inputs(cx);
                                this.on_read_rule_changed(0, cx);
                            })),
                    )
                    .child(div().text_size(th.sz(11.5)).text_color(th.muted).child("%"))
                    .child(
                        div()
                            .pl(px(6.0))
                            .text_size(th.sz(11.5))
                            .text_color(th.muted)
                            .child("≥"),
                    )
                    .child(
                        button("rm-dec", "−", None, ButtonVariant::Secondary, false, th)
                            .h(th.sz(26.0))
                            .px(px(7.0))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.plan_settings.read_min_count =
                                    this.plan_settings.read_min_count.saturating_sub(1).max(1);
                                this.sync_numeric_inputs(cx);
                                this.on_read_rule_changed(0, cx);
                            })),
                    )
                    .child(div().w(th.sz(52.0)).child(rp_min_el))
                    .child(
                        button("rm-inc", "+", None, ButtonVariant::Secondary, false, th)
                            .h(th.sz(26.0))
                            .px(px(7.0))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.plan_settings.read_min_count =
                                    (this.plan_settings.read_min_count + 1).min(999);
                                this.sync_numeric_inputs(cx);
                                this.on_read_rule_changed(0, cx);
                            })),
                    )
                    .child(div().text_size(th.sz(11.5)).text_color(th.muted).child("×")),
                th,
            ))
            .child(setting_row(
                "Learned from reading list",
                "Inspect all words learned by marking books finished in Vocabulary",
                button(
                    "sp-open-learned",
                    "View learned words…",
                    Some(Icon::Books),
                    ButtonVariant::Secondary,
                    false,
                    th,
                )
                .h(th.sz(28.0))
                .px(px(10.0))
                .text_size(th.sz(12.0))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.open_vocab(crate::app::VocabPage::Learned, cx);
                })),
                th,
            ))
            .when(app.store.settings.duchinese.enabled, |d| {
                d.child(setting_row(
                    "DuChinese imports on Reading Path",
                    "Choose whether imported DuChinese lessons appear on your reading path",
                    segmented_track(th)
                        .child(
                            segmented_item(
                                "sp-du-none",
                                "Include all",
                                ps.duchinese_out == DuChineseOut::Nothing,
                                th,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.plan_settings.duchinese_out = DuChineseOut::Nothing;
                                let _ = this.plan_settings.save();
                                crate::sync_backend::touch_sync_settings(&["reading_plan"]);
                                this.trigger_library_recompute(cx);
                            })),
                        )
                        .child(
                            segmented_item(
                                "sp-du-art",
                                "Skip articles",
                                ps.duchinese_out == DuChineseOut::Articles,
                                th,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.plan_settings.duchinese_out = DuChineseOut::Articles;
                                let _ = this.plan_settings.save();
                                crate::sync_backend::touch_sync_settings(&["reading_plan"]);
                                this.trigger_library_recompute(cx);
                            })),
                        )
                        .child(
                            segmented_item(
                                "sp-du-all",
                                "Leave out all",
                                ps.duchinese_out == DuChineseOut::All,
                                th,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.plan_settings.duchinese_out = DuChineseOut::All;
                                let _ = this.plan_settings.save();
                                crate::sync_backend::touch_sync_settings(&["reading_plan"]);
                                this.trigger_library_recompute(cx);
                            })),
                        ),
                    th,
                ))
            }),
    )
}

/// Which engine reads the text in comics, and what each still needs.
fn render_settings_comics(app: &YeduApp, th: &YeduTheme, cx: &mut Context<YeduApp>) -> Div {
    use hanstat::ocr::{Choice, Engine};
    let on = app.store.settings.comics;
    let switch = card(th).flex().flex_col().child(setting_row(
        "Comics (Experimental)",
        "Adds a Comics tab for CBZ, CBR and folders of pictures, where you can look up words in the picture. It is new: expect mistakes, and parts that still change.",
        toggle_switch("set-comics", on, th)
            .on_click(cx.listener(|this, _, _, cx| this.switch_comics(cx))),
        th,
    ));
    let page = div().flex().flex_col().gap(px(16.0)).child(switch);
    if !on {
        return page;
    }
    let chosen = app.store.settings.comics_ocr;
    let mut choice = segmented_track(th);
    for (id, label, value) in [
        ("set-ocr-auto", "Automatic", Choice::Automatic),
        ("set-ocr-pp", "PP-OCRv6", Choice::PpOcr),
        ("set-ocr-screen", "Screen AI", Choice::ScreenAi),
    ] {
        choice = choice.child(segmented_item(id, label, chosen == value, th).on_click(
            cx.listener(move |this, _, _, cx| {
                this.store.settings.comics_ocr = value;
                let _ = this.store.settings.save();
                this.comic_engine_changed();
                cx.notify();
            }),
        ));
    }
    let mut rows = card(th).flex().flex_col().child(setting_row(
        "Text recognition",
        "Automatic uses Screen AI for Korean and PP-OCRv6 for other languages. If only one is downloaded, it reads everything.",
        choice,
        th,
    ));
    for (id, engine, title, about) in [
        (
            "ocr-get-pp",
            Engine::PpOcr,
            "PP-OCRv6",
            "Open source, fast on a graphics card. Korean is less accurate.",
        ),
        (
            "ocr-get-screen",
            Engine::ScreenAi,
            "Chrome Screen AI",
            "Best for Korean. Closed source, downloaded from Google. Runs offline and sends nothing.",
        ),
    ] {
        let control = if !hanstat::ocr::supported(engine) {
            pill_badge("Not available here", th.surface2, th.muted, th.dark).into_any_element()
        } else {
            // Korean needs everything the other languages do.
            let missing = hanstat::ocr::missing(engine, Lang::Ko);
            match missing.first().copied() {
                None => {
                    pill_badge("Downloaded", th.green, th.green_ink, th.dark).into_any_element()
                }
                Some(_) if app.model_downloading.is_some() => {
                    pill_badge("Downloading…", th.blue, th.blue_ink, th.dark).into_any_element()
                }
                Some(_) => {
                    let size: u64 = missing.iter().map(|m| m.total_size()).sum();
                    button(
                        id,
                        format!("Download {}", fmt_mb(size)),
                        Some(Icon::Download),
                        ButtonVariant::Secondary,
                        false,
                        th,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.download_models_bg(hanstat::ocr::missing(engine, Lang::Ko), cx);
                    }))
                    .into_any_element()
                }
            }
        };
        rows = rows.child(setting_row(title, about, control, th));
    }
    let keep = app.store.settings.comics_keep_copies;
    let files = card(th).flex().flex_col().child(setting_row(
        "Keep copies of added comics",
        "Copies every comic you add into 夜读's data folder. Off, 夜读 reads the files where they are.",
        toggle_switch("set-comics-keep", keep, th).on_click(cx.listener(|this, _, _, cx| {
            let keep = &mut this.store.settings.comics_keep_copies;
            *keep = !*keep;
            let _ = this.store.settings.save();
            cx.notify();
        })),
        th,
    ));
    page.child(rows).child(files)
}

fn render_settings_shortcuts(app: &YeduApp, th: &YeduTheme, cx: &mut Context<YeduApp>) -> Div {
    let groups = [
        "NAVIGATION & WORKSPACE",
        "READER & TYPOGRAPHY",
        "DICTIONARY, TRANSLATION & READ ALOUD",
    ];
    let has_custom = !app.store.settings.shortcuts.is_empty();

    let mut root = div().flex().flex_col().gap(px(14.0)).child(
        div()
            .flex()
            .items_center()
            .justify_between()
            .child(div().text_size(th.sz(12.5)).text_color(th.subtext1).child(
                if app.capturing_shortcut.is_some() {
                    "Press any key combination now (Esc to cancel)…"
                } else {
                    "Click any shortcut badge to rebind it."
                },
            ))
            .when(has_custom, |d| {
                d.child(
                    button(
                        "sc-reset-all",
                        "Reset all to defaults",
                        None,
                        ButtonVariant::Secondary,
                        false,
                        th,
                    )
                    .h(th.sz(26.0))
                    .px(px(10.0))
                    .text_size(th.sz(11.5))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.store.settings.shortcuts.clear();
                        this.capturing_shortcut = None;
                        let _ = this.store.settings.save();
                        crate::sync_backend::touch_sync_settings(&["shortcuts"]);
                        this.push_toast("Reset all shortcuts to defaults", cx);
                    })),
                )
            }),
    );

    for heading in groups {
        let mut c = card(th).flex().flex_col().child(
            div()
                .px(px(16.0))
                .pt(px(12.0))
                .pb(px(6.0))
                .child(kicker(heading, th.muted)),
        );
        for (i, spec) in crate::app::SHORTCUT_SPECS
            .iter()
            .enumerate()
            .filter(|(_, s)| s.group == heading && (s.id != "comics" || app.store.settings.comics))
        {
            let sid = spec.id;
            let capturing = app.capturing_shortcut.as_deref() == Some(sid);
            let combo = app.shortcut_combo(sid);
            let is_custom = app.store.settings.shortcuts.contains_key(sid);
            c = c.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(px(16.0))
                    .py(px(9.0))
                    .border_b_1()
                    .border_color(with_alpha(th.hairline, 0.45))
                    .child(
                        div()
                            .text_size(th.sz(13.0))
                            .text_color(th.text)
                            .child(spec.label),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .when(is_custom, |r| {
                                r.child(
                                    div()
                                        .id(("sc-rst", i))
                                        .px(px(6.0))
                                        .py(px(2.0))
                                        .rounded(px(5.0))
                                        .cursor(CursorStyle::PointingHand)
                                        .text_size(th.sz(11.0))
                                        .text_color(th.muted)
                                        .hover(|s| s.text_color(th.text))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.store.settings.shortcuts.remove(sid);
                                            let _ = this.store.settings.save();
                                            crate::sync_backend::touch_sync_settings(&[
                                                "shortcuts",
                                            ]);
                                            cx.notify();
                                        }))
                                        .child("Reset"),
                                )
                            })
                            .child(
                                div()
                                    .id(("sc-cap", i))
                                    .px(px(9.0))
                                    .py(px(3.0))
                                    .rounded(px(6.0))
                                    .cursor(CursorStyle::PointingHand)
                                    .bg(if capturing {
                                        with_alpha(th.mauve, 0.22)
                                    } else {
                                        th.surface0
                                    })
                                    .border_1()
                                    .border_color(if capturing {
                                        th.mauve
                                    } else if is_custom {
                                        with_alpha(th.blue, 0.55)
                                    } else {
                                        th.hairline
                                    })
                                    .text_size(th.sz(11.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(if capturing {
                                        th.mauve_ink
                                    } else if combo.is_empty() {
                                        th.muted
                                    } else {
                                        th.text
                                    })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.capturing_shortcut = if capturing {
                                            None
                                        } else {
                                            Some(sid.to_owned())
                                        };
                                        cx.notify();
                                    }))
                                    .child(if capturing {
                                        "Press keys…".to_owned()
                                    } else if combo.is_empty() {
                                        "Unbound".to_owned()
                                    } else {
                                        combo
                                    }),
                            ),
                    ),
            );
        }
        root = root.child(c);
    }
    root
}

fn render_settings_storage(app: &YeduApp, th: &YeduTheme, cx: &mut Context<YeduApp>) -> Div {
    let models = hanstat::models::all();
    let app_dir = hanstat::models::app_dir();
    let app_dir_disp = app_dir.display().to_string();
    let default_app_dir = hanstat::data_dir::default_app_dir();
    let default_dir_tip = format!("Move all data back to {}", default_app_dir.display());
    let is_custom_dir = hanstat::data_dir::is_custom();
    let is_moving_dir = app.data_dir_moving.is_some();
    let cache_dir = hanstat::models::cache_dir();
    let (audio_bytes, audio_files) = audio_cache_bytes();

    // Collapsible groups, in the order of `group_titles`.
    let mut grouped: [Vec<(usize, &'static hanstat::models::Model)>; 5] = Default::default();
    for (i, m) in models.into_iter().enumerate() {
        let g = if hanstat::models::FONT_DOWNLOADS
            .iter()
            .any(|f| f.model.id == m.id)
        {
            3
        } else if hanstat::models::is_ocr(m) {
            4
        } else if m.id.contains("tts") || m.title.contains("TTS") {
            2
        } else if matches!(m.id, "ltp" | "kiwi" | "sudachi")
            || m.title.contains("LTP")
            || m.title.contains("Kiwi")
            || m.title.contains("Sudachi")
        {
            0
        } else {
            1
        };
        grouped[g].push((i, m));
    }
    let group_titles = [
        "SEGMENTATION MODELS",
        "LOCAL AI MODELS",
        "LOCAL READ ALOUD (TTS)",
        "DOWNLOADABLE READER FONTS",
        "TEXT RECOGNITION FOR COMICS",
    ];

    let mut mc = card(th).p(px(16.0)).flex().flex_col().gap(px(10.0)).child(
        div()
            .flex()
            .items_center()
            .justify_between()
            .child(kicker("MODELS & DOWNLOADABLE FONTS", th.muted))
            .when_some(app.model_downloading.clone(), |d, name| {
                d.child(pill_badge(
                    format!("Downloading {name}…"),
                    th.blue,
                    th.blue_ink,
                    th.dark,
                ))
            }),
    );

    for (gi, items) in grouped.into_iter().enumerate() {
        // Without Comics only what can be removed again.
        let unused =
            gi == 4 && !app.store.settings.comics && !items.iter().any(|(_, m)| m.is_cached());
        if items.is_empty() || unused {
            continue;
        }
        let open = app.settings_models_open[gi];
        let downloaded_n = items.iter().filter(|(_, m)| m.is_cached()).count();
        let mut section = div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .pt(if gi == 0 { px(2.0) } else { px(8.0) })
            .when(gi > 0, |d| {
                d.border_t_1().border_color(with_alpha(th.hairline, 0.5))
            })
            .child(
                div()
                    .id(("st-mdl-grp", gi))
                    .flex()
                    .items_center()
                    .justify_between()
                    .py(px(3.0))
                    .cursor(CursorStyle::PointingHand)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.settings_models_open[gi] = !this.settings_models_open[gi];
                        cx.notify();
                    }))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .text_size(th.sz(11.5))
                                    .text_color(th.muted)
                                    .child(if open { "▾" } else { "▸" }),
                            )
                            .child(kicker(
                                format!("{} ({})", group_titles[gi], items.len()),
                                th.subtext1,
                            )),
                    )
                    .child(
                        div()
                            .text_size(th.sz(11.0))
                            .text_color(th.muted)
                            .child(format!("{downloaded_n} downloaded")),
                    ),
            );

        if open {
            for (i, m) in items {
                let cached = m.is_cached();
                let sz = m.total_size();
                let downloading_this = app
                    .model_downloading
                    .as_deref()
                    .is_some_and(|n| n == m.title);
                section = section.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(10.0))
                        .px(px(12.0))
                        .py(px(9.0))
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
                                        .text_size(th.sz(12.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(th.text)
                                        .child(m.title),
                                )
                                .child(
                                    div()
                                        .text_size(th.sz(11.5))
                                        .text_color(th.subtext1)
                                        .child(m.description),
                                )
                                .child(
                                    div()
                                        .text_size(th.sz(11.0))
                                        .text_color(th.muted)
                                        .child(format!("{} · {}", fmt_mb(sz), m.licence)),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .child(if cached {
                                    pill_badge("Downloaded", th.green, th.green_ink, th.dark)
                                } else if downloading_this {
                                    pill_badge("Downloading…", th.blue, th.blue_ink, th.dark)
                                } else {
                                    pill_badge("Not downloaded", th.surface2, th.muted, th.dark)
                                })
                                .when(!cached && !downloading_this, |row| {
                                    row.child(
                                        button(
                                            ("mdl-dl", i),
                                            "Download",
                                            Some(Icon::Download),
                                            ButtonVariant::Secondary,
                                            app.model_downloading.is_some(),
                                            th,
                                        )
                                        .h(th.sz(26.0))
                                        .px(px(9.0))
                                        .text_size(th.sz(11.5))
                                        .on_click(
                                            cx.listener(move |this, _, _, cx| {
                                                this.download_model_bg(m, cx);
                                            }),
                                        ),
                                    )
                                })
                                .when(cached, |row| {
                                    row.child(
                                        button(
                                            ("mdl-del", i),
                                            "Delete",
                                            None,
                                            ButtonVariant::Ghost,
                                            false,
                                            th,
                                        )
                                        .h(th.sz(26.0))
                                        .px(px(8.0))
                                        .text_size(th.sz(11.5))
                                        .on_click(
                                            cx.listener(move |this, _, _, cx| {
                                                this.delete_model_now(m, cx);
                                            }),
                                        ),
                                    )
                                }),
                        ),
                );
            }
        }
        mc = mc.child(section);
    }

    let mut data_dir_card = card(th)
        .p(px(16.0))
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(kicker("DATA FOLDER & CACHES", th.muted))
                .child(if is_moving_dir {
                    pill_badge("Moving…", th.blue, th.blue_ink, th.dark)
                } else if is_custom_dir {
                    pill_badge("Custom", th.mauve, th.mauve_ink, th.dark)
                } else {
                    pill_badge("Default", th.surface2, th.muted, th.dark)
                }),
        )
        .child(
            div()
                .text_size(th.sz(12.0))
                .text_color(th.subtext1)
                .child("Where 夜读 stores books, reading stats, dictionaries, models, and caches. Choosing a new folder moves all existing data there."),
        )
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .px(px(12.0))
                .py(px(8.0))
                .rounded(px(8.0))
                .bg(th.mantle)
                .border_1()
                .border_color(with_alpha(th.hairline, 0.7))
                .child(
                    div()
                        .id("st-data-dir-path")
                        .flex_1()
                        .min_w_0()
                        .text_size(th.sz(12.0))
                        .text_color(th.text)
                        .truncate()
                        .tooltip(tip(app_dir_disp.clone(), th.dark))
                        .child(app_dir_disp),
                )
                .child(
                    button(
                        "open-app-dir",
                        "Open folder",
                        Some(Icon::FolderOpen),
                        ButtonVariant::Secondary,
                        is_moving_dir,
                        th,
                    )
                    .h(th.sz(26.0))
                    .px(px(9.0))
                    .text_size(th.sz(11.5))
                    .on_click(cx.listener(move |_, _, _, _| {
                        YeduApp::open_folder_in_os(&app_dir);
                    })),
                ),
        );

    if let Some(moving) = &app.data_dir_moving {
        use hanstat::data_dir::MovePhase;
        let p = &moving.progress;
        let frac = if p.bytes_total > 0 {
            (p.bytes_done as f32 / p.bytes_total as f32).clamp(0.0, 1.0)
        } else if p.files_total > 0 {
            (p.files_done as f32 / p.files_total as f32).clamp(0.0, 1.0)
        } else {
            match p.phase {
                MovePhase::Preparing => 0.05,
                MovePhase::Moving => 0.25,
                MovePhase::UpdatingPaths => 0.85,
                MovePhase::CleaningUp => 0.95,
                MovePhase::Done => 1.0,
            }
        };
        let status_text = match p.phase {
            MovePhase::Preparing => format!("Preparing move to {}…", moving.target.display()),
            MovePhase::Moving => {
                if p.files_total > 0 {
                    format!(
                        "Moving data… {} / {} files ({} / {})",
                        fmt_int(p.files_done),
                        fmt_int(p.files_total),
                        fmt_mb(p.bytes_done),
                        fmt_mb(p.bytes_total),
                    )
                } else {
                    format!("Moving data to {}…", moving.target.display())
                }
            }
            MovePhase::UpdatingPaths => "Updating saved library paths…".to_owned(),
            MovePhase::CleaningUp => "Cleaning up previous data folder…".to_owned(),
            MovePhase::Done => "Reloading workspace…".to_owned(),
        };
        data_dir_card = data_dir_card.child(
            div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .px(px(12.0))
                .py(px(9.0))
                .rounded(px(8.0))
                .bg(with_alpha(th.blue, if th.dark { 0.12 } else { 0.08 }))
                .border_1()
                .border_color(with_alpha(th.blue, 0.30))
                .child(
                    div()
                        .text_size(th.sz(11.5))
                        .text_color(th.text)
                        .child(status_text),
                )
                .child(
                    div()
                        .w_full()
                        .h(px(5.0))
                        .rounded_full()
                        .bg(with_alpha(th.surface2, 0.8))
                        .overflow_hidden()
                        .child(
                            div()
                                .h_full()
                                .w(gpui::relative(frac))
                                .rounded_full()
                                .bg(th.blue),
                        ),
                ),
        );
    }

    if let Some(err) = &app.data_dir_error {
        data_dir_card = data_dir_card.child(
            div()
                .px(px(12.0))
                .py(px(8.0))
                .rounded(px(8.0))
                .bg(with_alpha(th.red, if th.dark { 0.14 } else { 0.09 }))
                .border_1()
                .border_color(with_alpha(th.red, 0.35))
                .text_size(th.sz(11.5))
                .text_color(th.red_ink)
                .child(err.clone()),
        );
    }

    data_dir_card = data_dir_card
        .child(
            div()
                .flex()
                .items_center()
                .flex_wrap()
                .gap(px(8.0))
                .child(
                    button(
                        "sys-choose-data-dir",
                        if is_moving_dir {
                            "Moving data…"
                        } else {
                            "Choose folder…"
                        },
                        Some(Icon::FolderOpen),
                        ButtonVariant::Secondary,
                        is_moving_dir,
                        th,
                    )
                    .h(th.sz(28.0))
                    .px(px(10.0))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.choose_custom_data_dir(cx);
                    })),
                )
                .when(is_custom_dir, |row| {
                    row.child(
                        button(
                            "sys-reset-data-dir",
                            "Reset to default",
                            None,
                            ButtonVariant::Ghost,
                            is_moving_dir,
                            th,
                        )
                        .h(th.sz(28.0))
                        .px(px(10.0))
                        .tooltip(tip(default_dir_tip, th.dark))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.reset_custom_data_dir(cx);
                        })),
                    )
                }),
        )
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .pt(px(6.0))
                .border_t_1()
                .border_color(with_alpha(th.hairline, 0.5))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(th.sz(12.0))
                        .text_color(th.subtext1)
                        .truncate()
                        .child(format!("Cache: {}", cache_dir.display())),
                )
                .child(
                    button(
                        "open-cache-dir",
                        "Open cache",
                        Some(Icon::FolderOpen),
                        ButtonVariant::Secondary,
                        false,
                        th,
                    )
                    .h(th.sz(26.0))
                    .px(px(9.0))
                    .text_size(th.sz(11.5))
                    .on_click(cx.listener(move |_, _, _, _| {
                        YeduApp::open_folder_in_os(&cache_dir);
                    })),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .pt(px(4.0))
                .border_t_1()
                .border_color(with_alpha(th.hairline, 0.5))
                .child(
                    div()
                        .text_size(th.sz(12.0))
                        .text_color(th.subtext1)
                        .child(format!(
                            "Audio clips cache: {} ({} files)",
                            fmt_mb(audio_bytes),
                            fmt_int(audio_files as u64)
                        )),
                )
                .when(audio_files > 0, |row| {
                    row.child(
                        button(
                            "st-clear-audio",
                            "Clear audio cache",
                            None,
                            ButtonVariant::Ghost,
                            false,
                            th,
                        )
                        .h(th.sz(26.0))
                        .px(px(9.0))
                        .text_size(th.sz(11.5))
                        .on_click(cx.listener(|this, _, _, cx| {
                            let n = clear_audio_cache();
                            this.measure_storage(false, cx);
                            this.push_toast(format!("Cleared {n} audio clips"), cx);
                        })),
                    )
                }),
        );

    div()
        .flex()
        .flex_col()
        .gap(px(14.0))
        .child(
            card(th)
                .p(px(16.))
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(kicker("DISK USAGE", th.mauve_ink))
                .when_some(app.storage_usage.as_ref(), |mut d, usage| {
                    for (category, bytes) in &usage.categories {
                        d = d.child(
                            div()
                                .flex()
                                .justify_between()
                                .text_size(th.sz(13.))
                                .text_color(th.text)
                                .child(*category)
                                .child(fmt_mb(*bytes)),
                        );
                    }
                    d.child(div().text_color(th.subtext1).child(format!(
                        "{} total{}",
                        fmt_mb(usage.categories.values().sum()),
                        if usage.incomplete {
                            " · Some folders couldn’t be read"
                        } else {
                            ""
                        }
                    )))
                })
                .child(
                    div()
                        .flex()
                        .gap(px(8.))
                        .child(
                            button(
                                "storage-refresh",
                                if app.storage_busy {
                                    "Measuring…"
                                } else {
                                    "Refresh"
                                },
                                None,
                                ButtonVariant::Secondary,
                                app.storage_busy || is_moving_dir,
                                th,
                            )
                            .on_click(cx.listener(|app, _, _, cx| app.measure_storage(false, cx))),
                        )
                        .child(
                            button(
                                "clear-analysis-cache",
                                "Clear analysis cache",
                                None,
                                ButtonVariant::Secondary,
                                app.storage_busy
                                    || is_moving_dir
                                    || app.book_analyzing
                                    || app.batch_cancel.is_some(),
                                th,
                            )
                            .on_click(cx.listener(|app, _, _, cx| app.measure_storage(true, cx))),
                        ),
                ),
        )
        .child(crate::backup::render(app, th, cx))
        .child(data_dir_card)
        .child(mc)
}

fn render_settings_system(app: &YeduApp, th: &YeduTheme, cx: &mut Context<YeduApp>) -> Div {
    let db_conn = is_dropbox_connected();
    let lan_peers = app
        .lan_server
        .as_ref()
        .map(|s| s.paired_peers().len())
        .unwrap_or(0);

    let mut studied_pills = div().flex().flex_wrap().gap(px(6.0));
    for &l in &Lang::ALL {
        let on = app.store.settings.studied_languages.contains(&l);
        studied_pills = studied_pills.child(
            button(
                ("sys-studied-lang", l as usize),
                format!("{} {}", l.spec().native, l.name()),
                if on { Some(Icon::Check) } else { None },
                if on {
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
                if let Some(pos) = this
                    .store
                    .settings
                    .studied_languages
                    .iter()
                    .position(|&x| x == l)
                {
                    this.store.settings.studied_languages.remove(pos);
                } else {
                    this.store.settings.add_studied_language(l);
                }
                let _ = this.store.settings.save();
                crate::sync_backend::touch_sync_settings(&["studied_languages"]);
                cx.notify();
            })),
        );
    }

    div()
        .flex()
        .flex_col()
        .gap(px(16.0))
        .child(
            card(th)
                .p(px(16.0))
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(kicker("STUDIED LANGUAGES & SETUP", th.muted))
                .child(
                    div()
                        .text_size(th.sz(12.0))
                        .text_color(th.muted)
                        .child("Prioritized in Library, Vocabulary, Starter Dictionaries, and Fonts (synced across devices)."),
                )
                .child(studied_pills)
                .child(divider_h(th))
                .child(setting_row(
                    "Setup wizard",
                    "Choose languages, download models, starter dictionaries, and fonts, or configure Anki & Sync",
                    button(
                        "sys-run-wizard",
                        "Run setup wizard…",
                        Some(Icon::Globe),
                        ButtonVariant::Secondary,
                        false,
                        th,
                    )
                    .h(th.sz(28.0))
                    .px(px(10.0))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.open_setup_wizard(crate::views::wizard::WizardMode::Rerun, cx);
                    })),
                    th,
                )),
        )
        .child(
            card(th)
                .flex()
                .flex_col()
                .child(setting_row(
                    "Android LAN Sync",
                    format!(
                        "{} paired {} · Encrypted sync with 夜读 on Android over Wi-Fi",
                        lan_peers,
                        if lan_peers == 1 { "device" } else { "devices" }
                    ),
                    button(
                        "sys-open-lan",
                        "Open Android LAN…",
                        None,
                        ButtonVariant::Secondary,
                        false,
                        th,
                    )
                    .h(th.sz(28.0))
                    .px(px(10.0))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.open_sync_modal(SyncTab::AndroidLan, cx);
                    })),
                    th,
                ))
                .child(setting_row(
                    "Dropbox Cloud Sync",
                    if db_conn {
                        "Connected to your Dropbox App Folder"
                    } else {
                        "Not connected — sync reading progress & books across devices"
                    },
                    button(
                        "sys-open-db",
                        if db_conn {
                            "Manage Dropbox…"
                        } else {
                            "Connect Dropbox…"
                        },
                        None,
                        ButtonVariant::Secondary,
                        false,
                        th,
                    )
                    .h(th.sz(28.0))
                    .px(px(10.0))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.open_sync_modal(SyncTab::Dropbox, cx);
                    })),
                    th,
                ))
                .child(setting_row(
                    "Enable DuChinese integration",
                    "Browse the DuChinese graded catalogue and import stories offline",
                    toggle_switch("set-du-on", app.store.settings.duchinese.enabled, th).on_click(
                        cx.listener(|this, _, _, cx| {
                            let next = !this.store.settings.duchinese.enabled;
                            this.set_duchinese_enabled(next, cx);
                        }),
                    ),
                    th,
                )),
        )
        .child(
            card(th).flex().flex_col().child(setting_row(
                "Diagnostics",
                "Copy OS, version, and workspace summary for bug reports",
                button(
                    "sys-copy-diag",
                    "Copy system info",
                    None,
                    ButtonVariant::Secondary,
                    false,
                    th,
                )
                .h(th.sz(28.0))
                .px(px(10.0))
                .on_click(cx.listener(|this, _, _, cx| {
                    let info = format!(
                        "夜读 v{}\nOS: {} {}\nBooks: {}\nKnown words: {}\nApp dir: {}",
                        hanstat::update::version_string(),
                        std::env::consts::OS,
                        std::env::consts::ARCH,
                        this.store.books.len(),
                        this.store.known_words_total,
                        hanstat::models::app_dir().display()
                    );
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(info));
                    this.push_toast("Copied diagnostics to clipboard", cx);
                })),
                th,
            )),
        )
        .child(card(th).p(px(16.)).flex().flex_col().gap(px(10.))
            .child(kicker("LAST CRASH", th.mauve_ink))
            .when(app.crash_report.is_none(), |d| d.child(div().text_color(th.muted).child("No crash report saved.")))
            .when_some(app.crash_report.as_ref(), |d, report| {
                d.child(div().flex().gap(px(8.))
                    .child(button("view-crash", if app.show_crash {"Hide report"} else {"View report"}, None,ButtonVariant::Secondary,false,th)
                        .on_click(cx.listener(|app,_,_,cx| {app.show_crash = !app.show_crash; cx.notify();})))
                    .child(button("copy-crash","Copy report",None,ButtonVariant::Secondary,false,th)
                        .on_click(cx.listener(|app,_,_,cx| {
                            if let Some(text) = app.crash_report.clone() {
                                cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
                                app.push_toast("Crash report copied",cx);
                            }
                        })))
                    .child(button("clear-crash","Clear",None,ButtonVariant::Ghost,false,th)
                        .on_click(cx.listener(|app,_,_,cx| {
                            match crate::diagnostics::clear_crash() {
                                Ok(()) => { app.crash_report = None; app.show_crash = false; cx.notify(); },
                                Err(e) => app.push_toast(e.to_string(),cx),
                            }
                        }))))
                    .when(app.show_crash, |d| d.child(div().text_color(th.subtext1).text_size(th.sz(12.)).child(report.clone())))
            }))
}

fn render_settings_about(app: &YeduApp, th: &YeduTheme, cx: &mut Context<YeduApp>) -> Div {
    let tab = app.settings_about_tab;
    let tabs = segmented_track(th)
        .child(
            segmented_item(
                "about-tab-upd",
                "About & updates",
                tab == AboutTab::Updates,
                th,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.settings_about_tab = AboutTab::Updates;
                cx.notify();
            })),
        )
        .child(
            segmented_item(
                "about-tab-how",
                "How analysis works",
                tab == AboutTab::HowItWorks,
                th,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.settings_about_tab = AboutTab::HowItWorks;
                cx.notify();
            })),
        );

    if tab == AboutTab::HowItWorks {
        return div()
            .flex()
            .flex_col()
            .gap(px(14.0))
            .child(div().flex().child(tabs))
            .child(render_settings_method(th));
    }

    let ver = hanstat::update::version_string();
    div()
        .flex()
        .flex_col()
        .gap(px(14.0))
        .child(div().flex().child(tabs))
        .child(
            card(th)
                .p(px(20.0))
                .flex()
                .flex_col()
                .gap(px(12.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .flex_wrap()
                        .gap(px(8.0))
                        .child(
                            div()
                                .text_size(th.sz(16.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(th.text)
                                .child(format!("夜读 (Yedu) · v{ver}")),
                        )
                        .when_some(app.installed_update.clone(), |row, (_, tag)| {
                            row.child(
                                div()
                                    .px(px(8.0))
                                    .py(px(2.0))
                                    .rounded_full()
                                    .bg(with_alpha(th.green, 0.18))
                                    .border_1()
                                    .border_color(with_alpha(th.green, 0.42))
                                    .text_size(th.sz(11.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(th.green_ink)
                                    .child(format!(
                                        "{} ready — restart to apply",
                                        crate::app::format_update_tag(&tag)
                                    )),
                            )
                        })
                        .when(app.installed_update.is_none(), |row| {
                            row.when_some(app.pending_update.clone(), |row, rel| {
                                row.child(
                                    div()
                                        .px(px(8.0))
                                        .py(px(2.0))
                                        .rounded_full()
                                        .bg(with_alpha(th.blue, 0.16))
                                        .border_1()
                                        .border_color(with_alpha(th.blue, 0.40))
                                        .text_size(th.sz(11.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(th.blue_ink)
                                        .child(format!(
                                            "{} available",
                                            crate::app::format_update_tag(&rel.tag)
                                        )),
                                )
                            })
                        }),
                )
                .child(
                    div()
                        .w_full()
                        .text_size(th.sz(13.0))
                        .line_height(th.sz(20.0))
                        .text_color(th.subtext1)
                        .child("Reading and vocabulary analysis for Chinese, Korean, Japanese, English, German, French, and Spanish EPUB and TXT books, with Anki integration, popup dictionaries, Read aloud, and Android companion sync."),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(8.0))
                        .pt(px(4.0))
                        .child(
                            button(
                                "about-check-upd",
                                if app.update_checking {
                                    "Checking…"
                                } else {
                                    "Check for updates"
                                },
                                Some(Icon::ArrowClockwise),
                                if app.pending_update.is_some() || app.installed_update.is_some() {
                                    ButtonVariant::Secondary
                                } else {
                                    ButtonVariant::Primary
                                },
                                app.update_checking || app.update_installing,
                                th,
                            )
                            .h(th.sz(30.0))
                            .px(px(12.0))
                            .when(!app.update_checking && !app.update_installing, |b| {
                                b.on_click(cx.listener(|this, _, _, cx| {
                                    this.check_for_updates_bg(cx);
                                }))
                            }),
                        )
                        .when_some(app.installed_update.clone(), |row, (_, tag)| {
                            row.child(
                                button(
                                    "about-restart-upd",
                                    format!(
                                        "Restart to {}",
                                        crate::app::format_update_tag(&tag)
                                    ),
                                    Some(Icon::ArrowClockwise),
                                    ButtonVariant::Primary,
                                    false,
                                    th,
                                )
                                .h(th.sz(30.0))
                                .px(px(12.0))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.restart_app(window, cx);
                                })),
                            )
                        })
                        .when_some(app.pending_update.clone(), |row, rel| {
                            let can_install = hanstat::update::disabled_reason().is_none();
                            let vtag = crate::app::format_update_tag(&rel.tag);
                            if can_install {
                                let primary_label = if app.update_installing {
                                    if app.update_restart_after {
                                        format!("Installing {vtag}…")
                                    } else {
                                        "Restart when ready".to_owned()
                                    }
                                } else {
                                    format!("Install & restart ({vtag})")
                                };
                                row.child(
                                    button(
                                        "about-install-restart-upd",
                                        primary_label,
                                        Some(if app.update_installing {
                                            Icon::ArrowClockwise
                                        } else {
                                            Icon::Download
                                        }),
                                        ButtonVariant::Primary,
                                        app.update_installing && app.update_restart_after,
                                        th,
                                    )
                                    .h(th.sz(30.0))
                                    .px(px(12.0))
                                    .when(!(app.update_installing && app.update_restart_after), |b| {
                                        b.on_click(cx.listener(|this, _, _, cx| {
                                            this.install_pending_update_bg(true, cx);
                                        }))
                                    }),
                                )
                                .when(!app.update_installing, |row| {
                                    row.child(
                                        button(
                                            "about-install-upd",
                                            "Install without restarting",
                                            None,
                                            ButtonVariant::Secondary,
                                            false,
                                            th,
                                        )
                                        .h(th.sz(30.0))
                                        .px(px(12.0))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.install_pending_update_bg(false, cx);
                                        })),
                                    )
                                })
                            } else {
                                row.child(
                                    button(
                                        "about-open-rel",
                                        "Open Releases page",
                                        None,
                                        ButtonVariant::Primary,
                                        false,
                                        th,
                                    )
                                    .h(th.sz(30.0))
                                    .px(px(12.0))
                                    .on_click(cx.listener(|_, _, _, cx| {
                                        cx.open_url(hanstat::update::RELEASES_PAGE);
                                    })),
                                )
                            }
                        })
                        .child(
                            button(
                                "about-whats-new",
                                "What's new / Changelog",
                                Some(Icon::Info),
                                ButtonVariant::Secondary,
                                false,
                                th,
                            )
                            .h(th.sz(30.0))
                            .px(px(12.0))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.open_whats_new(cx);
                            })),
                        )
                        .child(
                            button(
                                "about-website",
                                "Website",
                                Some(Icon::Globe),
                                ButtonVariant::Secondary,
                                false,
                                th,
                            )
                            .h(th.sz(30.0))
                            .px(px(12.0))
                            .on_click(cx.listener(|_, _, _, cx| {
                                cx.open_url(hanstat::update::WEBSITE);
                            })),
                        ),
                )
                .when_some(app.update_status.clone(), |d, st| {
                    d.child(
                        div()
                            .w_full()
                            .p(px(10.0))
                            .rounded(px(8.0))
                            .bg(th.mantle)
                            .text_size(th.sz(12.5))
                            .text_color(th.subtext1)
                            .child(st),
                    )
                }),
        )
        .child({
            let auto_upd = hanstat::update::Settings::load().auto_update;
            card(th).flex().flex_col().child(setting_row(
                "Check for updates automatically on launch",
                "Look for new releases when 夜读 starts",
                toggle_switch("about-auto-upd", auto_upd, th).on_click(cx.listener(
                    |this, _, _, cx| {
                        let mut s = hanstat::update::Settings::load();
                        s.auto_update = !s.auto_update;
                        let on = s.auto_update;
                        let _ = s.save();
                        this.push_toast(
                            if on {
                                "Automatic update checks enabled"
                            } else {
                                "Automatic update checks disabled"
                            },
                            cx,
                        );
                        cx.notify();
                    },
                )),
                th,
            ))
        })
        .child(card(th).p(px(16.)).flex().flex_col().gap(px(10.))
            .child(kicker("OPEN-SOURCE LICENCES & ACKNOWLEDGEMENTS", th.mauve_ink))
            .child(div().text_color(th.text).text_size(th.sz(13.)).child(
                "夜读 is available under MIT or Apache 2.0, with separate terms for artwork and bundled data. Thanks to the GPUI, Kiwi, Sudachi, OpenCC, EDRDG, CC-CEDICT and Yomitan communities, and the creators of our fonts, icons and reading materials."))
            .child(div().flex().flex_wrap().gap(px(6.)).children([
                ("MIT","LICENSE-MIT"), ("Apache 2.0","LICENSE-APACHE"), ("Data notices","data"),
                ("Fonts and icons","assets/fonts"), ("GPUI","third_party/gpui/LICENSE-APACHE"), ("Credits","README.md#licence")
            ].into_iter().enumerate().map(|(i,(label,path))| {
                let kind = if path.contains('.') || path.contains("LICENSE") {"blob"} else {"tree"};
                let url = format!("https://github.com/caocaochan/hanstat/{kind}/HEAD/{path}");
                button(("licence",i),label,None,ButtonVariant::Secondary,false,th)
                    .on_click(cx.listener(move |_,_,_,cx|cx.open_url(&url)))
            }))))
}

fn render_settings_method(th: &YeduTheme) -> Div {
    let sections: &[(&str, &str)] = &[
        (
            "1. Chinese Segmentation (LTP & Jieba)",
            "Chinese EPUB and TXT books are segmented with LTP (Simplified and Traditional alike) plus curated modern word lists so idioms stay intact and glued words split cleanly. You can also switch any book to Jieba in Book Analysis.",
        ),
        (
            "2. Automatic Character Name Discovery",
            "Repeated novel-specific character names and terms are detected automatically (and optionally verified by local Qwen3.5-4B) so unknown protagonist names do not artificially inflate a book's difficulty score.",
        ),
        (
            "3. Korean, Japanese & European Analysis",
            "Korean uses Kiwi CoNg (matched against NIKL 1–6), Japanese uses Sudachi (matched against JLPT N5–N1 and kanji grades), and English, German, French, and Spanish use language-aware deinflection matched against CEFR A1–C2.",
        ),
        (
            "4. Five Known-Vocabulary Sources",
            "Known words combine your Anki collection (Mature, Young, Learning, or FSRS stability), curriculum levels (HSK / TOCFL / NIKL / JLPT / CEFR), imported word lists, manually marked words, and frequent words learned from books you've marked read.",
        ),
        (
            "5. Difficulty Bands & Prose Style",
            "Difficulty bands (Very Easy through Very Hard) reflect your running-word coverage on non-name vocabulary, optionally blended with local Qwen3.5-4B writing-style ratings on a 1–9 plain-to-classical scale.",
        ),
        (
            "6. Reading Path Optimisation",
            "Beam search orders your unread Library so words learned in earlier books lower the step up to later ones — respecting multi-volume series order and letting you optimise for the smallest hardest jump or fewest total words.",
        ),
        (
            "7. Reading Speed, Goals & Privacy",
            "All analysis, dictionaries, local Qwen3-TTS voices, and reading statistics stay locally in your 夜读 data folder. Reading speed is measured from real Reader pages (with backtracking protection) and synced only when you enable Android LAN or Dropbox.",
        ),
    ];

    let mut root = div().flex().flex_col().gap(px(10.0));
    for &(title, body) in sections {
        root = root.child(
            card(th)
                .w_full()
                .min_w_0()
                .p(px(16.0))
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(
                    div()
                        .w_full()
                        .text_size(th.sz(13.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(th.mauve_ink)
                        .child(title),
                )
                .child(
                    div()
                        .w_full()
                        .text_size(th.sz(12.5))
                        .line_height(th.sz(19.0))
                        .text_color(th.subtext1)
                        .child(body),
                ),
        );
    }
    root
}

fn render_goal_modal(app: &YeduApp, th: &YeduTheme, cx: &mut Context<YeduApp>) -> Div {
    let min_presets = [0u32, 15, 30, 45, 60, 90, 120];
    let mut min_chips = div().flex().flex_wrap().gap(px(7.0));
    for mins in min_presets {
        let active = app.goal_draft_mins == mins;
        let label = if mins == 0 {
            "Off".to_owned()
        } else {
            format!("{mins} min")
        };
        min_chips = min_chips.child(
            button(
                ("goal-preset", mins as usize),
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
            .h(th.sz(28.0))
            .px(px(11.0))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.goal_draft_mins = mins;
                cx.notify();
            })),
        );
    }

    let char_presets = [0u64, 1_000, 2_500, 5_000, 10_000, 20_000];
    let mut char_chips = div().flex().flex_wrap().gap(px(7.0));
    for ch in char_presets {
        let active = app.goal_draft_chars == ch;
        let label = if ch == 0 {
            "Off".to_owned()
        } else {
            fmt_int(ch)
        };
        char_chips = char_chips.child(
            button(
                ("goal-ch-preset", ch as usize),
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
            .h(th.sz(28.0))
            .px(px(11.0))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.goal_draft_chars = ch;
                cx.notify();
            })),
        );
    }

    let goal_listening = rs::with(|st| st.settings.goal_listening);

    let body = div()
        .p(px(20.0))
        .flex()
        .flex_col()
        .gap(px(16.0))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(kicker("MINUTES PER DAY", th.muted))
                .child(min_chips),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(kicker("CHARACTERS PER DAY", th.muted))
                .child(char_chips),
        )
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .pt(px(8.0))
                .border_t_1()
                .border_color(with_alpha(th.hairline, 0.5))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(th.sz(12.5))
                        .text_color(th.subtext1)
                        .child("Count Read aloud listening toward goal"),
                )
                .child(
                    toggle_switch("goal-listen-tog", goal_listening, th).on_click(cx.listener(
                        |this, _, _, cx| {
                            rs::update_meta(|st| {
                                st.settings.goal_listening = !st.settings.goal_listening;
                            });
                            let _ = rs::save();
                            crate::sync_backend::touch_sync_settings(&["tracker"]);
                            this.store.refresh_reading_summary();
                            cx.notify();
                        },
                    )),
                ),
        );

    let footer = div()
        .flex()
        .justify_end()
        .gap(px(8.0))
        .child(
            button(
                "goal-cancel",
                "Cancel",
                None,
                ButtonVariant::Secondary,
                false,
                th,
            )
            .on_click(cx.listener(|this, _, window, cx| {
                this.close_active_modal(Some(window), cx);
            })),
        )
        .child(
            button(
                "goal-save",
                "Save goal",
                Some(Icon::Check),
                ButtonVariant::Primary,
                false,
                th,
            )
            .on_click(cx.listener(|this, _, window, cx| {
                let mins = this.goal_draft_mins;
                let chars = this.goal_draft_chars;
                this.store.set_daily_goal(mins, chars);
                this.close_active_modal(Some(window), cx);
                this.push_toast(
                    if mins == 0 && chars == 0 {
                        "Daily goal cleared"
                    } else {
                        "Daily reading goal updated"
                    },
                    cx,
                );
            })),
        );

    let close_btn = icon_button("goal-close", Icon::X, false, None, th)
        .on_click(cx.listener(|this, _, window, cx| {
            this.close_active_modal(Some(window), cx);
        }))
        .into_any_element();

    modal_frame(
        460.0,
        None,
        "Daily reading goal",
        None,
        close_btn,
        body.into_any_element(),
        Some(footer.into_any_element()),
        th,
    )
}

/// A dictionary row dragged by its grip in Settings > Dictionary.
#[derive(Clone)]
struct DraggedDict {
    id: String,
    title: gpui::SharedString,
    lang: hanstat_reading_core::lang::Lang,
    bg: gpui::Hsla,
    fg: gpui::Hsla,
    border: gpui::Hsla,
}

/// What follows the pointer while a dictionary row is dragged.
struct DraggedDictGhost(DraggedDict);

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

fn render_anki_card_preview_modal(
    app: &YeduApp,
    th: &YeduTheme,
    window: &Window,
    cx: &mut Context<YeduApp>,
) -> Div {
    let close_btn = icon_button("anki-prev-close", Icon::X, false, None, th)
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
                .child(text_input(ent, th, window, cx)),
        );
    }

    let dup_badge = match prev.duplicate_status {
        None => pill_badge("Checking duplicates…", th.surface1, th.muted, th.dark),
        Some(true) => pill_badge("Duplicate exists in Anki", th.peach, th.peach_ink, th.dark),
        Some(false) => pill_badge("No duplicate found", th.green, th.green_ink, th.dark),
    };

    let body = div()
        .id("anki-prev-scroll")
        .max_h(px(460.0))
        .overflow_y_scroll()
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
                    None,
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
                Some(Icon::Cards),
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

fn render_book_analysis_options_modal(
    app: &YeduApp,
    th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> Div {
    let close_btn = icon_button("bao-close", Icon::X, false, None, th)
        .on_click(cx.listener(|this, _, w, cx| this.close_active_modal(Some(w), cx)))
        .into_any_element();

    let mut lang_row = div().flex().flex_wrap().gap(px(6.0));
    for (i, &choice) in hanstat::extract::LanguageChoice::ALL.iter().enumerate() {
        let active = app.book_opts_lang == choice;
        lang_row = lang_row.child(
            button(
                ("bao-lang", i),
                choice.label(),
                if active { Some(Icon::Check) } else { None },
                if active {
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
                this.book_opts_lang = choice;
                cx.notify();
            })),
        );
    }

    let mut seg_row = div().flex().flex_wrap().gap(px(6.0));
    for (i, (lbl, seg)) in [
        ("Jieba (built-in)", hanstat::segment::SegmenterKind::Jieba),
        ("LTP neural", hanstat::segment::SegmenterKind::Ltp),
    ]
    .into_iter()
    .enumerate()
    {
        let active = app.book_opts_seg == Some(seg);
        seg_row = seg_row.child(
            button(
                ("bao-seg", i),
                lbl,
                if active { Some(Icon::Check) } else { None },
                if active {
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
                this.book_opts_seg = Some(seg);
                cx.notify();
            })),
        );
    }

    let mut enc_row = div().flex().flex_wrap().gap(px(6.0));
    for (i, &enc) in hanstat::extract::EncodingChoice::ALL.iter().enumerate() {
        let active = app.book_opts_enc == enc;
        enc_row = enc_row.child(
            button(
                ("bao-enc", i),
                enc.label(),
                if active { Some(Icon::Check) } else { None },
                if active {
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
                this.book_opts_enc = enc;
                cx.notify();
            })),
        );
    }

    let body = div()
        .p(px(20.0))
        .flex()
        .flex_col()
        .gap(px(16.0))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(kicker("BOOK LANGUAGE OVERRIDE", th.subtext1))
                .child(lang_row),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(kicker("CHINESE SEGMENTER", th.subtext1))
                .child(seg_row),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(kicker("TXT ENCODING", th.subtext1))
                .child(enc_row),
        );

    let footer = div()
        .flex()
        .items_center()
        .justify_end()
        .gap(px(8.0))
        .child(
            button(
                "bao-cancel",
                "Cancel",
                None,
                ButtonVariant::Ghost,
                false,
                th,
            )
            .on_click(cx.listener(|this, _, w, cx| this.close_active_modal(Some(w), cx))),
        )
        .child(
            button(
                "bao-save",
                "Save & Reanalyse",
                Some(Icon::ArrowClockwise),
                ButtonVariant::Primary,
                false,
                th,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.save_book_analysis_options(cx);
            })),
        );

    modal_frame(
        560.0,
        None,
        "Per-book analysis options",
        None,
        close_btn,
        body.into_any_element(),
        Some(footer.into_any_element()),
        th,
    )
}

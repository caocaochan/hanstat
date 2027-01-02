//! Complete Split-Pane Modals: all 12 Settings pages (100% feature parity,
//! redesigned cleanly in Catppuccin GPUI) + Daily Goal Editor (Minutes +
//! Characters + Listening), plus routing to the 9-page Vocabulary Manager
//! (`vocab_modal.rs`) and extra modals (`extra_modals.rs`).

use super::anki_picker::{AnkiSchema, Choice};
use crate::app::{
    AboutTab, ActiveModal, AnkiSettingsTab, DictSettingsTab, ModalResizeDrag, ModalResizeEdges,
    ReaderLayoutMode, ResizableModal, SettingsPage, SyncTab, YeduApp,
};
use crate::components::{
    ButtonVariant, CARD_INNER_RADIUS, button, card, divider_h, icon_button, kicker, modal_frame,
    pill_badge, segmented_item, segmented_track, text_input, tip, toggle_switch,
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

mod analysis;
mod anki;
mod appearance;
mod audio;
mod dates;
mod dictionary;
mod goal;
mod reading;
mod replace;
mod system;

pub use analysis::*;
use anki::*;
pub(crate) use appearance::*;
use audio::*;
pub(crate) use dates::*;
use dictionary::*;
use goal::*;
use reading::*;
use system::*;

pub(crate) fn apply_modal_resize(
    mut el: Div,
    modal: ResizableModal,
    app: &YeduApp,
    window: &Window,
    th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> (Div, Option<[f32; 2]>) {
    let (w_opt, h_opt, anchored_pos) = app.modal_applied_placement(modal, window, th.ui_scale);
    if let Some(w) = w_opt {
        el = el.w(th.sz(w));
    }
    if let Some(h) = h_opt {
        el = el.h(th.sz(h));
    }
    let min_size = YeduApp::modal_min_size(modal);
    let (drag_left_px, drag_right_px) = YeduApp::modal_drag_insets(modal);
    let bounds_cell = app.modal_painted_bounds.clone();
    let tracker = gpui::canvas(
        move |bounds, _, _| {
            bounds_cell.set(Some((modal, bounds)));
        },
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0();

    let none = ModalResizeEdges::default();
    let handle = |id: &'static str, edges: ModalResizeEdges| {
        div()
            .id(id)
            .absolute()
            .cursor(edges.cursor())
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |this, ev: &gpui::MouseDownEvent, win, cx| {
                    let scale = this.theme().ui_scale;
                    let cur_rect = this.modal_live_rect(modal, win, scale);
                    this.begin_modal_resize(
                        ModalResizeDrag {
                            modal,
                            edges,
                            start_mouse: ev.position,
                            start_rect: cur_rect,
                            min_size,
                            moved: false,
                        },
                        cx,
                    );
                    cx.stop_propagation();
                }),
            )
    };

    let move_strip = div()
        .id("modal-drag-move")
        .absolute()
        .top(th.sz(7.0))
        .left(th.sz(drag_left_px))
        .right(th.sz(drag_right_px))
        .h(th.sz(41.0))
        .cursor(CursorStyle::OpenHand)
        .on_mouse_down(
            gpui::MouseButton::Left,
            cx.listener(move |this, ev: &gpui::MouseDownEvent, win, cx| {
                let scale = this.theme().ui_scale;
                let cur_rect = this.modal_live_rect(modal, win, scale);
                this.begin_modal_resize(
                    ModalResizeDrag {
                        modal,
                        edges: ModalResizeEdges {
                            moving: true,
                            ..none
                        },
                        start_mouse: ev.position,
                        start_rect: cur_rect,
                        min_size,
                        moved: false,
                    },
                    cx,
                );
                cx.stop_propagation();
            }),
        );

    let out = el
        .relative()
        .child(tracker)
        // Header bar drag-to-move strip
        .child(move_strip)
        // Edge handles
        .child(
            handle("modal-resize-w", ModalResizeEdges { left: true, ..none })
                .top(px(14.0))
                .bottom(px(14.0))
                .left(px(0.0))
                .w(px(7.0)),
        )
        .child(
            handle(
                "modal-resize-e",
                ModalResizeEdges {
                    right: true,
                    ..none
                },
            )
            .top(px(14.0))
            .bottom(px(20.0))
            .right(px(0.0))
            .w(px(7.0)),
        )
        .child(
            handle("modal-resize-n", ModalResizeEdges { top: true, ..none })
                .left(px(14.0))
                .right(px(14.0))
                .top(px(0.0))
                .h(px(7.0)),
        )
        .child(
            handle(
                "modal-resize-s",
                ModalResizeEdges {
                    bottom: true,
                    ..none
                },
            )
            .left(px(14.0))
            .right(px(20.0))
            .bottom(px(0.0))
            .h(px(7.0)),
        )
        // Corner handles
        .child(
            handle(
                "modal-resize-nw",
                ModalResizeEdges {
                    left: true,
                    top: true,
                    ..none
                },
            )
            .left(px(0.0))
            .top(px(0.0))
            .w(px(14.0))
            .h(px(14.0)),
        )
        .child(
            handle(
                "modal-resize-ne",
                ModalResizeEdges {
                    right: true,
                    top: true,
                    ..none
                },
            )
            .right(px(0.0))
            .top(px(0.0))
            .w(px(14.0))
            .h(px(14.0)),
        )
        .child(
            handle(
                "modal-resize-sw",
                ModalResizeEdges {
                    left: true,
                    bottom: true,
                    ..none
                },
            )
            .left(px(0.0))
            .bottom(px(0.0))
            .w(px(14.0))
            .h(px(14.0)),
        )
        // Bottom-right corner grip with subtle visual indicator
        .child(
            handle(
                "modal-resize-se",
                ModalResizeEdges {
                    right: true,
                    bottom: true,
                    ..none
                },
            )
            .right(px(2.0))
            .bottom(px(2.0))
            .w(px(20.0))
            .h(px(20.0))
            .flex()
            .items_end()
            .justify_end()
            .child(icon(Icon::Resize, 15.0, false, with_alpha(th.muted, 0.72))),
        );
    (out, anchored_pos)
}

/// Attaches modal move/resize drag tracking (`cursor`, `on_mouse_move`,
/// `on_mouse_up`, `on_mouse_up_out`) to an `.occlude()` modal overlay scrim.
/// Required because GPUI's `.occlude()` prevents mouse-move/up events over the
/// overlay from hitting the root `YeduApp` element behind it.
pub(crate) fn bind_modal_resize_scrim(
    scrim: Stateful<Div>,
    app: &YeduApp,
    cx: &mut Context<YeduApp>,
) -> Stateful<Div> {
    scrim
        .when_some(app.modal_resize_drag, |d, drag| {
            d.cursor(drag.edges.cursor())
        })
        .on_mouse_move(cx.listener(|this, ev: &gpui::MouseMoveEvent, win, cx| {
            this.update_modal_resize(ev, win, cx);
        }))
        .on_mouse_up(
            gpui::MouseButton::Left,
            cx.listener(|this, _: &gpui::MouseUpEvent, _, cx| {
                this.finish_modal_resize(cx);
            }),
        )
        .on_mouse_up_out(
            gpui::MouseButton::Left,
            cx.listener(|this, _: &gpui::MouseUpEvent, _, cx| {
                this.finish_modal_resize(cx);
            }),
        )
}

/// Variant of [`apply_modal_resize`] for independent review sub-views (`CardEditor`,
/// `ImportWindow`, `DeckWindow`) that access the root [`YeduApp`] via `window.root()`.
pub(crate) fn apply_modal_resize_window<T: 'static>(
    mut el: Div,
    modal: ResizableModal,
    th: &YeduTheme,
    window: &Window,
    cx: &mut Context<T>,
) -> (Div, Option<[f32; 2]>) {
    let Some(root_app) = window.root::<YeduApp>().flatten() else {
        return (el, None);
    };
    let (w_opt, h_opt, anchored_pos, bounds_cell) = {
        let app = root_app.read(cx);
        let (w, h, pos) = app.modal_applied_placement(modal, window, th.ui_scale);
        (w, h, pos, app.modal_painted_bounds.clone())
    };
    if let Some(w) = w_opt {
        el = el.w(th.sz(w));
    }
    if let Some(h) = h_opt {
        el = el.h(th.sz(h));
    }
    let min_size = YeduApp::modal_min_size(modal);
    let (drag_left_px, drag_right_px) = YeduApp::modal_drag_insets(modal);
    let tracker = gpui::canvas(
        move |bounds, _, _| {
            bounds_cell.set(Some((modal, bounds)));
        },
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0();

    let none = ModalResizeEdges::default();
    let handle = |id: &'static str, edges: ModalResizeEdges| {
        let root_c = root_app.clone();
        div()
            .id(id)
            .absolute()
            .cursor(edges.cursor())
            .on_mouse_down(
                gpui::MouseButton::Left,
                move |ev: &gpui::MouseDownEvent, win, cx| {
                    root_c.update(cx, |this, cx| {
                        let scale = this.theme().ui_scale;
                        let cur_rect = this.modal_live_rect(modal, win, scale);
                        this.begin_modal_resize(
                            ModalResizeDrag {
                                modal,
                                edges,
                                start_mouse: ev.position,
                                start_rect: cur_rect,
                                min_size,
                                moved: false,
                            },
                            cx,
                        );
                    });
                    cx.stop_propagation();
                },
            )
    };

    let root_move = root_app.clone();
    let move_strip = div()
        .id("modal-drag-move")
        .absolute()
        .top(th.sz(7.0))
        .left(th.sz(drag_left_px))
        .right(th.sz(drag_right_px))
        .h(th.sz(41.0))
        .cursor(CursorStyle::OpenHand)
        .on_mouse_down(
            gpui::MouseButton::Left,
            move |ev: &gpui::MouseDownEvent, win, cx| {
                root_move.update(cx, |this, cx| {
                    let scale = this.theme().ui_scale;
                    let cur_rect = this.modal_live_rect(modal, win, scale);
                    this.begin_modal_resize(
                        ModalResizeDrag {
                            modal,
                            edges: ModalResizeEdges {
                                moving: true,
                                ..none
                            },
                            start_mouse: ev.position,
                            start_rect: cur_rect,
                            min_size,
                            moved: false,
                        },
                        cx,
                    );
                });
                cx.stop_propagation();
            },
        );

    let out = el
        .relative()
        .child(tracker)
        .child(move_strip)
        .child(
            handle("modal-resize-w", ModalResizeEdges { left: true, ..none })
                .top(px(14.0))
                .bottom(px(14.0))
                .left(px(0.0))
                .w(px(7.0)),
        )
        .child(
            handle(
                "modal-resize-e",
                ModalResizeEdges {
                    right: true,
                    ..none
                },
            )
            .top(px(14.0))
            .bottom(px(20.0))
            .right(px(0.0))
            .w(px(7.0)),
        )
        .child(
            handle("modal-resize-n", ModalResizeEdges { top: true, ..none })
                .left(px(14.0))
                .right(px(14.0))
                .top(px(0.0))
                .h(px(7.0)),
        )
        .child(
            handle(
                "modal-resize-s",
                ModalResizeEdges {
                    bottom: true,
                    ..none
                },
            )
            .left(px(14.0))
            .right(px(20.0))
            .bottom(px(0.0))
            .h(px(7.0)),
        )
        .child(
            handle(
                "modal-resize-nw",
                ModalResizeEdges {
                    left: true,
                    top: true,
                    ..none
                },
            )
            .left(px(0.0))
            .top(px(0.0))
            .w(px(14.0))
            .h(px(14.0)),
        )
        .child(
            handle(
                "modal-resize-ne",
                ModalResizeEdges {
                    right: true,
                    top: true,
                    ..none
                },
            )
            .right(px(0.0))
            .top(px(0.0))
            .w(px(14.0))
            .h(px(14.0)),
        )
        .child(
            handle(
                "modal-resize-sw",
                ModalResizeEdges {
                    left: true,
                    bottom: true,
                    ..none
                },
            )
            .left(px(0.0))
            .bottom(px(0.0))
            .w(px(14.0))
            .h(px(14.0)),
        )
        .child(
            handle(
                "modal-resize-se",
                ModalResizeEdges {
                    right: true,
                    bottom: true,
                    ..none
                },
            )
            .right(px(2.0))
            .bottom(px(2.0))
            .w(px(20.0))
            .h(px(20.0))
            .flex()
            .items_end()
            .justify_end()
            .child(icon(Icon::Resize, 15.0, false, with_alpha(th.muted, 0.72))),
        );
    (out, anchored_pos)
}

pub fn render_modal_overlay(
    app: &mut YeduApp,
    window: &Window,
    cx: &mut Context<YeduApp>,
) -> Option<Stateful<Div>> {
    let modal = app.active_modal?;
    let th = app.theme();
    let reduce = app.reduce_motion;
    if modal == ActiveModal::CardEditor {
        return super::review::edit::overlay(app, &th, window, cx);
    }
    if modal == ActiveModal::CardImport {
        let view = app.review.import.clone()?;
        return Some(super::review::parts::overlay(app, view.into(), cx));
    }
    if modal == ActiveModal::CardDeck {
        let view = app.review.deck.clone()?;
        return Some(super::review::parts::overlay(app, view.into(), cx));
    }

    let raw_dialog = match modal {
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
        ActiveModal::Sync => crate::views::sync::render_sync_modal(app, &th, cx),
        ActiveModal::Catalogues => {
            crate::views::extra_modals::render_catalogues_modal(app, &th, window, cx)
        }
        ActiveModal::WhatsNew => crate::views::extra_modals::render_whats_new_modal(app, &th, cx),
        ActiveModal::ReviewChoose => super::review::choose::render(app, &th, cx),
        ActiveModal::ReviewCatchUp => super::review::catchup::render(app, &th, cx),
        ActiveModal::ReviewPrepare => super::review::prepare::render_prepare_modal(app, &th, cx),
        ActiveModal::CardTypography => {
            super::review::typography::render_modal(app, &th, window, cx)
        }
        ActiveModal::CustomThemeEditor => {
            crate::views::extra_modals::render_custom_theme_modal(app, &th, window, cx)
        }
        ActiveModal::VoiceDesigner => {
            crate::views::extra_modals::render_voice_designer_modal(app, &th, window, cx)
        }
        ActiveModal::ReadingDates => render_reading_dates(app, &th, window, cx),
        ActiveModal::EditBook => crate::views::edit_book::render(app, &th, window, cx)?,
        ActiveModal::ComicEpub => {
            let content = div()
                .p(px(20.0))
                .text_color(th.subtext1)
                .child("Its pages are pictures. As a comic, 夜读 can read the text in them.");
            let footer = div()
                .flex()
                .flex_wrap()
                .justify_end()
                .gap(px(8.0))
                .child(
                    button(
                        "comic-epub-book",
                        "Add as book",
                        Some(Icon::AddBooks),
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
                        Some(Icon::Comics),
                        ButtonVariant::Primary,
                        false,
                        &th,
                    )
                    .on_click(cx.listener(|app, _, _, cx| app.resolve_comic_epub(true, cx))),
                );
            let close = icon_button("comic-epub-close", Icon::Close, false, None, &th).on_click(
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
        ActiveModal::CardEditor | ActiveModal::CardImport | ActiveModal::CardDeck => return None,
        ActiveModal::ComicDetails => crate::views::comics::render_details(app, &th, window, cx)?,
        ActiveModal::RemoveComics => crate::views::comics::render_removing(app, &th, cx)?,
        ActiveModal::DuplicateBook => {
            let pending = app.duplicate_book.as_ref()?;
            let content = div().p(px(20.0)).text_color(th.subtext1).child(format!(
                "“{}” is already in your Library. Replace its file with the new one and keep your place, reading stats, notes, read mark and custom fields?", pending.title));
            let footer = div()
                .flex()
                .flex_wrap()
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
                        "Replace…",
                        Some(Icon::Refresh),
                        ButtonVariant::Primary,
                        false,
                        &th,
                    )
                    .on_click(cx.listener(|app, _, _, cx| app.resolve_duplicate(true, cx))),
                );
            let close = icon_button("dup-close", Icon::Close, false, None, &th).on_click(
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
        ActiveModal::ReplaceFile => replace::render(app, &th, cx),
        ActiveModal::ResetBookConfirm => render_reset_book_confirm_modal(app, &th, cx),
        ActiveModal::DeleteBooksConfirm => app.render_delete_books_confirm_dialog(cx),
        ActiveModal::DeleteFileConfirm => app.render_delete_file_dialog(cx),
        ActiveModal::SetupWizard => crate::views::wizard::render_wizard_modal(app, &th, window, cx),
        ActiveModal::SessionSummary => {
            crate::views::session_summary::render_session_summary_modal(app, &th, cx)
        }
        ActiveModal::RemoveSessionConfirm => {
            crate::views::session_summary::render_remove_session_confirm_modal(app, &th, cx)
        }
        ActiveModal::AnkiCardPreview => render_anki_card_preview_modal(app, &th, window, cx),
        ActiveModal::BookAudioDashboard => render_book_audio_dashboard_modal(app, &th, cx),
        ActiveModal::BookAnalysisOptions => render_book_analysis_options_modal(app, &th, cx),
        #[cfg(feature = "lastingtales")]
        ActiveModal::LastingTales => {
            crate::lastingtales::render_lastingtales_modal(app, &th, window, cx)
        }
    };

    let (dialog, anchored_pos) = apply_modal_resize(
        raw_dialog,
        ResizableModal::Active(modal),
        app,
        window,
        &th,
        cx,
    );
    // Keep AnkiPicker overlay above Settings' move/resize handles so it isn't intercepted.
    let dialog = if modal == ActiveModal::Settings {
        dialog.when_some(app.anki_picker.as_ref(), |d, picker| {
            d.child(picker.render(app, &th, window, cx))
        })
    } else {
        dialog
    };

    let block_scrim_dismiss = matches!(modal, ActiveModal::SetupWizard)
        && (matches!(app.wizard.mode, crate::views::wizard::WizardMode::FirstRun)
            || app.wizard.downloads_started);

    Some(
        bind_modal_resize_scrim(
            div()
                .id("modal-scrim")
                .occlude()
                .absolute()
                .inset_0()
                .bg(th.scrim)
                .flex()
                .items_center()
                .justify_center()
                .p(px(24.0)),
            app,
            cx,
        )
        .on_mouse_down(
            gpui::MouseButton::Left,
            cx.listener(|this, _, _, _| {
                this.modal_scrim_down = this.modal_resize_drag.is_none();
            }),
        )
        .on_scroll_wheel(|_, _, cx| {
            cx.stop_propagation();
        })
        .on_click(cx.listener(move |this, _, window, cx| {
            let was_scrim_down = std::mem::take(&mut this.modal_scrim_down);
            if was_scrim_down && !block_scrim_dismiss {
                this.close_active_modal(Some(window), cx);
            }
        }))
        .child(
            dialog
                .when_some(anchored_pos, |d, [x, y]| {
                    d.absolute().left(th.sz(x)).top(th.sz(y))
                })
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

pub(crate) fn setting_row(
    title: impl Into<gpui::SharedString>,
    desc: impl Into<gpui::SharedString>,
    control: impl IntoElement,
    th: &YeduTheme,
) -> Div {
    let desc = desc.into();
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
                .children((!desc.is_empty()).then(|| {
                    div()
                        .w_full()
                        .text_size(th.sz(12.0))
                        .text_color(th.muted)
                        .child(desc)
                })),
        )
        .child(div().flex_none().max_w_full().child(control))
}

/// Stacked setting row for multi-option pill/swatch grids that wrap across
/// multiple lines. Placing a `flex_wrap()` container in a full-width column
/// below the label prevents Taffy from shrinking it to min-content width and
/// overflowing into subsequent rows.
pub(crate) fn setting_block(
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
        Icon::Theme,
    ),
    (None, SettingsPage::Shortcuts, "Shortcuts", Icon::Shortcuts),
    (
        Some("READING & STUDY"),
        SettingsPage::Reading,
        "Reading",
        Icon::Goal,
    ),
    (None, SettingsPage::Reader, "Reader", Icon::Reader),
    (
        None,
        SettingsPage::Dictionary,
        "Dictionary",
        Icon::Dictionary,
    ),
    (None, SettingsPage::Audio, "Read aloud", Icon::ReadAloud),
    (None, SettingsPage::Analysis, "Analysis", Icon::BookAnalysis),
    (None, SettingsPage::Path, "Reading path", Icon::ReadingPath),
    (None, SettingsPage::Comics, "Comics", Icon::Comics),
    (None, SettingsPage::Review, "Review", Icon::Review),
    (
        Some("INTEGRATIONS"),
        SettingsPage::Anki,
        "Anki",
        Icon::Flashcard,
    ),
    #[cfg(feature = "lastingtales")]
    (
        None,
        SettingsPage::LastingTales,
        "LastingTales",
        Icon::Bookmark,
    ),
    (
        Some("APP"),
        SettingsPage::Storage,
        "Storage & models",
        Icon::Storage,
    ),
    (None, SettingsPage::System, "System", Icon::Settings),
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
        .rounded_l(px(CARD_INNER_RADIUS))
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
                    this.clear_synced_armed = false;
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
        SettingsPage::Review => super::review::settings::render(app, th, window, cx),
        SettingsPage::Shortcuts => render_settings_shortcuts(app, th, cx),
        #[cfg(feature = "lastingtales")]
        SettingsPage::LastingTales => {
            crate::lastingtales::render_settings_lastingtales(app, th, cx)
        }
        SettingsPage::Storage => render_settings_storage(app, th, window, cx),
        SettingsPage::System => render_settings_system(app, th, cx),
        SettingsPage::About => render_settings_about(app, th, cx),
    };

    let [w, h] = app.modal_size(ResizableModal::SETTINGS, window, th.ui_scale);
    crate::components::modal_frame_with_rail(
        w,
        h,
        rail.into_any_element(),
        page_title,
        None,
        icon_button("settings-close-x", Icon::Close, false, None, th)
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
}

//! Asks once whether the user wants flashcards: after an update, and in the
//! setup wizard.

use super::parts::{EDGE, dialog, foot, named, small};
use super::settings::new_cards;
use super::today::mascot_picture;
use crate::app::{ActiveModal, SettingsPage, YeduApp};
use crate::components::{ButtonVariant, button, card, icon_button, pill_badge, toggle_switch};
use crate::icons::{Icon, anki_icon, icon};
use crate::review_import::Start;
use crate::theme::YeduTheme;
use gpui::{AnyElement, Context, Div, FontWeight, Window, div, prelude::*, px, rems};
use hanstat_reading_core::lang::Lang;

pub fn render(app: &YeduApp, th: &YeduTheme, cx: &mut Context<YeduApp>) -> Div {
    let close = icon_button("review-offer-close", Icon::Close, false, None, th)
        .on_click(cx.listener(|app, _, window, cx| app.close_active_modal(Some(window), cx)));
    let head = div()
        .flex_none()
        .px(th.sz(EDGE))
        .pt(th.sz(22.0))
        .flex()
        .items_center()
        .gap(th.sz(14.0))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(rems(21.0 / 16.0))
                .font_weight(FontWeight::SEMIBOLD)
                .child("New: flashcards"),
        )
        .child(pill_badge("Experimental", th.mauve, th.mauve_ink, th.dark))
        .child(close);
    let about = div()
        .flex()
        .items_center()
        .gap(th.sz(22.0))
        .px(th.sz(10.0))
        .pt(th.sz(16.0))
        .pb(th.sz(20.0))
        .children(mascot_picture(app, 100.0 * th.ui_scale))
        .child(div().flex_1().min_w_0().text_size(rems(15.0 / 16.0)).child(
            "Remember the words you read, in a few minutes a day. 夜读 shows each card just before you would forget it.",
        ));
    let row = |sign: Icon, name: &'static str, below: &'static str| {
        div()
            .flex()
            .items_center()
            .gap(th.sz(14.0))
            .py(th.sz(11.0))
            .border_t_1()
            .border_color(th.card_border)
            .child(icon(sign, 19.0, false, th.mauve_ink))
            .child(named(name, below, th))
    };
    let buttons = foot("You can change this later in Settings → Review.", th)
        .child(
            button(
                "review-offer-no",
                "Not now",
                None,
                ButtonVariant::Secondary,
                false,
                th,
            )
            .on_click(cx.listener(|app, _, window, cx| {
                app.close_active_modal(Some(window), cx);
                app.push_toast("Flashcards stay off. They are in Settings → Review.", cx);
            })),
        )
        .child(
            button(
                "review-offer-yes",
                "Turn on",
                None,
                ButtonVariant::Primary,
                false,
                th,
            )
            .on_click(cx.listener(|app, _, window, cx| {
                app.close_active_modal(Some(window), cx);
                app.start_review(cx);
            })),
        );
    dialog(560.0, th)
        .child(head)
        .child(
            div()
                .id("review-offer")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .px(th.sz(EDGE))
                .child(about)
                .child(row(
                    Icon::Import,
                    "Bring your Anki decks",
                    "With their dates and history. Anki itself is never changed.",
                ))
                .child(row(
                    Icon::AddCard,
                    "Make cards while you read",
                    "+ in the popup keeps the word with its sentence.",
                )),
        )
        .child(buttons)
}

fn choice(
    sign: AnyElement,
    (name, below): (&'static str, &'static str),
    on: bool,
    switch: impl IntoElement,
    more: Option<Div>,
    th: &YeduTheme,
) -> Div {
    card(th)
        .w_full()
        .min_w_0()
        .p(px(16.0))
        .flex()
        .items_center()
        .gap(px(14.0))
        .when(on, |d| d.border_color(th.mauve))
        .child(div().flex_none().child(sign))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(named(name, below, th))
                .children(more),
        )
        .child(switch)
}

/// Flashcards in the setup wizard: here, in Anki, or both.
pub fn wizard(app: &YeduApp, th: &YeduTheme, window: &Window, cx: &mut Context<YeduApp>) -> Div {
    let on = app.store.settings.review;
    let new = app.review.summary.as_ref().map(|s| s.rules.new);
    let more = on.then(|| {
        let days = new.map(|new| {
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .mr(th.sz(8.0))
                .child(new_cards(app, "wiz-review-new", new, th, window, cx))
                .child(small("new cards a day", th))
        });
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.0))
            .children(days)
            .child(
                button(
                    "wiz-review-bring",
                    "Import Anki decks…",
                    Some(Icon::Import),
                    ButtonVariant::Secondary,
                    false,
                    th,
                )
                .h(th.sz(36.0))
                .on_click(cx.listener(|app, _, _, cx| {
                    app.modal_return = Some(ActiveModal::SetupWizard);
                    app.bring_cards(Start::Ask, cx);
                })),
            )
            .children(
                app.review
                    .problem
                    .as_ref()
                    .map(|why| small(why.clone(), th)),
            )
    });
    let here = choice(
        icon(Icon::Review, 24.0, false, th.mauve_ink).into_any_element(),
        (
            "Review in 夜读",
            "Cards with a daily plan, statistics and a streak, on all your devices. No other app needed.",
        ),
        on,
        toggle_switch("wiz-review", on, th).on_click(cx.listener(|app, _, _, cx| {
            app.switch_review(cx);
        })),
        more,
        th,
    );
    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(14.0))
        .child(here)
        .child(anki(app, "Connect to Anki", th, cx))
}

pub fn anki(app: &YeduApp, name: &'static str, th: &YeduTheme, cx: &mut Context<YeduApp>) -> Div {
    // It is allowed from the start, but on only once there is an Anki.
    let set = &app.dict_engine.config.anki;
    let found = app.anki_info.is_some() || Lang::ALL.iter().any(|l| set.profile(*l).configured());
    let on = app.wizard.anki.unwrap_or(set.enabled && found);
    let more = on.then(|| {
        div().flex().child(
            button(
                "wiz-open-anki",
                "Choose decks and fields…",
                Some(Icon::Settings),
                ButtonVariant::Secondary,
                false,
                th,
            )
            .on_click(cx.listener(|app, _, _, cx| {
                app.modal_return = Some(ActiveModal::SetupWizard);
                app.open_settings(SettingsPage::Anki, cx);
            })),
        )
    });
    choice(
        anki_icon(24.0, th.mauve_ink).into_any_element(),
        (
            name,
            "Send new cards to Anki, and count the words you already learned there.",
        ),
        on,
        toggle_switch("wiz-anki", on, th).on_click(cx.listener(move |app, _, _, cx| {
            app.wizard.anki = Some(!on);
            app.dict_engine.config.anki.enabled = !on;
            app.dict_engine.save_config();
            app.invalidate_popup_anki_cache();
            cx.notify();
        })),
        more,
        th,
    )
}

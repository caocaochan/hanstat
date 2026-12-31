//! What the setup wizard offers to turn on: flashcards here or in Anki, and comics.

use super::parts::{named, small};
use super::settings::new_cards;
use crate::app::{ActiveModal, SettingsPage, YeduApp};
use crate::components::{ButtonVariant, button, card, toggle_switch};
use crate::icons::{Icon, anki_icon, icon};
use crate::review_import::Start;
use crate::theme::YeduTheme;
use gpui::{AnyElement, Context, Div, Window, div, prelude::*, px};
use hanstat_reading_core::lang::Lang;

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
            "Adds a Review tab: cards with a daily plan, statistics and a streak, on all your devices. No other app needed. Experimental.",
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

/// The Comics tab in the setup wizard.
pub fn comics(app: &YeduApp, th: &YeduTheme, cx: &mut Context<YeduApp>) -> Div {
    let on = app.store.settings.comics;
    choice(
        icon(Icon::Comics, 24.0, false, th.mauve_ink).into_any_element(),
        (
            "Comics in 夜读",
            "Adds a Comics tab for CBZ, CBR and folders of pictures, and for comics on the web. Look up words in the picture. Experimental: expect mistakes.",
        ),
        on,
        toggle_switch("wiz-comics", on, th)
            .on_click(cx.listener(|app, _, _, cx| app.switch_comics(cx))),
        None,
        th,
    )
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

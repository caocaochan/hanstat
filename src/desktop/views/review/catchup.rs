//! "Welcome back" dialog after a break: spread waiting cards, do them all,
//! or only today's most urgent.

use super::parts::{EDGE, dialog, foot, named, small};
use super::today::{lasting_short, many, mascot_picture};
use crate::app::YeduApp;
use crate::components::{ButtonVariant, button};
use crate::icons::{Icon, icon};
use crate::store::fmt_int;
use crate::theme::{YeduTheme, with_alpha};
use gpui::{Context, CursorStyle, Div, FontWeight, div, prelude::*, px, rems};
use hanstat_review::catchup::Way;

pub fn render(app: &YeduApp, th: &YeduTheme, cx: &mut Context<YeduApp>) -> Div {
    let Some(state) = app.review.catch_up.as_ref() else {
        return dialog(480.0, th);
    };
    let o = state.offer;
    let selected = state.way;

    let option = |id: &'static str, way: Way, glyph: Icon, title: String, sub: String| {
        let on = selected == way;
        let bg = if on {
            with_alpha(th.mauve, if th.dark { 0.16 } else { 0.10 })
        } else {
            th.card_bg
        };
        let border = if on {
            with_alpha(th.mauve, 0.55)
        } else {
            th.card_border
        };
        let radio = div()
            .size(th.sz(19.0))
            .flex_none()
            .rounded_full()
            .border_2()
            .border_color(if on { th.mauve } else { th.muted })
            .flex()
            .items_center()
            .justify_center()
            .when(on, |d| {
                d.bg(th.mauve)
                    .child(div().size(th.sz(7.0)).rounded_full().bg(th.on_accent))
            });

        div()
            .id(id)
            .w_full()
            .rounded(px(11.0))
            .bg(bg)
            .border_1()
            .border_color(border)
            .px(th.sz(14.0))
            .py(th.sz(12.0))
            .flex()
            .items_center()
            .gap(th.sz(12.0))
            .cursor(CursorStyle::PointingHand)
            .hover(|s| s.border_color(with_alpha(th.mauve, 0.6)))
            .child(icon(
                glyph,
                18.0,
                false,
                if on { th.mauve_ink } else { th.subtext1 },
            ))
            .child(named(title, sub, th))
            .child(radio)
            .on_click(cx.listener(move |app, _, _, cx| {
                if let Some(c) = app.review.catch_up.as_mut() {
                    c.way = way;
                }
                cx.notify();
            }))
    };

    let all_sub = match o.minutes {
        Some(m) => format!("about {}", lasting_short(u64::from(m))),
        None => "everything waiting today".into(),
    };

    dialog(480.0, th)
        .child(
            div()
                .id("catchup-body")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .px(th.sz(EDGE))
                .pt(th.sz(26.0))
                .pb(th.sz(8.0))
                .flex()
                .flex_col()
                .gap(px(12.0))
                .children(
                    mascot_picture(app, 96.0 * th.ui_scale)
                        .map(|m| div().w_full().flex().justify_center().pb(px(4.0)).child(m)),
                )
                .child(
                    div()
                        .text_size(rems(22.0 / 16.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("Welcome back"),
                )
                .child(
                    div()
                        .text_size(rems(14.0 / 16.0))
                        .text_color(th.subtext1)
                        .child(format!(
                            "{} are waiting. You don't have to do them all today.",
                            many(o.waiting, "card")
                        )),
                )
                .child(
                    div()
                        .pt(px(4.0))
                        .flex()
                        .flex_col()
                        .gap(px(10.0))
                        .child(option(
                            "catchup-spread",
                            Way::Spread,
                            Icon::Schedule,
                            format!("Spread them over {}", many(o.days, "day")),
                            format!(
                                "about {} a day, the most urgent first",
                                fmt_int(u64::from(o.a_day))
                            ),
                        ))
                        .child(option(
                            "catchup-all",
                            Way::All,
                            Icon::Backlog,
                            "Do them all now".into(),
                            all_sub,
                        ))
                        .child(option(
                            "catchup-urgent",
                            Way::Urgent,
                            Icon::UntilTomorrow,
                            format!("Only today's most urgent {}", fmt_int(u64::from(o.urgent))),
                            "the rest moves one day on".into(),
                        )),
                )
                .child(small("No new cards until you have caught up.", th).pt(px(4.0))),
        )
        .child(
            foot("", th)
                .child(
                    button(
                        "catchup-not-now",
                        "Not now",
                        None,
                        ButtonVariant::Secondary,
                        false,
                        th,
                    )
                    .h(th.sz(36.0))
                    .on_click(cx.listener(|app, _, _, cx| app.dismiss_catch_up(cx))),
                )
                .child(
                    button(
                        "catchup-start",
                        "Start",
                        None,
                        ButtonVariant::Primary,
                        false,
                        th,
                    )
                    .h(th.sz(36.0))
                    .on_click(cx.listener(|app, _, _, cx| app.confirm_catch_up(cx))),
                ),
        )
}

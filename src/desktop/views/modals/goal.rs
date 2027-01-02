//! The reading goal.

use super::*;

pub(super) fn render_goal_modal(app: &YeduApp, th: &YeduTheme, cx: &mut Context<YeduApp>) -> Div {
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
                .child(kicker("CHARACTERS OR WORDS PER DAY", th.muted))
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
        .flex_wrap()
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
                Some(Icon::Confirm),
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

    let close_btn = icon_button("goal-close", Icon::Close, false, None, th)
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

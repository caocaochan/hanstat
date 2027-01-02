//! "Where should new Chinese cards go?": asked once for each language.

use super::covers::radio;
use crate::app::YeduApp;
use crate::components::{ButtonVariant, button};
use crate::icons::{Icon, icon};
use crate::theme::{YeduTheme, with_alpha};
use gpui::{
    AnyElement, Context, CursorStyle, FontWeight, MouseButton, SharedString, Window, div,
    prelude::*, px, rems,
};
use hanstat_review::make::Goes;

const WIDE: f32 = 306.0;
/// About how high it is, to keep it in the window.
const HIGH: f32 = 290.0;

pub fn panel(app: &YeduApp, window: &Window, cx: &mut Context<YeduApp>) -> Option<AnyElement> {
    let ask = app.review.ask.as_ref()?;
    let theme = crate::views::reader::popup_theme(app);
    let th = &if app.active_lookup.is_some() {
        YeduTheme::for_reader_theme(&theme, app.store.settings.text_scale())
    } else {
        app.theme()
    };
    let lang = ask.card.data.lang;
    let deck = app.dict_engine.config.anki.profile(lang).deck.clone();
    let mut rows = div().flex().flex_col().gap(th.sz(8.0));
    for goes in Goes::ALL {
        let (id, glyph, name, about) = match goes {
            Goes::Yedu => (
                "goes-yedu",
                Icon::Review,
                "夜读",
                Some("Review them here".to_owned()),
            ),
            Goes::Anki => (
                "goes-anki",
                Icon::Flashcard,
                "Anki",
                (!deck.is_empty()).then(|| format!("Deck: {deck}")),
            ),
            Goes::Both => ("goes-both", Icon::BothTargets, "Both", None),
        };
        let on = ask.choice == goes;
        rows = rows.child(
            div()
                .id(id)
                .w_full()
                .px(th.sz(12.0))
                .py(th.sz(9.0))
                .rounded(px(9.0))
                .border_1()
                .border_color(if on { th.mauve } else { th.card_border })
                .when(on, |d| d.bg(with_alpha(th.mauve, 0.14)))
                .when(!on, |d| d.hover(|s| s.bg(th.hover_fill)))
                .cursor(CursorStyle::PointingHand)
                .flex()
                .items_center()
                .gap(th.sz(11.0))
                .child(icon(glyph, 16.0, false, th.text))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .text_size(rems(14.0 / 16.0))
                                .font_weight(FontWeight::MEDIUM)
                                .child(name),
                        )
                        .children(about.map(|a| {
                            div()
                                .text_size(rems(12.0 / 16.0))
                                .text_color(th.muted)
                                .truncate()
                                .child(a)
                        })),
                )
                .child(radio(on, th))
                .on_click(cx.listener(move |app, _, _, cx| {
                    if let Some(ask) = &mut app.review.ask {
                        ask.choice = goes;
                    }
                    cx.notify();
                })),
        );
    }
    let foot = div()
        .flex()
        .items_center()
        .gap(th.sz(12.0))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(rems(12.0 / 16.0))
                .text_color(th.muted)
                .child("Asked once. Change it in Settings."),
        )
        .child(
            button(
                "goes-add",
                "Add card",
                None,
                ButtonVariant::Primary,
                false,
                th,
            )
            .flex_none()
            .on_click(cx.listener(|app, _, _, cx| app.answer_goes(cx))),
        );
    let whole = window.viewport_size();
    let (vw, vh) = (f32::from(whole.width), f32::from(whole.height));
    let w = f32::from(th.sz(WIDE)).min((vw - 20.0).max(240.0));
    let max_h = (vh - 20.0).max(180.0);
    let h = f32::from(th.sz(HIGH)).min(max_h);
    // Beside the popup: its + is at the right edge.
    let (x, y) = match ask.at {
        Some(at) => {
            let (x, y) = (f32::from(at.x), f32::from(at.y));
            let beside = x + 46.0 * th.ui_scale;
            if beside + w + 10.0 <= vw {
                (beside, y - 40.0 * th.ui_scale)
            } else {
                (vw - w - 10.0, y + 26.0 * th.ui_scale)
            }
        }
        None => ((vw - w) / 2.0, (vh - h) * 0.4),
    };
    let shown = div()
        .id("goes-panel")
        .occlude()
        .absolute()
        .left(px(x.clamp(10.0, (vw - w - 10.0).max(10.0))))
        .top(px(y.clamp(10.0, (vh - h - 10.0).max(10.0))))
        .w(px(w))
        .max_h(px(max_h))
        .overflow_y_scroll()
        .p(th.sz(15.0))
        .rounded(px(12.0))
        .bg(th.popover_bg)
        .border_1()
        .border_color(th.popover_border)
        .shadow(th.popover_shadow())
        .font_family(SharedString::from(crate::icons::FONT_UI))
        .text_color(th.text)
        .flex()
        .flex_col()
        .gap(th.sz(12.0))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
        .on_mouse_down_out(cx.listener(|app, _, _, cx| {
            app.close_goes(cx);
        }))
        .child(
            div()
                .text_size(rems(14.5 / 16.0))
                .font_weight(FontWeight::SEMIBOLD)
                .child(format!("Where should new {} cards go?", lang.spec().name)),
        )
        .child(rows)
        .child(foot);
    Some(shown.into_any_element())
}

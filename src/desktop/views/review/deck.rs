//! A deck's options, and the export to Anki.

use super::edit::app_theme;
use super::parts::{
    behind_modal, body, dialog, foot, head, info, kicker, list, named, option, row, rows, slider,
    small, switch, tick, wrong,
};
use crate::components::{
    ButtonVariant, button, segmented_item, segmented_track, two_step_danger_button,
};
use crate::icons::Icon;
use crate::review_deck::{DeckEvent, DeckWindow, Page};
use crate::theme::YeduTheme;
use gpui::{Context, CursorStyle, Div, SharedString, Window, div, prelude::*, px};
use hanstat_reading_core::lang::Lang;
use hanstat_review::bring::{count, size};
use hanstat_review::card::Side;
use hanstat_review::options::Change;
use hanstat_review::rules::Order;

const WIDE: f32 = 640.0;

pub const ORDERS: [(Order, &str); 3] = [
    (Order::Book, "By book first"),
    (Order::Added, "As added"),
    (Order::Random, "Shuffled"),
];

pub fn order_name(order: Order) -> &'static str {
    ORDERS.iter().find(|o| o.0 == order).map_or("", |o| o.1)
}

/// The slider goes from 70 to 97 percent.
pub fn percent_at(retention: f64) -> f32 {
    ((retention * 100.0 - 70.0) / 27.0) as f32
}

pub fn percent_of(at: f32) -> f64 {
    (70.0 + f64::from(at) * 27.0).round() / 100.0
}

type Cx<'a> = Context<'a, DeckWindow>;

impl Render for DeckWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Cx) -> impl IntoElement {
        self.prepare(window);
        let th = app_theme(window, cx);
        let shown = match self.page {
            Page::Options => options(self, &th, window, cx),
            Page::Export => export(self, &th, window, cx),
        };
        let root = div()
            .id("card-deck")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key));
        behind_modal(
            root,
            shown,
            crate::app::ResizableModal::Active(crate::app::ActiveModal::CardDeck),
            &th,
            window,
            cx,
            |_, cx| cx.emit(DeckEvent::Close),
        )
    }
}

fn options(w: &mut DeckWindow, th: &YeduTheme, window: &Window, cx: &mut Cx) -> Div {
    let close = |_: &mut DeckWindow, cx: &mut Cx| cx.emit(DeckEvent::Close);
    let Some(d) = w.deck.clone() else {
        let said = w.said.clone().unwrap_or_default();
        return dialog(WIDE, th)
            .child(head("Deck", said, None, th, window, cx, close).pb(th.sz(24.0)));
    };
    // The language decides fonts, voices and dictionaries.
    let key = SharedString::from("deck-lang");
    let mut visible = w.visible_langs.clone();
    if let Some(cur) = d.lang
        && !visible.contains(&cur)
    {
        visible.push(cur);
    }
    let langs: Vec<Option<Lang>> = [None]
        .into_iter()
        .chain(visible.into_iter().map(Some))
        .collect();
    let name = |l: Option<Lang>| l.map_or("Not set", |l| l.spec().name);
    let all = langs.iter().map(|l| (name(*l).into(), *l == d.lang));
    let open = w.list.as_ref() == Some(&key);
    let lang = list(
        key,
        open,
        name(d.lang),
        all.collect(),
        th,
        cx,
        move |w, n, cx| w.change(Change::Lang(langs[n]), cx),
    );
    let (new, usual) = (d.new, d.new_usual);
    let new = w.new_cards.show("deck-new", new, th, window, cx);
    let key = SharedString::from("deck-order");
    let open = w.list.as_ref() == Some(&key);
    let orders = ORDERS.iter().map(|o| (o.1.into(), o.0 == d.order));
    let order = list(
        key,
        open,
        order_name(d.order),
        orders.collect(),
        th,
        cx,
        |w, n, cx| w.change(Change::Order(ORDERS[n].0), cx),
    );
    let remember = slider(
        "deck-remember",
        percent_at(d.retention),
        th,
        cx,
        |w: &mut DeckWindow, at, cx| {
            let to = percent_of(at);
            if w.deck.as_ref().is_some_and(|d| d.retention != to) {
                w.change(Change::Retention(to), cx);
            }
        },
    );
    let mut sides = segmented_track(th);
    for (side, label) in Side::ALL {
        let on = d.ask == Some(side);
        sides = sides.child(segmented_item(label, label, on, th).on_click(cx.listener(
            move |w, _, _, cx| {
                // Once more: as the cards are made.
                w.change(Change::Ask((!on).then_some(side)), cx);
            },
        )));
    }
    let percent = |r: f64| format!("{}%", (r * 100.0).round());
    let of_all = |same: bool, what: String| match same {
        true => format!("as in all decks: {what}"),
        false => format!("default: {what}"),
    };
    let rows = div()
        .flex()
        .flex_col()
        .child(option(
            "New cards per day",
            format!("default: {usual}, all decks together"),
            new,
            th,
        ))
        .child(option(
            "Order of new cards",
            if d.order == d.order_usual {
                String::new()
            } else {
                format!("default: {}", order_name(d.order_usual).to_lowercase())
            },
            order.w(th.sz(190.0)),
            th,
        ))
        .child(option(
            format!("Remember {}", percent(d.retention)),
            of_all(d.retention == d.retention_usual, percent(d.retention_usual)),
            remember,
            th,
        ))
        .child(option(
            "Question side",
            match d.ask {
                None => "default: as the cards are made",
                Some(_) => "press it again: as the cards are made",
            },
            sides,
            th,
        ))
        .child(option(
            "Sibling cards on different days",
            "",
            switch("deck-apart", d.apart, th, cx, |w, cx| {
                let on = w.deck.as_ref().is_some_and(|d| d.apart);
                w.change(Change::Apart(!on), cx);
            }),
            th,
        ))
        .child(option(
            "Counts as known words",
            "same rules as Anki cards",
            switch("deck-known", d.known, th, cx, |w, cx| {
                let on = w.deck.as_ref().is_some_and(|d| d.known);
                w.change(Change::Known(!on), cx);
            }),
            th,
        ))
        .child(option(
            "Card fonts & sizes",
            if w.typo_overrides > 0 {
                format!(
                    "{} for this deck (on this device)",
                    count(w.typo_overrides as u32, "override")
                )
            } else {
                format!(
                    "inheriting {} defaults (on this device)",
                    hanstat_review::typography::ScriptKey::of(d.lang, false).label()
                )
            },
            button(
                "deck-typo",
                "Customize…",
                Some(Icon::Type),
                ButtonVariant::Secondary,
                false,
                th,
            )
            .on_click(cx.listener({
                let did = d.id;
                let dlang = d.lang;
                move |_, _, _, cx| cx.emit(DeckEvent::Typography(did, dlang))
            })),
            th,
        ))
        .child(option("Language", "", lang.w(th.sz(190.0)), th));
    let paused = d.paused;
    let (label, glyph) = match paused {
        true => ("Resume deck", Icon::Play),
        false => ("Pause deck", Icon::Pause),
    };
    let sure = w.sure;
    let delete = two_step_danger_button(
        "deck-delete",
        "Delete deck",
        "Delete it with its cards?",
        Some(Icon::Delete),
        sure,
        th,
    );
    let look = ButtonVariant::Secondary;
    let bottom = div()
        .flex_none()
        .px(th.sz(super::parts::EDGE))
        .pt(th.sz(14.0))
        .pb(th.sz(22.0))
        .flex()
        .flex_wrap()
        .items_center()
        .gap(th.sz(8.0))
        .child(
            button(
                "deck-export",
                "Export…",
                Some(Icon::Export),
                look,
                false,
                th,
            )
            .h(th.sz(36.0))
            .on_click(cx.listener(|w, _, _, cx| w.show_export(cx))),
        )
        .child(
            button("deck-pause", label, Some(glyph), look, false, th)
                .h(th.sz(36.0))
                .on_click(cx.listener(move |_, _, _, cx| cx.emit(DeckEvent::Pause(!paused)))),
        )
        .child(div().flex_1())
        .child(delete.on_click(cx.listener(move |w, _, _, cx| {
            if sure {
                cx.emit(DeckEvent::Delete);
            } else {
                w.sure = true;
                cx.notify();
            }
        })));
    let mut about = count(d.cards, "card");
    if let Some(lang) = d.lang {
        about += &format!(" · {}", lang.spec().name);
    }
    if d.paused {
        about += " · paused";
    }
    dialog(WIDE, th)
        .child(head(d.name.clone(), about, None, th, window, cx, close))
        .child(
            body("deck-options", th)
                .pt(th.sz(8.0))
                .child(rows)
                .children(w.said.clone().map(|s| wrong(s, th).pt(th.sz(8.0)))),
        )
        .child(bottom)
}

fn export(w: &mut DeckWindow, th: &YeduTheme, window: &Window, cx: &mut Cx) -> Div {
    let mut what = rows(th);
    if let Some(cards) = &w.only_cards {
        what = what.child(
            row("export-selected-cards", true, th)
                .child(tick(true, th))
                .child(named("Selected cards", "from the Cards page", th))
                .child(small(count(cards.len() as u32, "card"), th).flex_none()),
        );
    } else {
        for (i, r) in w.rows.iter().enumerate() {
            let id = r.id;
            what = what.child(
                row(("export-deck", i), i == 0, th)
                    .pl(th.sz(14.0 + 20.0 * r.depth.min(6) as f32))
                    .cursor(CursorStyle::PointingHand)
                    .hover(|s| s.bg(th.hover_fill))
                    .on_click(cx.listener(move |w, _, _, cx| w.toggle(id, cx)))
                    .child(tick(w.chosen.contains(&id), th))
                    .child(named(r.name.clone(), "", th))
                    .child(small(count(r.cards, "card"), th).flex_none()),
            );
        }
    }
    let media = match w.size {
        Some(0) => "there are none".to_owned(),
        Some(n) => size(n),
        None => String::new(),
    };
    let mut options = div()
        .flex()
        .flex_col()
        .child(option(
            "Review history",
            "so Anki knows when each card is due",
            switch("export-schedule", w.schedule, th, cx, |w, cx| {
                w.schedule = !w.schedule;
                cx.notify();
            }),
            th,
        ))
        .child(option(
            "Pictures and audio",
            media,
            switch("export-media", w.media, th, cx, |w, cx| {
                w.media = !w.media;
                cx.notify();
            }),
            th,
        ))
        .child(option(
            "For Anki older than 2.1.50",
            "larger file",
            switch("export-older", w.older, th, cx, |w, cx| {
                w.older = !w.older;
                cx.notify();
            }),
            th,
        ));
    if w.everything() {
        options = options.child(option(
            "Replace the whole collection in Anki",
            "a .colpkg file: Anki then has these cards and no others",
            switch("export-whole", w.whole, th, cx, |w, cx| {
                w.whole = !w.whole;
                cx.notify();
            }),
            th,
        ));
    }
    let known = if w.whole {
        "Opening this file in Anki removes everything Anki has now, and puts these cards with their dates and history in its place."
    } else {
        "Anki adds new cards with their dates. For cards it already has, it takes your text but keeps its own dates and reviews. To take everything back to Anki, choose all decks and replace the whole collection."
    };
    let cards = w.cards();
    let go = button(
        "export-go",
        format!("Export {}", count(cards, "card")),
        Some(Icon::Export),
        ButtonVariant::Primary,
        cards == 0,
        th,
    )
    .h(th.sz(36.0))
    .px(th.sz(16.0));
    let said = match &w.said {
        Some(s) => wrong(s.clone(), th),
        None => div(),
    };
    let close = |_: &mut DeckWindow, cx: &mut Cx| cx.emit(DeckEvent::Close);
    dialog(WIDE, th)
        .child(head(
            "Export to Anki",
            "A file that Anki opens on any device.",
            None,
            th,
            window,
            cx,
            close,
        ))
        .child(
            body("deck-export", th).child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(th.sz(9.0))
                    .child(kicker("WHAT", th))
                    .child(what)
                    .child(options.pt(th.sz(6.0)))
                    .child(div().h(px(2.0)))
                    .child(info(Icon::Info, known, th))
                    .child(info(
                        Icon::Info,
                        "Anki works out its own memory figures from the history. Dates can differ a little.",
                        th,
                    )),
            ),
        )
        .child(
            foot(said, th)
                .child(
                    button(
                        "export-back",
                        "Back",
                        Some(Icon::Back),
                        ButtonVariant::Secondary,
                        false,
                        th,
                    )
                    .h(th.sz(36.0))
                    .px(th.sz(16.0))
                    .on_click(cx.listener(|w, _, _, cx| w.back(cx))),
                )
                .child(go.when(cards > 0, |b| {
                    b.on_click(cx.listener(|w, _, _, cx| w.export(cx)))
                })),
        )
}

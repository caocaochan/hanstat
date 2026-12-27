//! Settings > Review.

use super::deck::{percent_at, percent_of};
use super::parts::{Count, Lists, slider, stepper, switch};
use crate::app::YeduApp;
use crate::components::{
    ButtonVariant, button, card, compact_button, divider_h, inline_banner, kicker, menu_row,
    menu_row_trailing, popover_surface, segmented_item, segmented_track, toggle_switch,
};
use crate::icons::{Icon, icon};
use crate::theme::{YeduTheme, with_alpha};
use crate::views::modals::setting_row;
use gpui::{
    Context, CursorStyle, Div, FontWeight, MouseButton, SharedString, Stateful, Window, deferred,
    div, prelude::*, px, rems,
};
use hanstat_reading_core::lang::Lang;
use hanstat_review::bring::count;
use hanstat_review::make::{Goes, words_deck_name};
use hanstat_review::options::other_limit;
use hanstat_review::own::{Own, TEXT_KINDS};
use hanstat_review::rules::{
    DEFAULT_LEARN_AHEAD, LEARN_AHEAD_STEP, MAX_LEARN_AHEAD, MIN_LEARN_AHEAD, Order, Rules,
};
use hanstat_review::today::Row as DeckRow;

impl Lists for YeduApp {
    fn open(&mut self) -> &mut Option<SharedString> {
        &mut self.review.list
    }
}

type Cx<'a> = Context<'a, YeduApp>;

fn part(title: &'static str, th: &YeduTheme) -> Div {
    card(th).flex().flex_col().child(
        div()
            .px(px(16.0))
            .pt(px(12.0))
            .pb(px(6.0))
            .child(kicker(title, th.muted)),
    )
}

pub fn render(app: &YeduApp, th: &YeduTheme, window: &Window, cx: &mut Cx) -> Div {
    let on = app.store.settings.review;
    let first = card(th).flex().flex_col().child(setting_row(
        "Review (Experimental)",
        "Adds a Review tab with flashcards that come back just before you would forget them. Brings decks from Anki along. It is new: expect mistakes, and parts that still change.",
        toggle_switch("set-review", on, th)
            .on_click(cx.listener(|this, _, _, cx| this.switch_review(cx))),
        th,
    ));
    let page = div().flex().flex_col().gap(px(16.0)).child(first);
    if !on {
        return page;
    }
    if let Some(why) = &app.review.problem {
        return page.child(inline_banner(
            Icon::Warning,
            th.red,
            th.red_ink,
            "Your cards could not be opened",
            why.clone(),
            None,
            th,
        ));
    }
    let Some(rules) = app.review.summary.as_ref().map(|s| s.rules.clone()) else {
        return page;
    };
    if app.review.memory.is_none() {
        cx.spawn(async move |this, cx| {
            let _ = this.update(cx, |app, cx| app.read_memory(0, cx));
        })
        .detach();
    }
    let new = new_cards(app, "set-review-new", rules.new, th, window, cx);
    page.child(every_day(&rules, new, th, cx))
        .child(memory(app, &rules, th, cx))
        .child(answering(app, &rules, th, cx))
        .child(card_appearance(app, th, cx))
        .child(fun(&rules, th, cx))
        .child(popup(app, &rules, th, window, cx))
}

/// New cards a day, here and in the setup wizard.
pub fn new_cards(
    app: &YeduApp,
    id: &'static str,
    now: u32,
    th: &YeduTheme,
    window: &Window,
    cx: &mut Cx,
) -> Div {
    let count = app.review.new_cards.get_or_init(|| {
        Count::new(app.focus_handle.clone(), cx, |app: &mut YeduApp, n, cx| {
            app.change_rules(|r| r.new = n, cx);
            app.read_memory(700, cx);
        })
    });
    count.show(id, now, th, window, cx)
}

fn every_day(rules: &Rules, new: Div, th: &YeduTheme, cx: &mut Cx) -> Div {
    let limit = rules.repeats;
    let repeats = stepper(
        "set-review-repeats",
        limit.map_or("No limit".into(), |n| n.to_string()),
        (other_limit(limit, -1) != limit, limit.is_some()),
        th,
        cx,
        |app: &mut YeduApp, by, cx| {
            app.change_rules(|r| r.repeats = other_limit(r.repeats, by), cx);
        },
    );
    let at = rules.day_starts;
    let starts = stepper(
        "set-review-day",
        format!("{:02}:{:02}", at / 60, at % 60),
        (at >= 30, at < 12 * 60),
        th,
        cx,
        |app: &mut YeduApp, by, cx| {
            app.change_rules(
                |r| r.day_starts = r.day_starts.saturating_add_signed(by as i16 * 30),
                cx,
            );
        },
    );
    let book = switch(
        "set-review-book",
        rules.order == Order::Book,
        th,
        cx,
        |app: &mut YeduApp, cx| {
            app.change_rules(
                |r| {
                    r.order = match r.order {
                        Order::Book => Order::Added,
                        _ => Order::Book,
                    }
                },
                cx,
            );
        },
    );
    part("EVERY DAY", th)
        .child(setting_row(
            "New cards",
            "Per day, all decks together.",
            new,
            th,
        ))
        .child(setting_row(
            "Most repeats per day",
            if limit.is_some() {
                "The rest waits until tomorrow."
            } else {
                "Whatever is due is shown."
            },
            repeats,
            th,
        ))
        .child(setting_row(
            "A new day starts at",
            "Cards you study after midnight still count for the evening.",
            starts,
            th,
        ))
        .child(setting_row(
            "Show cards by book first",
            "Words that come up soon in the book you are reading.",
            book,
            th,
        ))
}

fn memory(app: &YeduApp, rules: &Rules, th: &YeduTheme, cx: &mut Cx) -> Div {
    let known = app.review.memory.as_ref();
    let busy = app.review.memory_busy;
    let work = known.map_or(String::new(), |m| m.work(rules.retention));
    let remember = slider(
        "set-review-remember",
        percent_at(rules.retention),
        th,
        cx,
        |app: &mut YeduApp, at, cx| {
            let to = percent_of(at);
            let now = app.review.summary.as_ref().map(|s| s.rules.retention);
            if now != Some(to) {
                app.change_rules(|r| r.retention = to, cx);
                app.read_memory(700, cx);
            }
        },
    );
    let day = |ms| {
        let at = hanstat::reading_stats::local(ms);
        at.strftime("%-d %b").to_string()
    };
    let fit = known.map_or(String::new(), |m| m.last_fit(day));
    let can = known.is_some_and(|m| m.can_fit()) && !busy;
    let update = button(
        "set-review-fit",
        if busy { "Working…" } else { "Update now" },
        None,
        ButtonVariant::Secondary,
        !can,
        th,
    )
    .when(can, |b| {
        b.on_click(cx.listener(|app, _, _, cx| app.fit_memory(cx)))
    });
    let moved = known.map_or(0, |m| m.moved);
    let move_them = button(
        "set-review-move",
        "Move dates",
        None,
        ButtonVariant::Secondary,
        moved == 0 || busy,
        th,
    )
    .when(moved > 0 && !busy, |b| {
        b.on_click(cx.listener(|app, _, _, cx| app.move_dates(cx)))
    });
    let learn_ahead = rules.learn_ahead.filter(|&m| m > 0);
    let learn_ahead_minutes = learn_ahead.map(|n| {
        stepper(
            "set-review-learn-ahead-min",
            format!("{n} min"),
            (n > MIN_LEARN_AHEAD, n < MAX_LEARN_AHEAD),
            th,
            cx,
            |app: &mut YeduApp, by, cx| {
                app.change_rules(
                    |r| {
                        r.learn_ahead = r.learn_ahead.map(|m| {
                            m.saturating_add_signed(by as i16 * LEARN_AHEAD_STEP as i16)
                                .clamp(MIN_LEARN_AHEAD, MAX_LEARN_AHEAD)
                        });
                    },
                    cx,
                );
            },
        )
    });
    let learn_ahead_control = div()
        .flex()
        .items_center()
        .gap(th.sz(12.0))
        .children(learn_ahead_minutes)
        .child(switch(
            "set-review-learn-ahead",
            learn_ahead.is_some(),
            th,
            cx,
            |app: &mut YeduApp, cx| {
                app.change_rules(
                    |r| {
                        r.learn_ahead = if r.learn_ahead.is_some_and(|m| m > 0) {
                            None
                        } else {
                            Some(DEFAULT_LEARN_AHEAD)
                        };
                    },
                    cx,
                );
            },
        ));
    let learn_ahead_warning = div()
        .px(px(16.0))
        .pb(px(12.0))
        .border_b_1()
        .border_color(with_alpha(th.hairline, 0.55))
        .child(inline_banner(
            Icon::Warning,
            th.yellow,
            th.yellow_ink,
            "Not standard FSRS-7",
            "Showing learning cards before their step has elapsed deviates from official FSRS-7. Answering from short-term working memory weakens spacing and can lead to more lapses the next day. Because FSRS-7 records real elapsed time for same-day reviews, early answers can also skew stability estimates and \"Fit to your memory\" optimization.",
            None,
            th,
        ));
    part("MEMORY", th)
        .child(setting_row(
            format!("Remember {}% of cards", (rules.retention * 100.0).round()),
            work,
            remember,
            th,
        ))
        .child(setting_row("Fit to your memory", fit, update, th))
        .child(setting_row(
            "Move dates by a few days",
            "So that cards learned together don't pile up.",
            switch("set-review-fuzz", rules.fuzz, th, cx, |app: &mut YeduApp, cx| {
                app.change_rules(|r| r.fuzz = !r.fuzz, cx);
                app.read_memory(700, cx);
            }),
            th,
        ))
        .child(
            setting_row(
                "Study learning cards early",
                "Learn ahead: show same-day learning cards early when no other cards are ready.",
                learn_ahead_control,
                th,
            )
            .border_b_0(),
        )
        .child(learn_ahead_warning)
        .child(setting_row(
            "Dates of the cards you have",
            match (known.is_some(), moved) {
                (false, _) => String::new(),
                (true, 0) => "They all fit these settings.".into(),
                (true, n) => format!(
                    "With these settings, {} would come back on another day. Without this, each changes with its next answer.",
                    count(n, "card")
                ),
            },
            move_them,
            th,
        ))
}

fn answering(app: &YeduApp, rules: &Rules, th: &YeduTheme, cx: &mut Cx) -> Div {
    let mut buttons = segmented_track(th);
    for (id, label, four) in [
        ("set-review-two", "Again · Good", false),
        ("set-review-four", "All four", true),
    ] {
        let item = segmented_item(id, label, rules.four == four, th);
        buttons = buttons.child(item.on_click(cx.listener(move |this, _, _, cx| {
            this.change_rules(move |r| r.four = four, cx);
        })));
    }
    let slow = rules.slow;
    let seconds = slow.map(|n| {
        stepper(
            "set-review-seconds",
            format!("{n} s"),
            (n > 5, n < 300),
            th,
            cx,
            |app: &mut YeduApp, by, cx| {
                app.change_rules(
                    |r| r.slow = r.slow.map(|s| s.saturating_add_signed(by as i16 * 5)),
                    cx,
                );
            },
        )
    });
    let slow = div()
        .flex()
        .items_center()
        .gap(th.sz(12.0))
        .children(seconds)
        .child(switch(
            "set-review-slow",
            slow.is_some(),
            th,
            cx,
            |app: &mut YeduApp, cx| {
                app.change_rules(
                    |r| r.slow = if r.slow.is_some() { None } else { Some(30) },
                    cx,
                );
            },
        ));
    let controller_status = app
        .review
        .controller_name
        .as_deref()
        .map(|n| format!("{n} connected"))
        .unwrap_or_else(|| "Answer and navigate with a gamepad.".to_owned());
    let controller_btn = button(
        "set-review-controller",
        "Buttons…",
        Some(Icon::GameController),
        ButtonVariant::Secondary,
        false,
        th,
    )
    .on_click(cx.listener(|app, _, _, cx| app.open_review_controls(cx)));
    part("ANSWERING", th)
        .child(setting_row(
            "Buttons",
            "Again and Good are enough: how long you know a card is worked out from them.",
            buttons,
            th,
        ))
        .child(setting_row(
            "Show the next date on buttons",
            "How long until the card comes back.",
            switch("set-review-dates", rules.dates, th, cx, |app, cx| {
                app.change_rules(|r| r.dates = !r.dates, cx);
            }),
            th,
        ))
        .child(setting_row(
            "Play audio by itself",
            "The word first, then the sentence.",
            switch("set-review-sound", rules.sound, th, cx, |app, cx| {
                app.change_rules(|r| r.sound = !r.sound, cx);
            }),
            th,
        ))
        .child(setting_row(
            "Tell me when I take long",
            "A short note when a card has been on the screen for a while.",
            slow,
            th,
        ))
        .child(setting_row(
            "Fresh sentences",
            "Now and then, another sentence from your books.",
            switch(
                "set-review-fresh",
                rules.fresh_sentences,
                th,
                cx,
                |app, cx| {
                    app.change_rules(|r| r.fresh_sentences = !r.fresh_sentences, cx);
                },
            ),
            th,
        ))
        .child(setting_row(
            "Snap strokes to guide",
            "Straightens each accepted stroke on the writing pad; turn off to keep your own handwriting.",
            switch(
                "set-review-snap-strokes",
                rules.snap_strokes,
                th,
                cx,
                |app, cx| {
                    app.change_rules(|r| r.snap_strokes = !r.snap_strokes, cx);
                },
            ),
            th,
        ))
        .child(setting_row(
            "Writing cards count as known",
            "Off by default so writing practice stays separate from reading knowledge.",
            switch(
                "set-review-writing-known",
                rules.writing_counts_as_known,
                th,
                cx,
                |app, cx| {
                    app.change_rules(
                        |r| r.writing_counts_as_known = !r.writing_counts_as_known,
                        cx,
                    );
                    app.refresh_review_knowledge(cx);
                },
            ),
            th,
        ))
        .child(setting_row(
            "Game controller",
            controller_status,
            controller_btn,
            th,
        ))
}

fn card_appearance(app: &YeduApp, th: &YeduTheme, cx: &mut Cx) -> Div {
    let custom_langs = hanstat_review::typography::ScriptKey::ALL
        .into_iter()
        .filter(|&s| app.review.typography.is_script_modified(s))
        .count();
    let custom_decks = app.review.typography.by_deck.len();
    let summary = match (custom_langs, custom_decks) {
        (0, 0) => "Set individual fonts, weights, and sizes for each part of a card (per device)."
            .to_owned(),
        (l, 0) => format!(
            "Customized for {} · stored on this device.",
            count(l as u32, "language")
        ),
        (0, d) => format!(
            "{} with custom overrides · stored on this device.",
            count(d as u32, "deck")
        ),
        (l, d) => format!(
            "Customized for {} and {} · stored on this device.",
            count(l as u32, "language"),
            count(d as u32, "deck")
        ),
    };
    let open_btn = button(
        "set-review-typo",
        "Customize…",
        Some(Icon::Type),
        ButtonVariant::Secondary,
        false,
        th,
    )
    .on_click(cx.listener(|app, _, _, cx| {
        app.open_card_typography_modal(None, None, cx);
    }));
    part("CARD APPEARANCE", th).child(setting_row("Card fonts & sizes", summary, open_btn, th))
}

fn fun(rules: &Rules, th: &YeduTheme, cx: &mut Cx) -> Div {
    part("FUN", th)
        .child(setting_row(
            "Mascot",
            "Celebrates with you when you finish a round.",
            switch("set-review-mascot", rules.mascot, th, cx, |app, cx| {
                app.change_rules(|r| r.mascot = !r.mascot, cx);
            }),
            th,
        ))
        .child(setting_row(
            "Medals",
            "Milestones for streaks, reviews, and words learned.",
            switch("set-review-medals", rules.medals, th, cx, |app, cx| {
                app.change_rules(|r| r.medals = !r.medals, cx);
            }),
            th,
        ))
        .child(setting_row(
            "Confetti when done",
            "A short burst after your last card. Never shown with reduced motion.",
            switch("set-review-confetti", rules.confetti, th, cx, |app, cx| {
                app.change_rules(|r| r.confetti = !r.confetti, cx);
            }),
            th,
        ))
}

/// What `+` in the reader popup creates: card types, per-language target decks,
/// and (when Anki is set up) where cards go.
fn popup(app: &YeduApp, rules: &Rules, th: &YeduTheme, window: &Window, cx: &mut Cx) -> Div {
    let active_kinds = rules.effective_plus_kinds();
    let mut kind_chips = div().flex().flex_wrap().justify_end().gap(px(6.0));
    for (i, own) in TEXT_KINDS.into_iter().enumerate() {
        let on = active_kinds.contains(&own);
        let glyph = Some(match own {
            Own::Word => Icon::Words,
            Own::Write => Icon::Draw,
            Own::Sides => Icon::CardType,
            Own::Gaps => Icon::MakeCloze,
            Own::Picture => Icon::Picture,
        });
        kind_chips = kind_chips.child(
            compact_button(
                ("set-plus-kind", i),
                own.label(),
                glyph,
                None,
                on,
                false,
                th,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.change_rules(
                    move |r| {
                        let mut list = r.effective_plus_kinds();
                        if let Some(pos) = list.iter().position(|k| *k == own) {
                            // Keep at least one card type selected.
                            if list.len() > 1 {
                                list.remove(pos);
                            }
                        } else {
                            list.push(own);
                        }
                        r.plus_kinds = list;
                    },
                    cx,
                );
            })),
        );
    }

    let mut popup = part("+ IN THE POPUP", th).child(setting_row(
        "Card types to create",
        "Pick one or more types created when you press + in the popup.",
        kind_chips,
        th,
    ));

    let decks: Vec<DeckRow> = app
        .review
        .summary
        .as_ref()
        .map(|s| s.decks.clone())
        .unwrap_or_default();
    let anki = &app.dict_engine.config.anki;

    // Show only studied languages + languages with existing decks / configured target decks / Anki profiles
    // + any language added via "Add language…".
    let studied = &app.store.settings.studied_languages;
    let langs: Vec<Lang> = Lang::ALL
        .into_iter()
        .filter(|&l| {
            studied.contains(&l)
                || (studied.is_empty() && l == app.library_lang)
                || rules.plus_deck(l).is_some()
                || decks.iter().any(|d| d.lang == Some(l))
                || (anki.enabled && anki.profile(l).configured())
                || app.review.plus_deck_langs.contains(&l)
        })
        .collect();
    let remaining: Vec<Lang> = Lang::ALL
        .into_iter()
        .filter(|l| !langs.contains(l))
        .collect();

    for (i, lang) in langs.into_iter().enumerate() {
        let anki_on = anki.enabled && anki.profile(lang).configured();
        let now = app.cards_go(lang);
        let show_yedu_deck = !anki_on || now != Some(Goes::Anki);

        let mut controls = div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_end()
            .gap(px(8.0));
        if show_yedu_deck {
            controls = controls.child(plus_deck_picker(app, lang, rules, &decks, th, window, cx));
        }
        if anki_on {
            let mut track = segmented_track(th);
            for (n, goes) in Goes::ALL.into_iter().enumerate() {
                let label = match goes {
                    Goes::Yedu => "夜读",
                    Goes::Anki => "Anki",
                    Goes::Both => "Both",
                };
                let item =
                    segmented_item(("set-cards-go", i * 3 + n), label, now == Some(goes), th);
                track = track.child(item.on_click(cx.listener(move |this, _, _, cx| {
                    this.set_cards_go(lang, goes, cx);
                })));
            }
            controls = controls.child(track);
        }

        let about = if anki_on && now.is_none() {
            "You will be asked with your next card."
        } else if show_yedu_deck {
            "Deck for new cards added from the popup."
        } else {
            "New cards go to Anki."
        };
        popup = popup.child(setting_row(lang.spec().name, about, controls, th));
    }

    if !remaining.is_empty() {
        let add_key = SharedString::from("set-plus-add-lang");
        let add_open = app.review.list.as_ref() == Some(&add_key);
        let add_btn = div()
            .relative()
            .child(
                button(
                    "set-plus-add-lang-btn",
                    "Add language…",
                    Some(Icon::Add),
                    ButtonVariant::Ghost,
                    false,
                    th,
                )
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.review.plus_new_deck = None;
                    this.review.list = (!add_open).then_some(add_key.clone());
                    cx.notify();
                })),
            )
            .when(add_open, |d| {
                let mut m = popover_surface(th)
                    .id("set-plus-add-lang-menu")
                    .absolute()
                    .bottom(th.sz(38.0))
                    .left_0()
                    .w(th.sz(210.0))
                    .occlude()
                    .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                        this.review.list = None;
                        cx.notify();
                    }));
                for (i, lang) in remaining.into_iter().enumerate() {
                    m = m.child(
                        menu_row(("set-plus-lang-opt", i), lang.spec().name, None, None, th)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if !this.review.plus_deck_langs.contains(&lang) {
                                    this.review.plus_deck_langs.push(lang);
                                }
                                this.review.list = None;
                                cx.notify();
                            })),
                    );
                }
                d.child(deferred(m).with_priority(3))
            });
        popup = popup.child(div().px(px(16.0)).py(px(10.0)).child(add_btn));
    }

    popup
}

fn deck_path(id: i64, decks: &[DeckRow]) -> Option<String> {
    let cur = decks.iter().find(|d| d.id == id)?;
    let mut parts = vec![cur.name.clone()];
    let mut parent_id = cur.parent;
    for _ in 0..16 {
        let Some(pid) = parent_id else { break };
        let Some(parent) = decks.iter().find(|d| d.id == pid) else {
            break;
        };
        parts.push(parent.name.clone());
        parent_id = parent.parent;
    }
    parts.reverse();
    Some(parts.join(" · "))
}

fn plus_deck_picker(
    app: &YeduApp,
    lang: Lang,
    rules: &Rules,
    decks: &[DeckRow],
    th: &YeduTheme,
    window: &Window,
    cx: &mut Cx,
) -> Div {
    let key = SharedString::from(format!("set-plus-deck-{}", lang.tag()));
    let open = app.review.list.as_ref() == Some(&key);
    let chosen_id = rules
        .plus_deck(lang)
        .filter(|id| decks.iter().any(|d| d.id == *id));
    let default_name = words_deck_name(Some(lang));
    let label = chosen_id
        .and_then(|id| deck_path(id, decks))
        .unwrap_or_else(|| default_name.clone());

    let btn = div()
        .id(key.clone())
        .h(th.sz(34.0))
        .px(th.sz(12.0))
        .rounded(px(9.0))
        .bg(th.surface0)
        .border_1()
        .border_color(if open { th.mauve } else { th.card_border })
        .flex()
        .items_center()
        .gap(th.sz(7.0))
        .cursor(CursorStyle::PointingHand)
        .hover(|s| s.bg(th.surface1))
        .text_size(rems(13.0 / 16.0))
        .font_weight(FontWeight::MEDIUM)
        .child(icon(Icon::Decks, 14.0, false, th.text))
        .child(div().max_w(th.sz(210.0)).truncate().child(label))
        .child(icon(Icon::Expand, 11.0, false, th.subtext1))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(cx.listener(move |this, _, _, cx| {
            this.review.plus_new_deck = None;
            this.review.list = (!open).then_some(key.clone());
            cx.notify();
        }));

    let menu = open.then(|| {
        gpui::anchored()
            .anchor(gpui::Corner::TopRight)
            .snap_to_window_with_margin(px(8.0))
            .child(
                deferred(plus_deck_menu(
                    app,
                    lang,
                    chosen_id,
                    default_name,
                    decks,
                    th,
                    window,
                    cx,
                ))
                .with_priority(3),
            )
    });
    div().relative().flex_none().child(btn).children(menu)
}

#[allow(clippy::too_many_arguments)]
fn plus_deck_menu(
    app: &YeduApp,
    lang: Lang,
    chosen_id: Option<i64>,
    default_name: String,
    decks: &[DeckRow],
    th: &YeduTheme,
    window: &Window,
    cx: &mut Cx,
) -> Stateful<Div> {
    let mut list = div()
        .id(SharedString::from(format!(
            "set-plus-decks-scroll-{}",
            lang.tag()
        )))
        .max_h(th.sz(260.0))
        .overflow_y_scroll()
        .flex()
        .flex_col();
    list = list.child(
        menu_row_trailing(
            SharedString::from(format!("set-plus-default-{}", lang.tag())),
            format!("Default ({default_name})"),
            None,
            chosen_id.is_none().then_some(Icon::Confirm),
            th,
        )
        .on_click(cx.listener(move |this, _, _, cx| {
            this.set_plus_deck(lang, None, cx);
        })),
    );
    if !decks.is_empty() {
        list = list.child(divider_h(th));
    }
    for d in decks {
        let did = d.id;
        let on = chosen_id == Some(did);
        list = list.child(
            menu_row_trailing(
                SharedString::from(format!("set-plus-opt-{}-{did}", lang.tag())),
                d.name.clone(),
                None,
                on.then_some(Icon::Confirm),
                th,
            )
            .pl(th.sz(10.0 + 14.0 * d.depth.min(6) as f32))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.set_plus_deck(lang, Some(did), cx);
            })),
        );
    }

    let new_row = match &app.review.plus_new_deck {
        Some((l, input)) if *l == lang => div()
            .p(px(4.0))
            .child(app.field(input, window, cx))
            .into_any_element(),
        _ => menu_row(
            SharedString::from(format!("set-plus-new-{}", lang.tag())),
            "New deck…",
            Some(Icon::Add),
            None,
            th,
        )
        .on_click(cx.listener(move |this, _, window, cx| {
            cx.stop_propagation();
            this.start_new_plus_deck(lang, window, cx);
        }))
        .into_any_element(),
    };

    popover_surface(th)
        .id(SharedString::from(format!(
            "set-plus-deck-menu-{}",
            lang.tag()
        )))
        .mt(px(4.0))
        .w(th.sz(280.0))
        .occlude()
        .on_mouse_down_out(cx.listener(|this, _, _, cx| {
            this.review.list = None;
            this.review.plus_new_deck = None;
            cx.notify();
        }))
        .child(list)
        .child(divider_h(th))
        .child(new_row)
}

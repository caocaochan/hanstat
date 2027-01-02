//! Review > Today: what waits, the decks, and the days.

use crate::app::YeduApp;
use crate::charts::progress_ring;
use crate::components::{
    ButtonVariant, button, card, compact_button, divider_h, icon_button, inline_banner, menu_row,
    menu_row_trailing, pill_badge, placeholder_message, popover_surface, progress_bar, rich_tip,
    segmented_item, segmented_track, tip, two_step_danger_button,
};
use crate::icons::{Icon, icon};
use crate::mascot;
use crate::review_deck::Page as DeckPage;
use crate::review_import::Start;
use crate::review_tab::{Menu, Page};
use crate::store::fmt_int;
use crate::theme::{YeduTheme, with_alpha};
use gpui::{
    Context, CursorStyle, Div, FontWeight, Hsla, SharedString, Stateful, Window, deferred, div,
    prelude::*, px, relative, rems,
};
use hanstat_review::store::now_ms;
use hanstat_review::study::What;
use hanstat_review::today::{Brief, Day, Next, Row, Summary};

/// The widest the page gets, before the user's text size.
const WIDEST: f32 = 1284.0;
const EDGE: f32 = 32.0;

/// `1 card`, `1,284 cards`.
pub fn many(n: u32, one: &str) -> String {
    let s = if n == 1 { "" } else { "s" };
    format!("{} {one}{s}", fmt_int(u64::from(n)))
}

/// `9 minutes`, `16 hours`.
pub fn lasting(minutes: u32) -> String {
    match minutes {
        0..120 => many(minutes, "minute"),
        _ => many((minutes + 30) / 60, "hour"),
    }
}

/// `9 min`, `16 h`.
pub fn lasting_short(minutes: u64) -> String {
    match minutes {
        0..120 => format!("{minutes} min"),
        _ => format!("{} h", (minutes + 30) / 60),
    }
}

/// How many cards wait, on the button of the tab.
pub fn badge(n: u32, th: &YeduTheme) -> Div {
    let text = if n > 999 {
        "999+".to_owned()
    } else {
        n.to_string()
    };
    div()
        .px(th.sz(6.0))
        .h(th.sz(17.0))
        .flex()
        .items_center()
        .rounded_full()
        .bg(th.mauve)
        .text_color(th.on_accent)
        .text_size(rems(11.0 / 16.0))
        .font_weight(FontWeight::SEMIBOLD)
        .child(text)
}

/// `Thursday, 10 December`.
pub fn date(day: i32) -> String {
    let date = jiff::civil::date(1970, 1, 1);
    let date = date.checked_add(jiff::Span::new().days(i64::from(day)));
    date.map_or(String::new(), |d| {
        let year = hanstat::reading_stats::local_now().year() != d.year();
        let how = if year { "%A, %-d %B %Y" } else { "%A, %-d %B" };
        d.strftime(how).to_string()
    })
}

/// `21:20`.
pub fn clock(ms: i64) -> String {
    let at = hanstat::reading_stats::local(ms);
    at.strftime("%H:%M").to_string()
}

/// The mascot as large as `height`, if the user has one.
pub fn mascot_picture(app: &YeduApp, height: f32) -> Option<Div> {
    let settings = &app.store.settings;
    if !settings.mascot {
        return None;
    }
    let night = mascot::is_night_now(settings);
    Some(
        div()
            .flex_none()
            .child(mascot::preview(settings.mascot_design, night, height)),
    )
}

fn title(text: impl Into<SharedString>, th: &YeduTheme) -> Div {
    div()
        .text_size(rems(26.0 / 16.0))
        .line_height(th.sz(34.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(th.text)
        .child(text.into())
}

fn heading(text: &'static str, th: &YeduTheme) -> Div {
    div()
        .text_size(rems(1.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(th.text)
        .child(text)
}

fn small(text: impl Into<SharedString>, color: Hsla) -> Div {
    div()
        .text_size(rems(13.0 / 16.0))
        .text_color(color)
        .child(text.into())
}

pub fn render(app: &mut YeduApp, window: &mut Window, cx: &mut Context<YeduApp>) -> Stateful<Div> {
    let th = app.theme();
    let room = f32::from(window.viewport_size().width) - 2.0 * EDGE;
    let width = room.min(WIDEST * th.ui_scale);
    let page = div()
        .id("review-scroll")
        .flex_1()
        .min_h_0()
        .w_full()
        .overflow_y_scroll()
        .px(px(EDGE))
        .py(px(28.0));
    let col = div().w(px(width)).mx_auto().flex().flex_col().gap(px(20.0));

    let Some(summary) = app.review.summary.clone() else {
        let col = col.child(title("Review", &th));
        let problem = app.review.problem.clone();
        return page.child(col.children(problem.map(|why| broken(why, &th, cx))));
    };
    if let Some(day) = app.review.day.clone() {
        return page.child(col.children(one_day(&day, &th, cx)));
    }
    if summary.cards == 0 {
        return page.child(first_visit(app, col, &th, cx));
    }
    if app.review.page == Page::Cards {
        let cards_w = room.min(1440.0 * th.ui_scale);
        return div()
            .id("review-cards-shell")
            .flex_1()
            .min_h_0()
            .w_full()
            .px(px(EDGE))
            .py(px(24.0))
            .child(
                div()
                    .w(px(cards_w))
                    .h_full()
                    .mx_auto()
                    .child(super::cards::render(app, cards_w, window, cx)),
            );
    }
    if app.review.page == Page::Statistics {
        return page.child(col.child(super::statistics::render(app, width, cx)));
    }
    let col = col.child(header(app, &th, cx));
    let wide = width >= 900.0 * th.ui_scale;
    let col = col
        .child(
            div()
                .w_full()
                .flex()
                .when(!wide, Div::flex_col)
                .gap(px(18.0))
                .child(waiting(app, &summary, &th, cx))
                .child(so_far(&summary, wide, &th)),
        )
        .child(decks(app, &summary, width, &th, window, cx))
        .child(activity(&summary, width, &th, cx));
    page.child(col)
}

fn broken(why: String, th: &YeduTheme, cx: &mut Context<YeduApp>) -> Div {
    let again = button(
        "review-again-open",
        "Try again",
        Some(Icon::Refresh),
        ButtonVariant::Secondary,
        false,
        th,
    )
    .on_click(cx.listener(|app, _, _, cx| {
        app.review.problem = None;
        app.open_review(cx);
        app.refresh_review(cx);
        cx.notify();
    }));
    placeholder_message(
        Icon::Warning,
        "Your cards could not be opened",
        why,
        Some(again.into_any_element()),
        th,
    )
}

pub(super) fn header_tabs(app: &YeduApp, th: &YeduTheme, cx: &mut Context<YeduApp>) -> Div {
    let mut pages = segmented_track(th);
    for (id, label, page) in [
        ("review-today", "Today", Page::Today),
        ("review-cards", "Cards", Page::Cards),
        ("review-stats", "Statistics", Page::Statistics),
    ] {
        let item = segmented_item(id, label, app.review.page == page, th);
        pages = pages.child(item.on_click(cx.listener(move |app, _, _, cx| match page {
            Page::Today => {
                app.review.page = Page::Today;
                cx.notify();
            }
            Page::Cards => app.open_cards_page(cx),
            Page::Statistics => app.open_stats_page(cx),
        })));
    }
    div()
        .flex()
        .items_center()
        .gap(px(18.0))
        .child(title("Review", th))
        .child(pages)
}

fn header(app: &YeduApp, th: &YeduTheme, cx: &mut Context<YeduApp>) -> Div {
    div()
        .w_full()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(18.0))
        .child(header_tabs(app, th, cx))
        .child(div().flex_1())
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(10.0))
                .child(import_button(app, "Import…", ButtonVariant::Ghost, th, cx))
                .child(new_card_button(th, cx)),
        )
}

pub(super) fn new_card_button(th: &YeduTheme, cx: &mut Context<YeduApp>) -> Stateful<Div> {
    new_card(th, cx)
}

fn import_button(
    app: &YeduApp,
    label: &'static str,
    look: ButtonVariant,
    th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> Stateful<Div> {
    use hanstat_review::bring::Now;
    // What goes on without its window can be looked at here.
    let label = match &app.review.run {
        Some(Now::Running(p)) => format!("{} {}%", p.title, (p.part * 100.0) as u32),
        Some(Now::Finished(f)) if !f.undone => f.title.clone(),
        _ => label.to_owned(),
    };
    let glyph = (look == ButtonVariant::Ghost).then_some(Icon::Import);
    button("review-import", label, glyph, look, false, th)
        .on_click(cx.listener(|app, _, _, cx| app.bring_cards(Start::Ask, cx)))
}

fn new_card(th: &YeduTheme, cx: &mut Context<YeduApp>) -> Stateful<Div> {
    button(
        "review-new",
        "New card",
        Some(Icon::AddCard),
        ButtonVariant::Secondary,
        false,
        th,
    )
    .on_click(cx.listener(|app, _, _, cx| app.new_card(cx)))
}

// ------------------------------------------------------------ first visit

fn first_visit(app: &YeduApp, col: Div, th: &YeduTheme, cx: &mut Context<YeduApp>) -> Div {
    let choice = |glyph, name: &'static str, what: &'static str, go: Stateful<Div>| {
        card(th)
            .w(th.sz(300.0))
            .p(th.sz(24.0))
            .flex()
            .flex_col()
            .items_center()
            .gap(th.sz(12.0))
            .text_center()
            .child(icon(glyph, 26.0, false, th.mauve_ink))
            .child(heading(name, th))
            .child(
                div()
                    .flex_1()
                    .text_size(rems(13.0 / 16.0))
                    .line_height(rems(20.0 / 16.0))
                    .text_color(th.muted)
                    .child(what),
            )
            .child(go)
    };
    let book = button(
        "review-book",
        "Choose a book",
        None,
        ButtonVariant::Secondary,
        false,
        th,
    )
    .on_click(cx.listener(|app, _, _, cx| app.open_chapter_prepare_from_hero(cx)));
    let new = button(
        "review-new",
        "New card",
        None,
        ButtonVariant::Secondary,
        false,
        th,
    )
    .on_click(cx.listener(|app, _, _, cx| app.new_card(cx)));
    let import = import_button(app, "Import…", ButtonVariant::Primary, th, cx);
    col.child(title("Review", th)).child(
        div()
            .w_full()
            .pt(th.sz(24.0))
            .flex()
            .flex_col()
            .items_center()
            .gap(th.sz(16.0))
            .children(mascot_picture(app, 156.0 * th.ui_scale))
            .child(
                div()
                    .text_size(rems(21.0 / 16.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Remember the words you read"),
            )
            .child(
                div()
                    .text_color(th.subtext1)
                    .text_size(rems(14.5 / 16.0))
                    .text_center()
                    .child(
                        "A few minutes a day. 夜读 shows each card just before you would forget it.",
                    ),
            )
            .child(
                div()
                    .pt(th.sz(18.0))
                    .flex()
                    .flex_wrap()
                    .justify_center()
                    .gap(th.sz(20.0))
                    .child(choice(
                        Icon::Import,
                        "Bring your Anki decks",
                        "Decks and collections as .apkg or .colpkg. Your schedule and history come along.",
                        import,
                    ))
                    .child(choice(
                        Icon::Reader,
                        "Start from a book",
                        "Make cards for the unknown words you will meet next.",
                        book,
                    ))
                    .child(choice(
                        Icon::AddCard,
                        "Start small",
                        "Press + on any word while reading, or write a card yourself.",
                        new,
                    )),
            )
            .child(
                small(
                    "Your cards stay on your own devices. Anki itself is never changed.",
                    th.muted,
                )
                .pt(th.sz(16.0)),
            ),
    )
}

// ------------------------------------------------------------ what waits

/// `10 new   3 learning   25 to repeat`.
fn numbers(s: &Summary, th: &YeduTheme) -> Div {
    let c = s.counts;
    let part = |n: u32, what: &'static str, color: Hsla| {
        div()
            .flex()
            .items_baseline()
            .gap(px(5.0))
            .child(
                div()
                    .text_size(rems(17.0 / 16.0))
                    .line_height(rems(22.0 / 16.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(color)
                    .child(fmt_int(u64::from(n))),
            )
            .child(
                div()
                    .text_size(rems(14.0 / 16.0))
                    .line_height(rems(22.0 / 16.0))
                    .text_color(th.subtext1)
                    .child(what),
            )
    };
    div()
        .flex()
        .flex_wrap()
        .gap(px(18.0))
        .child(part(c.new, "new", th.blue_ink))
        .child(part(c.learning, "learning", th.yellow_ink))
        .child(part(c.repeats, "to repeat", th.green_ink))
}

/// When there is something to do again.
pub fn next_time(s: &Summary) -> Option<String> {
    Some(match s.next? {
        Next::At(ms) => format!("The next card comes back at {}.", clock(ms)),
        Next::In(1) => {
            let minutes = s.minutes(s.tomorrow);
            let minutes = minutes.map(|m| format!(", about {}", lasting(m)));
            let cards = many(s.tomorrow.max(1), "card");
            format!("Tomorrow: {cards}{}.", minutes.unwrap_or_default())
        }
        Next::In(days) => format!("The next cards come on {}.", date(s.day + days)),
    })
}

fn waiting(app: &YeduApp, s: &Summary, th: &YeduTheme, cx: &mut Context<YeduApp>) -> Div {
    let all = s.counts.all();
    let mut left = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .items_start()
        .gap(th.sz(10.0));
    let head = if all > 0 {
        many(all, "card")
    } else if matches!(s.next, Some(Next::At(_))) {
        "Done for now".to_owned()
    } else {
        "Done for today".to_owned()
    };
    left = left.child(
        div()
            .text_size(rems(32.0 / 16.0))
            .line_height(rems(40.0 / 16.0))
            .font_weight(FontWeight::SEMIBOLD)
            .child(head),
    );
    let line = if all == 0 {
        next_time(s)
    } else {
        s.minutes(all).map(|m| {
            let end = clock(now_ms() + i64::from(m) * 60_000);
            match m {
                0..120 => format!("About {} · finished by {end}", lasting(m)),
                _ => format!("About {}", lasting(m)),
            }
        })
    };
    left = left.children(line.map(|l| {
        div()
            .text_size(rems(14.5 / 16.0))
            .text_color(th.subtext1)
            .child(l)
    }));
    let catching_up = s.rules.no_new_before.is_some_and(|until| until > s.day);
    let mut buttons = div().pt(th.sz(4.0)).flex().flex_wrap().gap(px(10.0));
    if all > 0 {
        left = left.child(numbers(s, th));
        if catching_up {
            left = left.child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.0))
                    .child(small("No new cards while catching up.", th.muted))
                    .child(
                        compact_button(
                            "review-new-again",
                            "Bring them back",
                            None,
                            None,
                            false,
                            false,
                            th,
                        )
                        .on_click(cx.listener(|app, _, _, cx| app.new_cards_again(cx))),
                    ),
            );
        } else if s.behind {
            left = left.child(small(
                "New cards wait until fewer repeats are left.",
                th.muted,
            ));
        }
        buttons = buttons
            .child(
                button(
                    "review-start",
                    "Start review",
                    Some(Icon::Play),
                    ButtonVariant::Primary,
                    false,
                    th,
                )
                .h(th.sz(40.0))
                .px(th.sz(18.0))
                .tooltip(tip("Start review (Enter)", th.dark))
                .on_click(cx.listener(|app, _, _, cx| app.study(What::All, cx))),
            )
            .child(
                button(
                    "review-choose",
                    "Choose cards",
                    None,
                    ButtonVariant::Secondary,
                    false,
                    th,
                )
                .h(th.sz(40.0))
                .px(th.sz(16.0))
                .on_click(cx.listener(|app, _, _, cx| app.open_choose_cards(cx))),
            );
    } else {
        if catching_up {
            left = left.child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.0))
                    .child(small("No new cards while catching up.", th.muted))
                    .child(
                        compact_button(
                            "review-new-again-done",
                            "Bring them back",
                            None,
                            None,
                            false,
                            false,
                            th,
                        )
                        .on_click(cx.listener(|app, _, _, cx| app.new_cards_again(cx))),
                    ),
            );
        }
        if s.next.is_some() {
            buttons = buttons.child(
                button(
                    "review-ahead",
                    "Get ahead",
                    None,
                    ButtonVariant::Secondary,
                    false,
                    th,
                )
                .h(th.sz(40.0))
                .on_click(cx.listener(|app, _, _, cx| app.study(What::Ahead, cx))),
            );
        }
        if s.new_left() > 0 {
            buttons = buttons.child(more_new(th, cx));
        }
        buttons = buttons.child(
            button(
                "review-choose-done",
                "Choose cards",
                None,
                ButtonVariant::Secondary,
                false,
                th,
            )
            .h(th.sz(40.0))
            .on_click(cx.listener(|app, _, _, cx| app.open_choose_cards(cx))),
        );
    }
    let mascot = mascot_picture(app, 136.0 * th.ui_scale);
    card(th)
        .flex_1()
        .min_w_0()
        .p(th.sz(24.0))
        .flex()
        .items_center()
        .gap(th.sz(20.0))
        .child(left.child(buttons))
        .children(mascot.map(|m| m.pr(th.sz(24.0))))
}

pub fn more_new(th: &YeduTheme, cx: &mut Context<YeduApp>) -> Stateful<Div> {
    button(
        "review-more-new",
        "10 more new cards",
        None,
        ButtonVariant::Secondary,
        false,
        th,
    )
    .h(th.sz(40.0))
    .on_click(cx.listener(|app, _, _, cx| app.more_new_cards(cx)))
}

/// `46-day streak`, how much was remembered, the time.
fn so_far(s: &Summary, wide: bool, th: &YeduTheme) -> Div {
    let all = s.done + s.counts.all();
    let part = s.done as f32 / all.max(1) as f32;
    let middle = div()
        .flex()
        .flex_col()
        .items_center()
        .child(
            div()
                .text_size(rems(21.0 / 16.0))
                .line_height(rems(26.0 / 16.0))
                .font_weight(FontWeight::SEMIBOLD)
                .child(fmt_int(u64::from(s.done))),
        )
        .child(small(format!("of {}", fmt_int(u64::from(all))), th.muted).text_size(rems(0.75)));
    let track = with_alpha(th.surface1, 0.8);
    let side = 88.0 * th.ui_scale;
    let ring = progress_ring(part, side, 7.0 * th.ui_scale, th.mauve, track, middle);
    let row = |what: &'static str, value: String| {
        div()
            .w_full()
            .flex()
            .justify_between()
            .gap(px(12.0))
            .text_size(rems(14.0 / 16.0))
            .child(div().text_color(th.subtext1).child(what))
            .child(div().font_weight(FontWeight::SEMIBOLD).child(value))
    };
    let streak = match s.streak {
        0 => "No streak yet".to_owned(),
        n => format!("{}-day streak", fmt_int(u64::from(n))),
    };
    let remembered = s.remembered.map(|r| format!("{:.1}%", r * 100.0));
    let time = (s.took_ms + 30_000) / 60_000;
    let time = if s.took_ms > 0 { time.max(1) } else { 0 };
    card(th)
        .when(wide, |d| d.w(th.sz(350.0)).flex_none())
        .px(th.sz(20.0))
        .py(th.sz(22.0))
        .flex()
        .flex_col()
        .gap(th.sz(14.0))
        .child(
            div()
                .flex()
                .items_center()
                .gap(th.sz(18.0))
                .child(ring)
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
                                .text_size(rems(1.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(icon(Icon::Streak, 17.0, false, th.subtext1))
                                .child(streak),
                        )
                        .when(s.best > 0, |d| {
                            d.child(small(format!("Best: {}", many(s.best, "day")), th.muted))
                        }),
                ),
        )
        .children(remembered.map(|r| row("Remembered this month", r)))
        .child(row("Time today", lasting_short(time)))
}

// ----------------------------------------------------------------- decks

const COLUMN: f32 = 74.0;

fn decks(
    app: &YeduApp,
    s: &Summary,
    width: f32,
    th: &YeduTheme,
    window: &mut Window,
    cx: &mut Context<YeduApp>,
) -> Div {
    let bar = width >= 760.0 * th.ui_scale;
    let column = |what: &'static str| small(what, th.muted).w(th.sz(COLUMN)).text_center();
    let head = div()
        .w_full()
        .flex()
        .items_center()
        .pr(th.sz(58.0))
        .child(heading("Decks", th))
        .child(div().flex_1())
        .child(column("New"))
        .child(column("Learning"))
        .child(column("Repeat"));
    // Its menus stick out: no clipping, unlike `card`.
    let mut list = div()
        .w_full()
        .rounded(px(14.0))
        .border_1()
        .border_color(th.card_border)
        .bg(th.card_bg)
        .flex()
        .flex_col();
    for (i, row) in s.shown().enumerate() {
        let mut line = deck(app, row, bar, th, window, cx);
        if i > 0 {
            line = line.border_t_1().border_color(th.hairline);
        }
        list = list.child(line);
    }
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(head)
        .child(list)
}

fn deck(
    app: &YeduApp,
    r: &Row,
    bar: bool,
    th: &YeduTheme,
    window: &mut Window,
    cx: &mut Context<YeduApp>,
) -> Div {
    let id = r.id;
    let key = |what: &str| SharedString::from(format!("deck-{what}-{id}"));
    let quiet = r.paused || r.counts.all() == 0;
    let mut about = many(r.cards, "card");
    if r.paused {
        about += " · paused";
    } else if quiet && r.cards > 0 {
        about += " · done for today";
    }
    let fold = div()
        .id(key("fold"))
        .size(th.sz(26.0))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(7.0))
        .when(r.inside, |d| {
            let open = r.open;
            let glyph = if open { Icon::Expand } else { Icon::Next };
            d.child(icon(glyph, 13.0, false, th.subtext1))
                .hover(|s| s.bg(th.hover_fill))
                .cursor(CursorStyle::PointingHand)
                .on_click(cx.listener(move |app, _, _, cx| {
                    cx.stop_propagation();
                    app.fold_deck(id, !open, cx);
                }))
        });
    let rename = app.review.rename.as_ref().filter(|n| n.0 == id);
    let name = match rename {
        Some((_, input)) => div().child(app.field(input, window, cx)),
        None => div()
            .truncate()
            .text_size(rems(15.0 / 16.0))
            .font_weight(FontWeight::SEMIBOLD)
            .child(r.name.clone()),
    };
    let name = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(1.0))
        .child(name)
        .child(small(about, th.muted));
    let count = |n: u32, color: Hsla| {
        div()
            .w(th.sz(COLUMN))
            .flex_none()
            .text_center()
            .text_size(rems(1.0))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(color)
            .child(fmt_int(u64::from(n)))
    };
    let body = div()
        .id(key("row"))
        .flex_1()
        .min_w_0()
        .flex()
        .items_center()
        .gap(th.sz(8.0))
        .py(th.sz(10.0))
        .pl(th.sz(10.0 + 22.0 * r.depth.min(8) as f32))
        .when(quiet, |d| d.opacity(0.62))
        .child(fold)
        .child(name)
        .when(bar, |d| d.child(state_bar(r, th)))
        .child(count(r.counts.new, th.blue_ink))
        .child(count(r.counts.learning, th.yellow_ink))
        .child(count(r.counts.repeats, th.green_ink))
        .when(!quiet && rename.is_none(), |d| {
            d.cursor(CursorStyle::PointingHand)
                .hover(|s| s.bg(th.hover_fill))
                .on_click(cx.listener(move |app, _, _, cx| {
                    if app.review.menu.is_none() {
                        app.study(What::Deck(id), cx);
                    }
                }))
        });
    let open = matches!(
        app.review.menu,
        Some(Menu::Deck(d) | Menu::Move(d) | Menu::PlusLang(d) | Menu::Delete(d)) if d == id
    );
    let more = div()
        .relative()
        .flex_none()
        .w(th.sz(50.0))
        .flex()
        .items_center()
        .justify_center()
        .child(
            icon_button(key("more"), Icon::More, open, None, th)
                // Over the open menu it would take the first click.
                .when(!open, |d| {
                    d.tooltip(tip(format!("More for {}", r.name), th.dark))
                })
                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |app, _, _, cx| {
                    app.review.menu = (!open).then_some(Menu::Deck(id));
                    cx.notify();
                })),
        )
        .when(open, |d| {
            d.child(deferred(deck_menu(app, r, th, cx)).with_priority(2))
        });
    div().w_full().flex().items_center().child(body).child(more)
}

/// Known for long, for shorter, just begun, and not begun.
fn state_bar(r: &Row, th: &YeduTheme) -> Div {
    let all = r.cards.max(1) as f32;
    let part = |n: u32, color: Hsla| div().h_full().w(relative(n as f32 / all)).bg(color);
    div().flex_none().w(th.sz(180.0)).mr(th.sz(18.0)).child(
        div()
            .w_full()
            .h(th.sz(6.0))
            .rounded_full()
            .overflow_hidden()
            .bg(with_alpha(th.surface1, 0.8))
            .flex()
            .child(part(r.mature, th.green))
            .child(part(r.young, th.teal))
            .child(part(r.learning, th.yellow)),
    )
}

fn deck_menu(app: &YeduApp, r: &Row, th: &YeduTheme, cx: &mut Context<YeduApp>) -> Stateful<Div> {
    let id = r.id;
    let mut menu = popover_surface(th)
        .id("deck-menu")
        .absolute()
        .top(th.sz(44.0))
        .right(th.sz(8.0))
        .w(th.sz(250.0))
        .occlude()
        .on_mouse_down_out(cx.listener(|app, _, _, cx| {
            app.review.menu = None;
            cx.notify();
        }));
    match app.review.menu {
        Some(Menu::Move(_)) => {
            let rows: Vec<Row> = (app.review.summary.iter())
                .flat_map(|s| s.decks.iter().cloned())
                .collect();
            menu = menu
                .max_h(th.sz(320.0))
                .overflow_y_scroll()
                .child(small("Move into", th.muted).px(px(10.0)).py(px(6.0)));
            let top = menu_row("deck-to-top", "No other deck", None, None, th);
            if r.parent.is_some() {
                menu = menu.child(top.on_click(cx.listener(move |app, _, _, cx| {
                    app.set_deck("Move deck", id, |d| d.parent = None, cx);
                })));
            }
            // Not into itself, or anything inside it.
            let mut inside = vec![id];
            for to in rows {
                if to.parent.is_some_and(|p| inside.contains(&p)) {
                    inside.push(to.id);
                }
                if inside.contains(&to.id) || r.parent == Some(to.id) {
                    continue;
                }
                let key = SharedString::from(format!("deck-to-{}", to.id));
                let row = menu_row(key, to.name.clone(), None, None, th);
                menu = menu.child(
                    row.pl(th.sz(10.0 + 14.0 * to.depth.min(8) as f32))
                        .on_click(cx.listener(move |app, _, _, cx| {
                            app.set_deck("Move deck", id, move |d| d.parent = Some(to.id), cx);
                        })),
                );
            }
            menu
        }
        Some(Menu::PlusLang(_)) => {
            let deck_name = r.name.clone();
            let rules = app
                .review
                .summary
                .as_ref()
                .map(|s| s.rules.clone())
                .unwrap_or_default();
            let mut m = menu.child(
                small("Use for new cards (+)", th.muted)
                    .px(px(10.0))
                    .py(px(6.0)),
            );
            let deck_langs: Vec<hanstat_reading_core::lang::Lang> = app
                .review
                .summary
                .as_ref()
                .map(|s| s.decks.iter().filter_map(|d| d.lang).collect())
                .unwrap_or_default();
            let mut extra = deck_langs;
            for l in hanstat_reading_core::lang::Lang::ALL {
                if rules.plus_deck(l) == Some(id) && !extra.contains(&l) {
                    extra.push(l);
                }
            }
            for (i, lang) in app.visible_languages(&extra).into_iter().enumerate() {
                let on = rules.plus_deck(lang) == Some(id);
                let dname = deck_name.clone();
                m = m.child(
                    menu_row_trailing(
                        ("deck-plus-lang", i),
                        lang.spec().name,
                        None,
                        on.then_some(Icon::Confirm),
                        th,
                    )
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.set_plus_deck(lang, (!on).then_some(id), cx);
                        app.push_toast(
                            if on {
                                format!("New {} cards will use the default deck", lang.spec().name)
                            } else {
                                format!("New {} cards (+) will go to “{dname}”", lang.spec().name)
                            },
                            cx,
                        );
                    })),
                );
            }
            m
        }
        Some(Menu::Delete(_)) => {
            let name = r.name.clone();
            let sure = two_step_danger_button(
                "deck-delete-now",
                "Delete",
                "Delete",
                Some(Icon::Delete),
                true,
                th,
            );
            menu.child(
                div()
                    .p(px(8.0))
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .child(format!(
                        "Delete “{}” with everything inside it, {}?",
                        r.name,
                        many(r.cards, "card")
                    ))
                    .child(sure.on_click(cx.listener(move |app, _, _, cx| {
                        app.delete_deck(id, &name, cx);
                    }))),
            )
        }
        _ => {
            let paused = r.paused;
            let (label, glyph) = match paused {
                true => ("Resume", Icon::Play),
                false => ("Pause", Icon::Pause),
            };
            let to = |menu: Menu| {
                move |app: &mut YeduApp,
                      _: &gpui::ClickEvent,
                      _: &mut Window,
                      cx: &mut Context<YeduApp>| {
                    app.review.menu = Some(menu);
                    cx.notify();
                }
            };
            let deck_lang = r.lang.or_else(|| {
                let decks = &app.review.summary.as_ref()?.decks;
                let mut cur = r.parent;
                for _ in 0..20 {
                    let parent = decks.iter().find(|d| Some(d.id) == cur)?;
                    if parent.lang.is_some() {
                        return parent.lang;
                    }
                    cur = parent.parent;
                }
                None
            });
            let plus_item = match deck_lang {
                Some(lang) => {
                    let is_target = app
                        .review
                        .summary
                        .as_ref()
                        .is_some_and(|s| s.rules.plus_deck(lang) == Some(id));
                    let dname = r.name.clone();
                    menu_row_trailing(
                        "deck-plus",
                        format!("Use for new {} cards (+)", lang.spec().name),
                        Some(Icon::Add),
                        is_target.then_some(Icon::Confirm),
                        th,
                    )
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.set_plus_deck(lang, (!is_target).then_some(id), cx);
                        app.push_toast(
                            if is_target {
                                format!("New {} cards will use the default deck", lang.spec().name)
                            } else {
                                format!("New {} cards (+) will go to “{dname}”", lang.spec().name)
                            },
                            cx,
                        );
                    }))
                }
                None => menu_row_trailing(
                    "deck-plus-pick",
                    "Use for new cards (+)…",
                    Some(Icon::Add),
                    Some(Icon::Next),
                    th,
                )
                .on_click(cx.listener(to(Menu::PlusLang(id)))),
            };
            menu.child(plus_item)
                .child(
                    menu_row("deck-rename", "Rename", Some(Icon::Edit), None, th).on_click(
                        cx.listener(move |app, _, window, cx| app.rename_deck(id, window, cx)),
                    ),
                )
                .child(
                    menu_row_trailing("deck-move", "Move…", Some(Icon::Move), Some(Icon::Next), th)
                        .on_click(cx.listener(to(Menu::Move(id)))),
                )
                .child(
                    menu_row("deck-pause", label, Some(glyph), None, th).on_click(cx.listener(
                        move |app, _, _, cx| {
                            let label = if paused { "Resume deck" } else { "Pause deck" };
                            app.set_deck(label, id, move |d| d.paused = !paused, cx);
                        },
                    )),
                )
                .child(
                    menu_row("deck-export", "Export…", Some(Icon::Export), None, th).on_click(
                        cx.listener(move |app, _, _, cx| app.open_deck(id, DeckPage::Export, cx)),
                    ),
                )
                .child(
                    menu_row("deck-options", "Options…", Some(Icon::Settings), None, th).on_click(
                        cx.listener(move |app, _, _, cx| app.open_deck(id, DeckPage::Options, cx)),
                    ),
                )
                .child(divider_h(th))
                .child(
                    menu_row("deck-delete", "Delete…", Some(Icon::Delete), None, th)
                        .on_click(cx.listener(to(Menu::Delete(id)))),
                )
        }
    }
}

// ------------------------------------------------------------------ days

const SQUARE: f32 = 13.0;
const GAP: f32 = 3.0;

fn coming(level: u8, th: &YeduTheme) -> (Hsla, Hsla) {
    let fill = [0.0, 0.16, 0.32, 0.5, 0.72][usize::from(level.min(4))];
    let edge = if level == 0 { 0.22 } else { 0.55 };
    (with_alpha(th.blue, fill), with_alpha(th.blue, edge))
}

fn activity(s: &Summary, width: f32, th: &YeduTheme, cx: &mut Context<YeduApp>) -> Div {
    let ws = hanstat::reading_stats::with(|st| st.settings.week_start_day.min(6)) as usize;
    let lead = s
        .calendar
        .first()
        .map(|d| (hanstat::reading_stats::weekday(d.day) as i32 - ws as i32).rem_euclid(7) as usize)
        .unwrap_or(0);
    let mut padded: Vec<Option<&_>> = vec![None; lead];
    padded.extend(s.calendar.iter().map(Some));
    let (side, gap) = (SQUARE * th.ui_scale, GAP * th.ui_scale);
    let edge = 20.0 * th.ui_scale;
    let wd_w = (26.0 * th.ui_scale).round();
    let room = ((width - 2.0 * edge - wd_w - 6.0 + gap) / (side + gap)).floor() as usize;
    let all_weeks: Vec<_> = padded.chunks(7).collect();
    let skip = all_weeks.len().saturating_sub(room.max(1));
    let visible_weeks = &all_weeks[skip..];
    let square = |fill: Hsla| div().size(px(side)).rounded(px(3.5)).bg(fill);

    const MONTHS_SHORT: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    const WD_SHORT: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
    let stride = side + gap;
    let mut month_row = div()
        .relative()
        .h(px((14.0 * th.ui_scale).round()))
        .ml(px(wd_w + 4.0))
        .w(px(visible_weeks.len() as f32 * stride));
    let mut last_m_col: Option<usize> = None;
    for (wi, week) in visible_weeks.iter().enumerate() {
        if let Some(d) = week.iter().flatten().find(|d| {
            let (_, _, dom) = hanstat::reading_stats::civil(d.day as i64);
            dom == 1 || wi == 0
        }) {
            let (_, m, dom) = hanstat::reading_stats::civil(d.day as i64);
            if (dom == 1 || wi == 0) && last_m_col.is_none_or(|p| wi >= p + 3) {
                month_row = month_row.child(
                    div()
                        .absolute()
                        .left(px(wi as f32 * stride))
                        .top_0()
                        .whitespace_nowrap()
                        .text_size(rems(10.0 / 16.0))
                        .text_color(th.muted)
                        .child(MONTHS_SHORT[(m - 1).clamp(0, 11) as usize]),
                );
                last_m_col = Some(wi);
            }
        }
    }
    let mut wd_col = div().w(px(wd_w)).flex_none().flex().flex_col().gap(px(gap));
    for r in 0..7 {
        wd_col = wd_col.child(
            div()
                .h(px(side))
                .flex()
                .items_center()
                .justify_end()
                .pr(px(4.0))
                .text_size(rems(9.5 / 16.0))
                .text_color(th.muted)
                .child(if r % 2 == 0 {
                    WD_SHORT[(ws + r) % 7]
                } else {
                    ""
                }),
        );
    }

    let mut grid = div().flex().gap(px(gap));
    for week in visible_weeks {
        let mut col = div().flex().flex_col().gap(px(gap));
        for slot in week.iter() {
            let Some(d) = slot else {
                col = col.child(div().size(px(side)));
                continue;
            };
            let day = d.day;
            let ahead = day > s.day;
            let cell = if ahead {
                let (fill, edge) = coming(d.level, th);
                square(fill).border_1().border_color(edge)
            } else {
                square(th.heatmap_cell(d.level))
                    .when(day == s.day, |c| c.border_1().border_color(th.text))
            };
            let what = match (ahead, d.count) {
                (true, 0) => "No cards come back".to_owned(),
                (true, 1) => "1 card comes back".to_owned(),
                (true, n) => format!("{} come back", many(n, "card")),
                (false, 0) => "Nothing studied".to_owned(),
                (false, n) => many(n, "answer"),
            };
            let cell = cell
                .id(("review-day", day as usize))
                .tooltip(rich_tip(date(day), vec![what], None, th.dark))
                .when(d.count > 0, |c| {
                    c.cursor(CursorStyle::PointingHand)
                        .on_click(cx.listener(move |app, _, _, cx| app.open_review_day(day, cx)))
                });
            col = col.child(cell);
        }
        grid = grid.child(col);
    }
    let grid = div().flex().flex_col().gap(px(4.0)).child(month_row).child(
        div()
            .flex()
            .items_start()
            .gap(px(4.0))
            .child(wd_col)
            .child(grid),
    );
    let legend = div()
        .flex()
        .items_center()
        .gap(px(5.0))
        .text_size(rems(12.5 / 16.0))
        .text_color(th.muted)
        .child("Less")
        .children((0..5).map(|l| square(th.heatmap_cell(l)).size(th.sz(11.0))))
        .child("More")
        .child(div().w(px(12.0)))
        .child("Coming up")
        .children([1, 3, 4].map(|l| {
            let (fill, edge) = coming(l, th);
            let cell = square(fill).size(th.sz(11.0));
            cell.border_1().border_color(edge)
        }));
    card(th)
        .w_full()
        .px(px(edge))
        .py(th.sz(16.0))
        .flex()
        .flex_col()
        .gap(th.sz(12.0))
        .child(
            div()
                .w_full()
                .flex()
                .flex_wrap()
                .gap(px(10.0))
                .items_center()
                .justify_between()
                .child(heading("Activity", th))
                .child(legend),
        )
        .child(grid)
}

pub fn rating(r: u8, th: &YeduTheme) -> Option<Div> {
    let (label, tint, ink) = match r {
        1 => ("Again", th.red, th.red_ink),
        2 => ("Hard", th.peach, th.peach_ink),
        3 => ("Good", th.green, th.green_ink),
        4 => ("Easy", th.blue, th.blue_ink),
        _ => return None,
    };
    Some(pill_badge(label, tint, ink, th.dark))
}

fn one_day(d: &Day, th: &YeduTheme, cx: &mut Context<YeduApp>) -> Vec<Div> {
    let mut about = vec![many(d.count, "card")];
    if d.coming {
        about.push("coming back".to_owned());
    }
    if d.took_ms > 0 {
        about.push(lasting_short((d.took_ms / 60_000).max(1)));
    }
    about.extend(
        d.remembered
            .map(|r| format!("{:.0}% remembered", r * 100.0)),
    );
    let head = div()
        .w_full()
        .flex()
        .items_center()
        .gap(px(14.0))
        .child(
            icon_button("review-day-back", Icon::Back, false, None, th)
                .tooltip(tip("Back (Esc)", th.dark))
                .on_click(cx.listener(|app, _, _, cx| {
                    app.review.day = None;
                    cx.notify();
                })),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .text_size(rems(18.0 / 16.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(date(d.day)),
                )
                .child(small(about.join(" · "), th.muted)),
        )
        .when(!d.forgotten.is_empty(), |h| {
            let cards = d.forgotten.clone();
            let n = cards.len();
            let label = if n == 1 {
                "Practise the forgotten one".to_owned()
            } else {
                format!("Practise the {n} forgotten")
            };
            h.child(
                button(
                    "review-practise",
                    label,
                    None,
                    ButtonVariant::Primary,
                    false,
                    th,
                )
                .tooltip(tip("Without changing when they come back", th.dark))
                .on_click(cx.listener(move |app, _, _, cx| {
                    app.study(What::Practice(cards.clone()), cx);
                })),
            )
        });
    let mut list = div()
        .w_full()
        .rounded(px(14.0))
        .border_1()
        .border_color(th.card_border)
        .bg(th.card_bg)
        .flex()
        .flex_col();
    for (i, b) in d.cards.iter().enumerate() {
        let line = brief(b, th).when(i > 0, |l| l.border_t_1().border_color(th.hairline));
        list = list.child(line);
    }
    let more = d.count as usize - d.cards.len().min(d.count as usize);
    let mut out = vec![head, list];
    if more > 0 {
        out.push(small(
            format!("and {} more", fmt_int(more as u64)),
            th.muted,
        ));
    }
    out
}

fn brief(b: &Brief, th: &YeduTheme) -> Div {
    let word = if b.word.is_empty() { "–" } else { &b.word };
    div()
        .w_full()
        .px(th.sz(18.0))
        .py(th.sz(9.0))
        .flex()
        .items_center()
        .gap(px(14.0))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .flex()
                        .items_baseline()
                        .gap(px(8.0))
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_size(rems(1.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(word.to_owned()),
                        )
                        .child(small(b.reading.clone(), th.muted).flex_none()),
                )
                .child(small(b.meaning.clone(), th.subtext1).truncate()),
        )
        .children(rating(b.rating, th))
}

/// Something could not be saved or read.
pub fn problem(text: &str, th: &YeduTheme, cx: &mut Context<YeduApp>) -> Div {
    let again = compact_button("review-save", "Try again", None, None, false, false, th)
        .on_click(cx.listener(|app, _, _, _| app.save_study()));
    inline_banner(
        Icon::Warning,
        th.red,
        th.red_ink,
        text.to_owned(),
        "Your answer is kept here and saved as soon as it works.",
        Some(again.into_any_element()),
        th,
    )
}

/// The thin line of a round.
pub fn line(part: f32, th: &YeduTheme) -> Div {
    progress_bar(part, 4.0 * th.ui_scale, th.mauve, th.mauve, th)
}

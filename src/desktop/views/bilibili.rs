//! Bilibili Manga's screens in 夜读: lists, a comic with its chapters, the
//! frame around an open chapter and around the site's sign-in form
//! (docs/comics-plan.md §8.2).

use crate::app::{SettingsPage, YeduApp};
use crate::bilibili_tab::{Chapter, Panel};
use crate::components::{
    ButtonVariant, book_cover, button, card, compact_button, divider_h, icon_button, kicker,
    menu_row, pill_badge, popover_surface, progress_bar, segmented_item, segmented_track, sub_tab,
    text_input, tip,
};
use crate::icons::{Icon, icon};
use crate::store::book_fallback_accent;
use crate::theme::{ReaderTheme, ReaderThemeGpui, YeduTheme, with_alpha};
use crate::views::comic::{menu_place, progress_line, setting};
use crate::views::reader::{bar_button, title_drag, window_buttons};
use crate::views::web::{lies_above, render_page, sections};
use crate::web_tab::OpenPage;
use gpui::{
    AnyElement, Context, CursorStyle, Decorations, Div, FontWeight, MouseButton, MouseDownEvent,
    MouseMoveEvent, ObjectFit, Pixels, SharedString, Stateful, StyledText, Window, canvas, div,
    fill, img, prelude::*, px,
};
use hanstat_comics::bilibili::words::Mark;
use hanstat_comics::bilibili::{Card, Choice, Do, Gate, Read, Row, Screen, Shows};
use hanstat_comics::bubbles::Bubble;
use hanstat_comics::text::{CharBox, Rect};
use hanstat_comics::web;
use hanstat_reading_core::lang::Lang;

const SIDE: f32 = 32.0;
const WIDEST: f32 = 1720.0;
const GAP: f32 = 22.0;
const CARD: f32 = 148.0;
const BAR: f32 = 44.0;

/// How the rows are cut.
#[derive(Clone, Copy)]
struct Cut {
    left: f32,
    width: f32,
    columns: usize,
    card: f32,
    /// Chapters beside each other.
    chapters: usize,
}

impl Cut {
    fn new(app: &YeduApp, window: &Window, th: &YeduTheme) -> Self {
        let all = f32::from(window.viewport_size().width);
        let width = (all - SIDE * 2.0).clamp(200.0, WIDEST);
        let columns = ((width + GAP) / (CARD * th.ui_scale + GAP))
            .floor()
            .max(2.0);
        // Many comics number their chapters and name none, or only a few.
        let rows = &app.bili.rows;
        let named = rows.iter().filter(|r| !r.chapter.name.is_empty()).count();
        let named = named * 5 > rows.len();
        let (wide, most) = if named { (300.0, 4.0) } else { (132.0, 12.0) };
        let chapters = (width / (wide * th.ui_scale)).floor().clamp(1.0, most);
        Self {
            left: ((all - width) / 2.0).round(),
            width,
            columns: columns as usize,
            card: ((width - GAP * (columns - 1.0)) / columns).floor(),
            chapters: chapters as usize,
        }
    }
}

/// A row of the screen.
#[derive(Clone, Copy)]
enum Item {
    Top,
    Popular,
    Heading(usize),
    /// Comics of a group of the home page, one row of them.
    Group(usize),
    Popularity,
    Choices,
    Cards(usize),
    Comic,
    ChapterBar,
    Chapters(usize),
    Legend,
    /// Nothing is there yet.
    Waiting,
    Space,
}

const OLDER: &str = "Bilibili did not answer. This is from your last visit.";

fn items(app: &YeduApp, cut: Cut) -> Vec<Item> {
    let tab = &app.bili;
    let mut items = Vec::new();
    match tab.browse.shows() {
        _ if tab.browse.problem().is_some() => items.push(Item::Waiting),
        Some(Shows::Home { more, .. }) => {
            items.extend([Item::Top, Item::Popular, Item::Popularity]);
            for n in 0..more.len() {
                items.extend([Item::Heading(n), Item::Group(n)]);
            }
        }
        Some(Shows::List(list)) => {
            if !list.choices.is_empty() {
                items.push(Item::Choices);
            }
            let rows = list.cards.len().div_ceil(cut.columns);
            items.extend((0..rows).map(|r| Item::Cards(r * cut.columns)));
            if rows == 0 {
                items.push(Item::Waiting);
            }
        }
        Some(Shows::Comic(_)) => {
            items.extend([Item::Comic, Item::ChapterBar]);
            let rows = tab.shown.len().div_ceil(cut.chapters);
            items.extend((0..rows).map(|r| Item::Chapters(r * cut.chapters)));
            items.push(Item::Legend);
        }
        _ => items.push(Item::Waiting),
    }
    items.push(Item::Space);
    items
}

pub fn render(app: &mut YeduApp, window: &mut Window, cx: &mut Context<YeduApp>) -> Div {
    let kind = app.web_shown().map(|p| p.chapter().is_some());
    match kind {
        Some(true) => return render_chapter(app, window, cx),
        Some(false) => return render_sign_in(app, window, cx),
        None => {}
    }
    let th = app.theme();
    let cut = Cut::new(app, window, &th);
    let root = div()
        .relative()
        .flex_1()
        .min_h_0()
        .w_full()
        .flex()
        .flex_col()
        .bg(th.mantle);
    app.next_bili_frame();
    if !app.store.settings.comics_bilibili_noted {
        return root
            .child(render_header(app, cut, false, &th, window, cx))
            .child(render_note(&th, cx));
    }
    let header = render_header(app, cut, true, &th, window, cx);
    let items = items(app, cut);
    app.bili.lay_out(items.len(), cut.width);
    let entity = cx.entity();
    let many = items.len();
    let list = gpui::list(app.bili.scroll.clone(), move |ix, window, cx| {
        let Some(&item) = items.get(ix) else {
            return div().into_any_element();
        };
        let near = ix + 4 >= many;
        entity.update(cx, |app, cx| {
            if near {
                app.bili_more(cx);
            }
            let row = render_item(app, item, cut, window, cx);
            div()
                .pl(px(cut.left))
                .w(px(cut.left + cut.width))
                .child(row)
                .into_any_element()
        })
    });
    let loading = app.bili.browse.is_loading() || app.bili.awaiting.is_some();
    let rth = app.effective_reader_theme();
    let app_entity = cx.entity();
    let behind = app.bili.browse.is_behind().then(|| {
        div()
            .pl(px(cut.left))
            .pt(px(12.0))
            .w(px(cut.left + cut.width))
            .flex()
            .items_center()
            .gap(px(12.0))
            .child(small(OLDER, th.subtext1))
            .child(
                button(
                    "bili-behind-again",
                    "Try again",
                    Some(Icon::Refresh),
                    ButtonVariant::Secondary,
                    false,
                    &th,
                )
                .on_click(cx.listener(|app, _, _, cx| app.bili_again(cx))),
            )
    });
    root.child(header)
        .children(behind)
        .child(
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .w_full()
                .when(loading, |d| {
                    d.child(progress_line(
                        app.reduce_motion,
                        1.0,
                        gpui::relative(1.0),
                        &rth,
                    ))
                })
                .child(list.size_full())
                .on_mouse_move(cx.listener(|app, ev: &MouseMoveEvent, _, cx| {
                    if app.popup_resize_drag.is_none()
                        && !app.popup_lookup_off()
                        && app.dict_engine.modifier.is_held(&ev.modifiers)
                    {
                        app.bili_lookup(ev.position, false, cx);
                    }
                    app.reader_pointer_moved(ev.position, cx);
                }))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|app, _, _, cx| {
                        if app.close_all_popups() {
                            app.popup_dismissed_at = std::time::Instant::now();
                            cx.notify();
                        }
                    }),
                ),
        )
        .child(mark_word(app_entity, &rth))
        .children(render_account(app, cut.left, &th, cx))
}

/// The word that is looked up, under its popup.
fn mark_word(app: gpui::Entity<YeduApp>, rth: &ReaderTheme) -> impl IntoElement {
    let colour = with_alpha(rth.accent(), 0.30);
    canvas(
        |_, _, _| (),
        move |_, (), window, cx| {
            let app = app.read(cx);
            let Some(l) = app.active_lookup.as_ref().filter(|_| app.bili_text_shown()) else {
                return;
            };
            let Some(text) = app.bili.texts.get(l.para_idx) else {
                return;
            };
            for r in l
                .highlight_byte_ranges
                .iter()
                .flat_map(|r| text.rects(r.clone()))
            {
                let place = gpui::Bounds::new(
                    gpui::point(px(r.x0), px(r.y0)),
                    gpui::size(px(r.width()), px(r.height())),
                );
                window.paint_quad(fill(place, colour).corner_radii(px(3.0)));
            }
        },
    )
    .absolute()
    .size_0()
}

fn small(text: impl Into<SharedString>, color: gpui::Hsla) -> Div {
    div()
        .text_size(gpui::rems(13.0 / 16.0))
        .line_height(gpui::rems(19.0 / 16.0))
        .text_color(color)
        .child(text.into())
}

fn zh(app: &YeduApp, d: Div) -> Div {
    d.when_some(app.chinese_ui_font_family(), |d, f| d.font_family(f))
}

// ----------------------------------------------------------------- header

fn render_header(
    app: &mut YeduApp,
    cut: Cut,
    whole: bool,
    th: &YeduTheme,
    window: &mut Window,
    cx: &mut Context<YeduApp>,
) -> Div {
    let narrow = cut.width < f32::from(th.sz(860.0));
    let browse = &app.bili.browse;
    let (tab, screen) = (browse.tab().clone(), browse.screen().clone());
    let signed_in = browse.signed_in();
    let deep = !screen.is_tab();
    let mut left = div().min_w_0().flex_1().flex().items_center().gap(px(18.0));
    if deep {
        let to = match &screen {
            Screen::Comic(_) => "Back (Esc)",
            _ => "Back to the lists (Esc)",
        };
        left = left.gap(px(12.0)).child(
            icon_button("bili-back", Icon::Back, false, None, th)
                .tooltip(tip(to, th.dark))
                .on_click(cx.listener(|app, _, _, cx| app.bili_back(cx))),
        );
    }
    let title = match &screen {
        Screen::Search(words) => format!("“{words}”"),
        Screen::Comic(_) => "Bilibili".to_owned(),
        _ => "Comics".to_owned(),
    };
    let title = div()
        .min_w_0()
        .truncate()
        .text_size(gpui::rems(if matches!(screen, Screen::Comic(_)) {
            1.0
        } else {
            26.0 / 16.0
        }))
        .line_height(th.sz(34.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(th.text)
        .child(title);
    left = left.child(zh(app, title));
    if !deep {
        left = left.child(sections(app, th, cx));
    }
    let mut right = div().flex_none().flex().items_center().gap(px(10.0));
    if whole {
        right = right
            .child(
                div()
                    .w(th.sz(if narrow { 180.0 } else { 270.0 }))
                    .child(text_input(&app.bili.search, th, window, cx)),
            )
            .child(match signed_in {
                Some(false) => button(
                    "bili-sign-in",
                    if narrow { "" } else { "Sign in" },
                    Some(Icon::Account),
                    ButtonVariant::Secondary,
                    false,
                    th,
                )
                .on_click(cx.listener(|app, _, _, cx| app.sign_in_to_bilibili(cx))),
                _ => icon_button("bili-account", Icon::Account, false, None, th)
                    .w(th.sz(34.0))
                    .h(th.sz(34.0))
                    .when(app.bili.panel.is_none(), |b| {
                        b.tooltip(tip("Account", th.dark))
                    })
                    .on_click(cx.listener(|app, _, _, cx| {
                        let open = app.bili.panel == Some(Panel::Account);
                        app.bili.panel = (!open).then_some(Panel::Account);
                        cx.notify();
                    })),
            })
            .child(
                icon_button("bili-more", Icon::More, false, None, th)
                    .w(th.sz(34.0))
                    .h(th.sz(34.0))
                    .when(app.bili.panel.is_none(), |b| {
                        b.tooltip(tip("More", th.dark))
                    })
                    .on_click(cx.listener(|app, _, _, cx| {
                        let open = app.bili.panel == Some(Panel::More);
                        app.bili.panel = (!open).then_some(Panel::More);
                        cx.notify();
                    })),
            );
    }
    let bar = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(20.0))
        .child(left)
        .child(right);
    let mut tabs = div()
        .flex()
        .flex_wrap()
        .gap(px(6.0))
        .border_b_1()
        .border_color(th.hairline);
    let ranking = match &tab {
        Screen::Ranking(list) => list.clone(),
        _ => "0".to_owned(),
    };
    for (n, (label, to)) in [
        ("For you", Screen::Home),
        ("Ranking", Screen::Ranking(ranking)),
        ("Updates", Screen::Updates),
        ("Categories", Screen::Categories),
        ("My shelf", Screen::Shelf),
    ]
    .into_iter()
    .enumerate()
    {
        let chosen = tab == to;
        tabs = tabs.child(
            sub_tab(("bili-tab", n), label, None, chosen, th)
                .on_click(cx.listener(move |app, _, _, cx| app.bili_go(to.clone(), cx))),
        );
    }
    div()
        .flex_none()
        .pl(px(cut.left))
        .w(px(cut.left + cut.width))
        .pt(px(if deep { 16.0 } else { 26.0 }))
        .pb(px(if deep { 10.0 } else { 0.0 }))
        .flex()
        .flex_col()
        .gap(px(14.0))
        .child(bar)
        .when(whole && !deep, |d| d.child(tabs))
}

/// What this is, once.
fn render_note(th: &YeduTheme, cx: &mut Context<YeduApp>) -> Div {
    div().flex_1().flex().items_center().justify_center().child(
        card(th)
            .w(th.sz(520.0))
            .max_w_full()
            .p(px(28.0))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(
                div()
                    .text_size(gpui::rems(19.0 / 16.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(th.text)
                    .child("Bilibili Manga in 夜读"),
            )
            .child(small(
                "夜读 shows what manga.bilibili.com shows, in its own design. It is not made by or connected with Bilibili, and Bilibili may not like it: you use it at your own risk.",
                th.subtext1,
            ))
            .child(small(
                "Only what you open is loaded. Chapters that are locked or not offered in your region stay that way.",
                th.subtext1,
            ))
            .child(
                div().pt(px(6.0)).flex().child(
                    button("bili-accept", "Continue", None, ButtonVariant::Primary, false, th)
                        .on_click(cx.listener(|app, _, _, cx| app.accept_bilibili(cx))),
                ),
            ),
    )
}

fn render_account(
    app: &YeduApp,
    right_inset: f32,
    th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> Option<Div> {
    let panel = app.bili.panel?;
    let mut menu = popover_surface(th)
        .occlude()
        .absolute()
        .top(th.sz(64.0))
        .right(px(right_inset.max(SIDE)))
        .flex()
        .flex_col()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
    if panel == Panel::Account {
        let signed_in = app.bili.browse.signed_in() == Some(true);
        menu = if signed_in {
            menu.child(
                menu_row("bili-shelf", "My shelf", Some(Icon::Rating), None, th)
                    .on_click(cx.listener(|app, _, _, cx| app.bili_go(Screen::Shelf, cx))),
            )
            .child(
                menu_row("bili-sign-out", "Sign out", Some(Icon::SignOut), None, th)
                    .on_click(cx.listener(|app, _, _, cx| app.sign_out_of_bilibili(cx))),
            )
        } else {
            menu.child(
                menu_row("bili-sign-in-2", "Sign in", Some(Icon::Account), None, th)
                    .on_click(cx.listener(|app, _, _, cx| app.sign_in_to_bilibili(cx))),
            )
        };
    } else {
        menu = menu
            .child(
                menu_row("bili-again", "Reload", Some(Icon::Refresh), Some("F5"), th).on_click(
                    cx.listener(|app, _, _, cx| {
                        app.bili.panel = None;
                        app.bili_again(cx);
                    }),
                ),
            )
            .child(
                menu_row(
                    "bili-original",
                    "Open the original page",
                    Some(Icon::GoToSource),
                    None,
                    th,
                )
                .on_click(cx.listener(|app, _, window, cx| app.open_original(window, cx))),
            );
        if let Screen::Comic(id) = app.bili.browse.screen()
            && app.bili.going.iter().any(|g| g.comic.id == *id)
        {
            let id = id.clone();
            menu = menu.child(divider_h(th).my(px(4.0))).child(
                menu_row(
                    "bili-forget",
                    "Remove from reading history",
                    Some(Icon::Delete),
                    None,
                    th,
                )
                .on_click(cx.listener(move |app, _, _, cx| app.forget_bili_comic(id.clone(), cx))),
            );
        }
    }
    // A click anywhere else closes it.
    Some(
        div()
            .absolute()
            .inset_0()
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|app, _, _, cx| {
                    app.bili.panel = None;
                    cx.notify();
                }),
            )
            .child(menu),
    )
}

// ------------------------------------------------------------------- rows

fn render_item(
    app: &mut YeduApp,
    item: Item,
    cut: Cut,
    window: &mut Window,
    cx: &mut Context<YeduApp>,
) -> AnyElement {
    let th = &app.theme();
    match item {
        Item::Space => div().h(px(40.0)).into_any_element(),
        Item::Waiting => render_waiting(app, th, cx).into_any_element(),
        Item::Top => render_top(app, cut, th, window, cx).into_any_element(),
        Item::Popular => render_popular(app, th, cx).into_any_element(),
        Item::Popularity => {
            let Some(Shows::Home { popular, .. }) = app.bili.browse.shows() else {
                return div().into_any_element();
            };
            let group = popular.get(app.bili.popular).or(popular.first());
            let cards = first_of(group.map(|g| &g.cards[..]), cut.columns);
            cards_row(app, cards, Some(1), cut, th, window, cx).into_any_element()
        }
        Item::Heading(n) => {
            let Some(Shows::Home { more, .. }) = app.bili.browse.shows() else {
                return div().into_any_element();
            };
            let name = more.get(n).map(|g| g.name.clone()).unwrap_or_default();
            div()
                .pt(px(12.0))
                .pb(px(12.0))
                .child(heading(name, th))
                .into_any_element()
        }
        Item::Group(n) => {
            let Some(Shows::Home { more, .. }) = app.bili.browse.shows() else {
                return div().into_any_element();
            };
            let cards = first_of(more.get(n).map(|g| &g.cards[..]), cut.columns);
            cards_row(app, cards, None, cut, th, window, cx).into_any_element()
        }
        Item::Choices => render_choices(app, cut, th, cx).into_any_element(),
        Item::Cards(from) => {
            let Some(Shows::List(list)) = app.bili.browse.shows() else {
                return div().into_any_element();
            };
            let rest = list.cards.get(from..);
            let cards = first_of(rest, cut.columns);
            let ranked = matches!(app.bili.browse.screen(), Screen::Ranking(_));
            let first = from == 0 && list.choices.is_empty();
            cards_row(app, cards, ranked.then_some(from + 1), cut, th, window, cx)
                .when(first, |d| d.pt(px(18.0)))
                .into_any_element()
        }
        Item::Comic => render_comic_top(app, cut, th, window, cx).into_any_element(),
        Item::ChapterBar => render_chapter_bar(app, th, window, cx).into_any_element(),
        Item::Chapters(from) => render_chapters(app, from, cut, th, cx).into_any_element(),
        Item::Legend => render_legend(app, th).into_any_element(),
    }
}

fn first_of(cards: Option<&[Card]>, most: usize) -> Vec<Card> {
    cards
        .unwrap_or_default()
        .iter()
        .take(most)
        .cloned()
        .collect()
}

fn heading(text: impl Into<SharedString>, th: &YeduTheme) -> Div {
    div()
        .text_size(gpui::rems(17.0 / 16.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(th.text)
        .child(text.into())
}

fn render_waiting(app: &YeduApp, th: &YeduTheme, cx: &mut Context<YeduApp>) -> Div {
    let place = div()
        .py(px(90.0))
        .w_full()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(12.0));
    let Some(problem) = app.bili.browse.problem() else {
        let empty = !app.bili.browse.is_loading() && app.bili.browse.shows().is_some();
        let words = match app.bili.browse.screen() {
            _ if !empty => "Loading…",
            Screen::Shelf => "You don’t follow any comics on Bilibili yet.",
            _ => "Nothing was found.",
        };
        return place.child(small(words, th.muted));
    };
    let told = problem.told();
    let mut buttons = div()
        .pt(px(8.0))
        .flex()
        .flex_wrap()
        .justify_center()
        .gap(px(10.0));
    if told.sign_in {
        buttons = buttons.child(
            button(
                "bili-problem-sign-in",
                "Sign in",
                Some(Icon::Account),
                ButtonVariant::Primary,
                false,
                th,
            )
            .on_click(cx.listener(|app, _, _, cx| app.sign_in_to_bilibili(cx))),
        );
    } else {
        if told.again {
            buttons = buttons.child(
                button(
                    "bili-problem-again",
                    "Try again",
                    Some(Icon::Refresh),
                    ButtonVariant::Primary,
                    false,
                    th,
                )
                .on_click(cx.listener(|app, _, _, cx| app.bili_again(cx))),
            );
        }
        buttons = buttons.child(
            button(
                "bili-problem-original",
                "Open the original page",
                Some(Icon::GoToSource),
                ButtonVariant::Secondary,
                false,
                th,
            )
            .on_click(cx.listener(|app, _, window, cx| app.open_original(window, cx))),
        );
    }
    place
        .child(badge(mark(told.mark), th.mauve, th.mauve_ink))
        .child(big(told.title, th.text))
        .child(zh(
            app,
            small(told.why, th.subtext1)
                .max_w(th.sz(520.0))
                .text_center(),
        ))
        .child(buttons)
}

fn badge(which: Icon, tint: gpui::Hsla, ink: gpui::Hsla) -> Div {
    div()
        .size(px(72.0))
        .rounded_full()
        .bg(with_alpha(tint, 0.15))
        .flex()
        .items_center()
        .justify_center()
        .child(icon(which, 28.0, false, ink))
}

fn big(text: &'static str, color: gpui::Hsla) -> Div {
    div()
        .pt(px(6.0))
        .text_size(gpui::rems(21.0 / 16.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(color)
        .child(text)
}

fn mark(mark: Mark) -> Icon {
    match mark {
        Mark::Person => Icon::Account,
        Mark::Lock => Icon::Locked,
        Mark::Region => Icon::RegionLock,
        Mark::Warning => Icon::Error,
    }
}

// ------------------------------------------------------------------ cards

/// A picture of the site cut to its place; a drawn cover until it is there.
#[allow(clippy::too_many_arguments)]
fn cover(
    app: &mut YeduApp,
    url: &str,
    title: &str,
    id: &str,
    width: f32,
    th: &YeduTheme,
    window: &Window,
    cx: &mut Context<YeduApp>,
) -> Div {
    let shape = 4.0 / 3.0;
    let height = (width * shape).round();
    let pixels = (width * window.scale_factor()).ceil() as u32;
    let radius = px((width * 0.06).clamp(4.0, 10.0));
    let Some(image) = app.bili_cover(url, pixels, shape, cx) else {
        let accent = book_fallback_accent(id, th);
        return book_cover(title, None, accent, width, height, false, th);
    };
    let line = if th.dark {
        with_alpha(gpui::white(), 0.11)
    } else {
        with_alpha(gpui::black(), 0.10)
    };
    div()
        .relative()
        .flex_none()
        .w(px(width))
        .h(px(height))
        .rounded(radius)
        .shadow(th.cover_shadow(false))
        .child(
            img(image)
                .w(px(width))
                .h(px(height))
                .rounded(radius)
                .object_fit(ObjectFit::Cover),
        )
        .child(
            div()
                .absolute()
                .inset_0()
                .rounded(radius)
                .border_1()
                .border_color(line),
        )
}

fn cards_row(
    app: &mut YeduApp,
    cards: Vec<Card>,
    rank: Option<usize>,
    cut: Cut,
    th: &YeduTheme,
    window: &Window,
    cx: &mut Context<YeduApp>,
) -> Div {
    let mut row = div().flex().gap(px(GAP)).pb(px(22.0));
    for (n, card) in cards.into_iter().enumerate() {
        let picture = cover(
            app,
            &card.cover,
            &card.title,
            &card.id,
            cut.card,
            th,
            window,
            cx,
        );
        let id = card.id.clone();
        let font = app.chinese_ui_font_family();
        row = row.child(
            div()
                .id(SharedString::from(format!("bili-card-{}", card.id)))
                .flex_none()
                .w(px(cut.card))
                .cursor(CursorStyle::PointingHand)
                .on_click(cx.listener(move |app, _, _, cx| {
                    app.bili_go(Screen::Comic(id.clone()), cx);
                }))
                .child(picture.when_some(rank, |d, from| {
                    d.child(
                        div()
                            .absolute()
                            .top(px(8.0))
                            .left(px(8.0))
                            .min_w(th.sz(24.0))
                            .h(th.sz(24.0))
                            .px(px(6.0))
                            .rounded(px(7.0))
                            .bg(gpui::hsla(0.63, 0.35, 0.10, 0.82))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(gpui::rems(12.5 / 16.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(gpui::white())
                            .child((from + n).to_string()),
                    )
                }))
                .child(
                    div()
                        .id("title")
                        .pt(px(10.0))
                        .truncate()
                        .when_some(font, |d, f| d.font_family(f))
                        .text_size(gpui::rems(14.0 / 16.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(th.text)
                        .tooltip(tip(card.title.clone(), th.dark))
                        .child(card.title),
                )
                .child(
                    div()
                        .pt(px(2.0))
                        .truncate()
                        .text_size(gpui::rems(12.0 / 16.0))
                        .text_color(th.muted)
                        .child(card.note),
                ),
        );
    }
    row
}

fn render_top(
    app: &mut YeduApp,
    cut: Cut,
    th: &YeduTheme,
    window: &Window,
    cx: &mut Context<YeduApp>,
) -> Div {
    let going: Vec<_> = app.bili.going.iter().take(3).cloned().collect();
    let beside = cut.width >= f32::from(th.sz(900.0)) && !going.is_empty();
    let continue_width = (cut.width * 0.29).max(f32::from(th.sz(280.0)));
    let width = if beside {
        cut.width - continue_width - GAP
    } else {
        cut.width
    };
    let height = f32::from(th.sz(300.0)).min(width * 0.45).round();
    let mut both = div().pt(px(22.0)).pb(px(26.0)).flex().gap(px(GAP));
    if !beside {
        both = both.flex_col();
    }
    let featured = match app.bili.browse.shows() {
        Some(Shows::Home { featured, .. }) if !featured.is_empty() => {
            let n = app.bili.featured % featured.len();
            Some((featured[n].clone(), n, featured.len()))
        }
        _ => None,
    };
    if let Some((card, n, of)) = featured {
        both = both.child(render_featured(
            app,
            &card,
            (n, of),
            (width, height),
            th,
            window,
            cx,
        ));
    }
    if going.is_empty() {
        return both;
    }
    let mut list = card(th)
        .flex_none()
        .w(px(if beside { continue_width } else { width }))
        .when(beside, |d| d.h(px(height)))
        .overflow_hidden()
        .px(px(18.0))
        .py(px(14.0))
        .flex()
        .flex_col()
        .child(kicker("CONTINUE", th.mauve_ink));
    let many = going.len();
    for (n, going) in going.into_iter().enumerate() {
        let small_cover = f32::from(th.sz(50.0));
        let comic = &going.comic;
        let picture = cover(
            app,
            &comic.cover,
            &comic.title,
            &comic.id,
            small_cover,
            th,
            window,
            cx,
        );
        let hover = th.hover_fill;
        let (title, note) = (comic.title.clone(), going.note());
        let words = div()
            .flex_1()
            .min_w_0()
            .child(zh(
                app,
                div()
                    .truncate()
                    .text_size(gpui::rems(14.0 / 16.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(th.text)
                    .child(title),
            ))
            .child(small(note, th.muted));
        list = list.child(
            div()
                .id(("bili-going", n))
                .flex_1()
                .max_h(th.sz(96.0))
                .py(px(6.0))
                .rounded(px(8.0))
                .when(n + 1 < many, |d| d.border_b_1().border_color(th.hairline))
                .cursor(CursorStyle::PointingHand)
                .hover(move |s| s.bg(hover))
                .flex()
                .items_center()
                .gap(px(14.0))
                .child(picture)
                .child(words)
                .child(icon(Icon::Next, 13.0, false, th.subtext1))
                .on_click(cx.listener(move |app, _, _, cx| app.go_on_with(&going, cx))),
        );
    }
    both.child(list)
}

fn render_featured(
    app: &mut YeduApp,
    comic: &Card,
    (n, of): (usize, usize),
    (width, height): (f32, f32),
    th: &YeduTheme,
    window: &Window,
    cx: &mut Context<YeduApp>,
) -> Div {
    let wide = comic.wide.clone().unwrap_or_default();
    let pixels = (width * window.scale_factor()).ceil() as u32;
    let picture = app.bili_cover(&wide, pixels, height / width, cx);
    // Text lies on the picture: dark under white, whatever the theme.
    let shade = gpui::hsla(0.63, 0.45, 0.07, 1.0);
    let (read, details) = (comic.id.clone(), comic.id.clone());
    let mut dots = div()
        .absolute()
        .right(px(20.0))
        .bottom(px(20.0))
        .flex()
        .gap(px(7.0));
    for i in 0..of {
        dots = dots.child(
            div()
                .id(("bili-featured", i))
                .p(px(3.0))
                .cursor(CursorStyle::PointingHand)
                .child(
                    div()
                        .w(px(if i == n { 18.0 } else { 7.0 }))
                        .h(px(7.0))
                        .rounded_full()
                        .bg(with_alpha(gpui::white(), if i == n { 0.95 } else { 0.45 })),
                )
                .on_click(cx.listener(move |app, _, _, cx| {
                    app.bili.featured = i;
                    cx.notify();
                })),
        );
    }
    div()
        .relative()
        .flex_none()
        .w(px(width))
        .h(px(height))
        .rounded(px(14.0))
        .overflow_hidden()
        .bg(th.surface0)
        .when_some(picture, |d, p| {
            d.child(
                img(p)
                    .absolute()
                    .inset_0()
                    .w(px(width))
                    .h(px(height))
                    .rounded(px(14.0))
                    .object_fit(ObjectFit::Cover),
            )
        })
        .child(
            div()
                .absolute()
                .inset_0()
                .rounded(px(14.0))
                .bg(gpui::linear_gradient(
                    90.0,
                    gpui::linear_color_stop(with_alpha(shade, 0.94), 0.16),
                    gpui::linear_color_stop(with_alpha(shade, 0.0), 0.86),
                )),
        )
        .child(
            div()
                .absolute()
                .left(px(30.0))
                .bottom(px(26.0))
                .w(px((width * 0.5).max(280.0).min(width - 60.0)))
                .flex()
                .flex_col()
                .gap(px(9.0))
                .child(kicker("FEATURED", gpui::hsla(0.12, 0.90, 0.78, 1.0)))
                .child(zh(
                    app,
                    div()
                        .line_clamp(2)
                        .text_size(gpui::rems(27.0 / 16.0))
                        .line_height(gpui::rems(35.0 / 16.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(gpui::white())
                        .child(comic.title.clone()),
                ))
                .child(zh(
                    app,
                    small(comic.summary.clone(), with_alpha(gpui::white(), 0.86)).line_clamp(2),
                ))
                .child(
                    div()
                        .pt(px(4.0))
                        .flex()
                        .gap(px(10.0))
                        .child(
                            button(
                                "bili-read",
                                "Read",
                                Some(Icon::Reader),
                                ButtonVariant::Primary,
                                false,
                                th,
                            )
                            .on_click(cx.listener(
                                move |app, _, _, cx| {
                                    app.read_comic_now(read.clone(), cx);
                                },
                            )),
                        )
                        .child(
                            button(
                                "bili-details",
                                "Details",
                                Some(Icon::Info),
                                ButtonVariant::Secondary,
                                false,
                                th,
                            )
                            .on_click(cx.listener(
                                move |app, _, _, cx| {
                                    app.bili_go(Screen::Comic(details.clone()), cx);
                                },
                            )),
                        ),
                ),
        )
        .child(dots)
}

fn render_popular(app: &YeduApp, th: &YeduTheme, cx: &mut Context<YeduApp>) -> Div {
    let Some(shows @ Shows::Home { popular, .. }) = app.bili.browse.shows() else {
        return div();
    };
    let mut track = segmented_track(th).flex_none();
    for (n, group) in popular.iter().enumerate() {
        let chosen = app.bili.popular == n;
        track = track.child(
            segmented_item(("bili-popular", n), group.name.clone(), chosen, th).on_click(
                cx.listener(move |app, _, _, cx| {
                    app.bili.popular = n;
                    cx.notify();
                }),
            ),
        );
    }
    let list = shows.popular_ranking(app.bili.popular);
    div()
        .pb(px(14.0))
        .flex()
        .items_center()
        .gap(px(12.0))
        .child(heading("Popular", th))
        .child(track)
        .child(div().flex_1())
        .child(
            compact_button(
                "bili-all",
                "See all",
                None,
                Some(Icon::Next),
                false,
                false,
                th,
            )
            .on_click(cx.listener(move |app, _, _, cx| {
                app.bili_go(Screen::Ranking(list.into()), cx);
            })),
        )
}

fn render_choices(app: &YeduApp, cut: Cut, th: &YeduTheme, cx: &mut Context<YeduApp>) -> Div {
    let Some(Shows::List(list)) = app.bili.browse.shows() else {
        return div();
    };
    let screen = app.bili.browse.screen().clone();
    let mut all = div()
        .pt(px(18.0))
        .pb(px(18.0))
        .flex()
        .flex_col()
        .gap(px(10.0));
    for (g, choice) in list.choices.iter().enumerate() {
        all = all.child(render_choice(app, g, choice, &screen, cut, th, cx));
    }
    all
}

fn render_choice(
    app: &YeduApp,
    g: usize,
    choice: &Choice,
    screen: &Screen,
    cut: Cut,
    th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> Div {
    let mut chips = div().flex_1().min_w_0().flex().flex_wrap().gap(px(6.0));
    for (n, (site, label)) in choice.options.iter().enumerate() {
        let (what, site) = (screen.clone(), site.clone());
        let chosen = choice.chosen == n;
        let hover = th.hover_fill;
        let font = app.chinese_ui_font_family();
        chips = chips.child(
            div()
                .id(("bili-choice", g * 100 + n))
                .px(th.sz(11.0))
                .py(th.sz(5.0))
                .rounded(px(8.0))
                .cursor(CursorStyle::PointingHand)
                .text_size(gpui::rems(13.0 / 16.0))
                .when_some(font, |d, f| d.font_family(f))
                .text_color(if chosen { th.mauve_ink } else { th.subtext1 })
                .when(chosen, |d| {
                    d.bg(with_alpha(th.mauve, 0.15))
                        .font_weight(FontWeight::MEDIUM)
                })
                .when(!chosen, |d| d.hover(move |s| s.bg(hover)))
                .child(label.clone())
                .on_click(cx.listener(move |app, _, _, cx| match &what {
                    Screen::Ranking(_) => app.bili_go(Screen::Ranking(site.clone()), cx),
                    Screen::Updates => app.bili_press(Do::Day(n), cx),
                    _ => app.bili_press(Do::Filter(g, n), cx),
                })),
        );
    }
    div()
        .w(px(cut.width))
        .flex()
        .gap(px(10.0))
        .when(!choice.name.is_empty(), |d| {
            d.child(
                small(choice.name.clone(), th.muted)
                    .flex_none()
                    .w(th.sz(62.0))
                    .pt(th.sz(5.0)),
            )
        })
        .child(chips)
}

// ---------------------------------------------------------------- a comic

/// Text whose words can be looked up. `n` is its place in `BiliTab::texts`.
fn words(app: gpui::Entity<YeduApp>, text: String) -> Div {
    let styled = StyledText::new(text.clone());
    let layout = styled.layout().clone();
    div().relative().child(styled).child(
        canvas(
            move |bounds, window, cx| {
                let line = f32::from(layout.line_height());
                let right = f32::from(bounds.right());
                let ends = text.char_indices().map(|(at, c)| (at, at + c.len_utf8()));
                let chars = ends.filter_map(|(at, end)| {
                    let from = layout.position_for_index(at)?;
                    let to = layout.position_for_index(end)?;
                    let (x, y) = (f32::from(from.x), f32::from(from.y));
                    // The last one of a row ends where the next row begins.
                    let x1 = if to.y == from.y {
                        to.x.into()
                    } else {
                        (x + line * 0.72).min(right)
                    };
                    Some(CharBox {
                        start: at as u32,
                        end: end as u32,
                        rect: Rect::new(x, y, x1, y + line),
                    })
                });
                let clip = window.content_mask().bounds;
                let seen = |c: &CharBox| {
                    c.rect.y1 > f32::from(clip.top()) && c.rect.y0 < f32::from(clip.bottom())
                };
                let chars: Vec<_> = chars
                    .filter(seen)
                    .filter(|c| c.rect.x1 > c.rect.x0)
                    .collect();
                if let Some(bubble) = Bubble::placed(text, false, chars) {
                    app.update(cx, |app, _| app.bili.texts.push(bubble));
                }
            },
            |_, (), _, _| {},
        )
        .absolute()
        .inset_0(),
    )
}

fn render_comic_top(
    app: &mut YeduApp,
    cut: Cut,
    th: &YeduTheme,
    window: &Window,
    cx: &mut Context<YeduApp>,
) -> Div {
    let Some(comic) = app.bili.browse.comic().cloned() else {
        return div();
    };
    let narrow = cut.width < f32::from(th.sz(700.0));
    let width = f32::from(th.sz(if narrow { 130.0 } else { 190.0 })).round();
    let info = &comic.card;
    let picture = cover(
        app,
        &info.cover,
        &info.title,
        &info.id,
        width,
        th,
        window,
        cx,
    );
    let entity = cx.entity();
    let tint = th.muted;
    let mut tags = div().flex().flex_wrap().gap(px(7.0));
    for tag in &info.tags {
        tags = tags.child(zh(app, pill_badge(tag.clone(), tint, th.subtext1, th.dark)));
    }
    let state = comic.state();
    tags = tags.child(pill_badge(state, tint, th.subtext1, th.dark));
    if !comic.schedule.is_empty() {
        tags = tags.child(zh(
            app,
            pill_badge(comic.schedule.clone(), tint, th.subtext1, th.dark),
        ));
    }
    let long = info.summary.chars().count() > 150;
    let summary = if long && !app.bili.whole {
        let mut cut: String = info.summary.chars().take(140).collect();
        cut.push('…');
        cut
    } else {
        info.summary.clone()
    };
    let begun = app.bili.going.iter().any(|g| g.comic.id == info.id);
    let on = app.bili.on;
    let label = match app.bili.rows.get(on) {
        Some(row) => row.button(begun),
        None => "Read".to_owned(),
    };
    let followed = comic.followed;
    let none = app.bili.rows.is_empty();
    let buttons = div()
        .pt(px(6.0))
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(10.0))
        .child(
            button(
                "bili-go-on",
                label,
                Some(Icon::Reader),
                ButtonVariant::Primary,
                none || app.bili.awaiting.is_some(),
                th,
            )
            .when(!none, |d| {
                d.on_click(cx.listener(move |app, _, _, cx| app.open_bili_chapter(on, cx)))
            }),
        )
        .child(
            button(
                "bili-follow",
                if followed { "Following" } else { "Follow" },
                Some(if followed {
                    Icon::Confirm
                } else {
                    Icon::Rating
                }),
                ButtonVariant::Secondary,
                false,
                th,
            )
            .tooltip(tip(
                if followed {
                    "Take it off your shelf on Bilibili"
                } else {
                    "Put it on your shelf on Bilibili"
                },
                th.dark,
            ))
            .on_click(cx.listener(move |app, _, _, cx| app.follow_on_bilibili(!followed, cx))),
        );
    let author = info.author.clone();
    let text = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(zh(
            app,
            words(entity.clone(), info.title.clone())
                .text_size(gpui::rems(27.0 / 16.0))
                .line_height(gpui::rems(35.0 / 16.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(th.text),
        ))
        .when(!author.is_empty(), |d| {
            d.child(zh(
                app,
                words(entity.clone(), author)
                    .text_size(gpui::rems(14.0 / 16.0))
                    .line_height(gpui::rems(21.0 / 16.0))
                    .text_color(th.subtext1),
            ))
        })
        .child(tags)
        .when(!summary.is_empty(), |d| {
            d.child(zh(
                app,
                words(entity, summary)
                    .max_w(th.sz(900.0))
                    .text_size(gpui::rems(14.5 / 16.0))
                    .line_height(gpui::rems(24.0 / 16.0))
                    .text_color(th.subtext1),
            ))
        })
        .when(long, |d| {
            let label = if app.bili.whole { "Less" } else { "More" };
            d.child(div().flex().child(
                compact_button("bili-whole", label, None, None, false, false, th).on_click(
                    cx.listener(|app, _, _, cx| {
                        app.bili.whole = !app.bili.whole;
                        // The row has another height now.
                        app.bili.scroll.splice(0..1, 1);
                        cx.notify();
                    }),
                ),
            ))
        })
        .child(buttons);
    div()
        .pt(px(6.0))
        .pb(px(30.0))
        .flex()
        .items_start()
        .gap(px(if narrow { 20.0 } else { 34.0 }))
        .child(picture)
        .child(text)
}

fn render_chapter_bar(
    app: &YeduApp,
    th: &YeduTheme,
    window: &mut Window,
    cx: &mut Context<YeduApp>,
) -> Div {
    let count = app.bili.rows.len();
    let newest = app.bili.newest_first;
    div()
        .pb(px(14.0))
        .flex()
        .items_center()
        .gap(px(10.0))
        .child(heading("Chapters", th))
        .child(small(count.to_string(), th.muted))
        .child(div().flex_1())
        .child(
            div()
                .w(th.sz(190.0))
                .child(text_input(&app.bili.find, th, window, cx)),
        )
        .child(
            compact_button(
                "bili-order",
                if newest {
                    "Newest first"
                } else {
                    "Oldest first"
                },
                None,
                Some(Icon::Sort),
                false,
                false,
                th,
            )
            .on_click(cx.listener(|app, _, _, cx| {
                app.bili.newest_first = !app.bili.newest_first;
                app.choose_chapters(cx);
            })),
        )
}

fn render_chapters(
    app: &YeduApp,
    from: usize,
    cut: Cut,
    th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> Div {
    let gap = 12.0;
    let width = ((cut.width - gap * (cut.chapters as f32 - 1.0)) / cut.chapters as f32).floor();
    let mut row = div().flex().gap(px(gap)).pb(px(gap));
    let shown = app.bili.shown.iter().skip(from).take(cut.chapters);
    for &n in shown {
        if let Some(chapter) = app.bili.rows.get(n) {
            row = row.child(chapter_cell(app, n, chapter, width, th, cx));
        }
    }
    row
}

fn chapter_cell(
    app: &YeduApp,
    n: usize,
    row: &Row,
    width: f32,
    th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> Stateful<Div> {
    let begun = app.bili.rows.iter().any(|r| r.read != Read::Not);
    let next = begun && app.bili.on == n;
    let opening = app.bili.awaiting.is_some_and(|a| a.0 == n);
    let done = row.is_done();
    let away = row.read == Read::Unavailable;
    let number = row.number();
    let quiet = done || away || row.chapter.locked;
    let end: AnyElement = if opening {
        small("Opening…", th.mauve_ink).into_any_element()
    } else {
        match row.read {
            Read::Done => icon(Icon::Confirm, 15.0, false, th.green_ink).into_any_element(),
            Read::Partly(part) => div()
                .w(px(54.0))
                .child(progress_bar(part.max(0.04), 5.0, th.mauve, th.lavender, th))
                .into_any_element(),
            Read::Unavailable => icon(Icon::RegionLock, 15.0, false, th.muted).into_any_element(),
            Read::Not if row.chapter.locked => {
                icon(Icon::Locked, 15.0, false, th.muted).into_any_element()
            }
            Read::Not if row.new => {
                pill_badge("New", th.mauve, th.mauve_ink, th.dark).into_any_element()
            }
            Read::Not => div().into_any_element(),
        }
    };
    let hover = th.hover_fill;
    let alone = row.chapter.name.is_empty();
    div()
        .id(("bili-chapter", n))
        .flex_none()
        .w(px(width))
        .h(th.sz(46.0))
        .px(px(16.0))
        .rounded(px(11.0))
        .border_1()
        .border_color(if next { th.mauve } else { th.hairline })
        .when(away, |d| d.border_dashed())
        .when(!done && !away, |d| d.bg(th.card_bg))
        .cursor(CursorStyle::PointingHand)
        .hover(move |s| s.bg(hover))
        .flex()
        .items_center()
        .gap(px(12.0))
        .child(
            div()
                .flex_none()
                .min_w(th.sz(24.0))
                .text_size(gpui::rems(13.0 / 16.0))
                .text_color(if alone && !quiet { th.text } else { th.muted })
                .child(number),
        )
        .child(zh(
            app,
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(gpui::rems(14.0 / 16.0))
                .when(!quiet, |d| d.font_weight(FontWeight::MEDIUM))
                .text_color(if quiet { th.subtext1 } else { th.text })
                .child(row.chapter.name.clone()),
        ))
        .child(end)
        .tooltip(tip(
            if done {
                "Right-click to mark as unread"
            } else {
                "Right-click to mark as read"
            },
            th.dark,
        ))
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |app, _, _, cx| app.mark_bili_read(n, !done, cx)),
        )
        .on_click(cx.listener(move |app, _, _, cx| app.open_bili_chapter(n, cx)))
}

fn render_legend(app: &YeduApp, th: &YeduTheme) -> Div {
    let rows = &app.bili.rows;
    let mut legend = div().pt(px(6.0)).flex().gap(px(26.0));
    let mark = |which: Icon, text: &'static str| {
        div()
            .flex()
            .items_center()
            .gap(px(7.0))
            .child(icon(which, 14.0, false, th.muted))
            .child(small(text, th.muted))
    };
    if rows.iter().any(|r| r.chapter.locked) {
        legend = legend.child(mark(Icon::Locked, "Locked on Bilibili"));
    }
    if rows.iter().any(|r| r.read == Read::Unavailable) {
        legend = legend.child(mark(Icon::RegionLock, "Not available in your region"));
    }
    if app.bili.shown.is_empty() {
        let none = if rows.is_empty() {
            "Bilibili lists no chapters."
        } else {
            "No chapter matches."
        };
        legend = legend.child(small(none, th.muted));
    }
    legend
}

// ---------------------------------------------------------------- sign-in

/// The site's form lies under the window, so everything around it is painted
/// and it is not.
fn render_sign_in(app: &mut YeduApp, window: &mut Window, cx: &mut Context<YeduApp>) -> Div {
    let th = app.theme();
    let Some(page) = &app.web.page else {
        return div();
    };
    let host = web::host(&page.url).unwrap_or_default().to_owned();
    let elsewhere = page.back && host != "passport.bilibili.com";
    let width = th.sz(960.0).min(window.viewport_size().width);
    let safe = page.url.starts_with("https://");
    let form = render_page(app, &th, cx);
    let side = || div().flex_1().h_full().bg(th.mantle);
    let strip = |inside: Div| {
        div()
            .flex_none()
            .w_full()
            .bg(th.mantle)
            .flex()
            .justify_center()
            .child(inside.w(width).px(px(24.0)))
    };
    let top = div()
        .py(px(16.0))
        .flex()
        .items_center()
        .gap(px(10.0))
        .when(elsewhere, |d| {
            d.child(
                icon_button("bili-form-back", Icon::Back, false, None, &th)
                    .tooltip(tip("Back to Bilibili’s form", th.dark))
                    .on_click(cx.listener(|app, _, window, cx| app.web_back(window, cx))),
            )
        })
        .child(
            div()
                .flex_1()
                .text_size(gpui::rems(20.0 / 16.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(th.text)
                .child("Sign in to Bilibili"),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(7.0))
                .child(icon(
                    if safe { Icon::SafeSite } else { Icon::Warning },
                    15.0,
                    false,
                    if safe { th.subtext1 } else { th.peach_ink },
                ))
                .child(small(host, th.subtext1)),
        )
        .child(
            icon_button("bili-form-close", Icon::Close, false, None, &th)
                .tooltip(tip("Close (Esc)", th.dark))
                .on_click(cx.listener(|app, _, _, cx| app.cancel_sign_in(cx))),
        );
    let note = small(
        "This form belongs to Bilibili. 夜读 never sees your password, and the sign-in stays on this device.",
        th.muted,
    );
    div()
        .flex_1()
        .min_h_0()
        .w_full()
        .flex()
        .flex_col()
        .child(strip(top))
        .child(
            div()
                .flex_1()
                .min_h_0()
                .w_full()
                .flex()
                .child(side())
                .child(div().w(width).h_full().flex().flex_col().child(form))
                .child(side()),
        )
        .child(strip(note.py(px(14.0))))
}

// ---------------------------------------------------------------- chapter

fn chapter(app: &YeduApp) -> Option<&Chapter> {
    app.web.page.as_ref().and_then(OpenPage::chapter)
}

fn render_chapter(app: &mut YeduApp, window: &mut Window, cx: &mut Context<YeduApp>) -> Div {
    let rth = app.effective_reader_theme();
    let th = YeduTheme::for_reader_theme(&rth, app.store.settings.text_scale());
    let Some(ready) = chapter(app).map(Chapter::is_ready) else {
        return div().flex_1();
    };
    let failed = app.web.page.as_ref().is_some_and(|p| p.failed.is_some());
    if ready {
        app.web_look(cx);
        app.mark_web_words(cx);
    }
    let full = app.web.full;
    let mut stage = div()
        .relative()
        .flex_1()
        .min_h_0()
        .w_full()
        .flex()
        .flex_col();
    let page = render_page(app, &th, cx);
    stage = stage.child(page);
    let Some(c) = chapter(app) else {
        return div().flex_1();
    };
    if !failed {
        if let Some(gate) = c.gate.as_ref().filter(|g| **g != Gate::Locked) {
            stage = stage.child(render_gate(app, gate, &rth, &th, cx));
        } else if !ready {
            stage = stage.child(
                div()
                    .absolute()
                    .inset_0()
                    .bg(rth.desk())
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(small("Opening the chapter…", rth.muted()))
                    .child(progress_line(
                        app.reduce_motion,
                        1.0,
                        gpui::relative(1.0),
                        &rth,
                    )),
            );
        } else if c.reader.shows_end() {
            stage = stage.child(render_end(app, c, &rth, &th, cx));
        }
    }
    let bars = !full || c.bars || c.panel.is_some() || c.sliding;
    let (top, bottom) = (
        bars.then(|| render_chapter_top(app, &rth, &th, window, cx)),
        bars.then(|| render_chapter_bottom(app, &rth, &th, cx)),
    );
    let menus = render_chapter_menu(app, &rth, &th, window, cx);
    // The page lies under everything: no colour where it is to be seen.
    let root = div()
        .relative()
        .flex_1()
        .size_full()
        .overflow_hidden()
        .flex()
        .flex_col()
        .on_mouse_move(cx.listener(|app, ev: &MouseMoveEvent, _, cx| {
            if ev.pressed_button == Some(MouseButton::Left) {
                slide(app, ev.position.x, cx);
            }
            app.reader_pointer_moved(ev.position, cx);
        }))
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(|app, _, _, cx| {
                let page = app.web.page.as_mut().and_then(OpenPage::chapter_mut);
                if let Some(c) = page {
                    c.sliding = false;
                    cx.notify();
                }
            }),
        );
    // In full screen the bars lie over the page, which keeps its size.
    let root = if full {
        root.child(stage)
            .children(top.map(|b| {
                let bar = div().absolute().top_0().left_0().right_0().child(b);
                bar.child(lies_above(app, 0.0))
            }))
            .children(bottom.map(|b| {
                let bar = div().absolute().bottom_0().left_0().right_0().child(b);
                bar.child(lies_above(app, 0.0))
            }))
    } else {
        root.children(top).child(stage).children(bottom)
    };
    root.children(menus)
}

fn slide(app: &mut YeduApp, x: Pixels, cx: &mut Context<YeduApp>) {
    let Some(c) = chapter(app).filter(|c| c.sliding) else {
        return;
    };
    let along = ((x - c.slider.left()) / c.slider.size.width.max(px(1.0))).clamp(0.0, 1.0);
    let last = c.reader.now.pages.saturating_sub(1) as f32;
    let page = (along * last).round() as u32 + 1;
    if page != c.reader.now.page {
        app.tell_chapter(&Do::Go(page, 0.0));
        cx.notify();
    }
}

fn render_gate(
    app: &YeduApp,
    gate: &Gate,
    rth: &ReaderTheme,
    th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> Div {
    let told = gate.told("chapter");
    let back = |variant| {
        button(
            "bili-gate-back",
            "Back to chapters",
            Some(Icon::Back),
            variant,
            false,
            th,
        )
        .on_click(cx.listener(|app, _, _, cx| app.close_chapter(cx)))
    };
    let mut buttons = div()
        .pt(px(12.0))
        .flex()
        .flex_wrap()
        .justify_center()
        .gap(px(10.0));
    if told.sign_in {
        buttons = buttons
            .child(
                button(
                    "bili-gate-sign-in",
                    "Sign in",
                    Some(Icon::Account),
                    ButtonVariant::Primary,
                    false,
                    th,
                )
                .on_click(cx.listener(|app, _, _, cx| app.sign_in_to_bilibili(cx))),
            )
            .child(back(ButtonVariant::Secondary));
    } else {
        let again = told.again;
        buttons = buttons
            .when(again, |d| {
                d.child(
                    button(
                        "bili-gate-again",
                        "Try again",
                        Some(Icon::Refresh),
                        ButtonVariant::Primary,
                        false,
                        th,
                    )
                    .on_click(cx.listener(|app, _, _, cx| app.reload_chapter(cx))),
                )
            })
            .child(back(if again {
                ButtonVariant::Secondary
            } else {
                ButtonVariant::Primary
            }))
            .child(
                button(
                    "bili-gate-original",
                    "Open the original page",
                    Some(Icon::GoToSource),
                    ButtonVariant::Secondary,
                    false,
                    th,
                )
                .on_click(cx.listener(|app, _, window, cx| app.open_original(window, cx))),
            );
    }
    div()
        .absolute()
        .inset_0()
        .bg(rth.desk())
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(10.0))
        .px(px(24.0))
        .child(badge(mark(told.mark), rth.accent(), rth.accent()))
        .child(big(told.title, rth.text()))
        .child(zh(
            app,
            small(told.why, rth.subtle())
                .max_w(th.sz(480.0))
                .text_center(),
        ))
        .child(buttons)
}

/// 夜读's card after the last page.
fn render_end(
    app: &YeduApp,
    c: &Chapter,
    rth: &ReaderTheme,
    th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> Div {
    let next = c.reader.now.next;
    let card = div()
        .relative()
        .occlude()
        .w(th.sz(440.0))
        .p(px(22.0))
        .rounded(px(16.0))
        .bg(rth.page())
        .border_1()
        .border_color(rth.border())
        .flex()
        .flex_col()
        .items_center()
        .gap(px(8.0))
        .child(lies_above(app, 16.0))
        .child(
            div()
                .text_size(gpui::rems(17.0 / 16.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rth.text())
                .child(c.reader.now.end_name()),
        )
        .child(small(c.reader.summary(), rth.muted()))
        .child(
            div()
                .pt(px(8.0))
                .flex()
                .gap(px(10.0))
                .when(next, |d| {
                    d.child(
                        button(
                            "bili-end-next",
                            "Next chapter",
                            Some(Icon::NextChapter),
                            ButtonVariant::Primary,
                            false,
                            th,
                        )
                        .on_click(cx.listener(|app, _, _, cx| app.next_chapter(true, cx))),
                    )
                })
                .child(
                    button(
                        "bili-end-back",
                        "All chapters",
                        Some(Icon::Contents),
                        ButtonVariant::Secondary,
                        false,
                        th,
                    )
                    .on_click(cx.listener(|app, _, _, cx| app.close_chapter(cx))),
                ),
        )
        .when(!next, |d| {
            d.child(small("This is the newest chapter.", rth.muted()))
        });
    div()
        .absolute()
        .left_0()
        .right_0()
        .bottom(px(26.0))
        .flex()
        .justify_center()
        .child(card)
}

fn render_chapter_top(
    app: &YeduApp,
    rth: &ReaderTheme,
    th: &YeduTheme,
    window: &Window,
    cx: &mut Context<YeduApp>,
) -> Div {
    let Some((c, lang)) = chapter(app).zip(app.web.page.as_ref().map(|p| p.lang)) else {
        return div();
    };
    let small_window = window.viewport_size().width < th.sz(820.0);
    let full = window.is_fullscreen();
    let linux_csd = cfg!(target_os = "linux")
        && matches!(window.window_decorations(), Decorations::Client { .. });
    let words = app.store.settings.comics_reader.words;
    let (_, name) = c.reader.now.number();
    let more = if name.is_empty() {
        c.place()
    } else {
        format!("{} · {name}", c.place())
    };
    let title = if c.reader.title.is_empty() {
        "Bilibili Manga".to_owned()
    } else {
        c.reader.title.clone()
    };
    div()
        .occlude()
        .w_full()
        .h(th.sz(BAR))
        .pl(px(14.0))
        .pr(px(if cfg!(windows) || linux_csd {
            0.0
        } else {
            14.0
        }))
        .bg(rth.bar())
        .border_b_1()
        .border_color(rth.border())
        .flex()
        .items_center()
        .gap(px(8.0))
        .child(
            div()
                .flex()
                .flex_shrink()
                .min_w_0()
                .items_center()
                .gap(px(10.0))
                .child(
                    bar_button("bili-exit", None, Some(Icon::Back), false, rth, th)
                        .tooltip(tip("All chapters (Esc)", th.dark))
                        .on_click(cx.listener(|app, _, _, cx| app.close_chapter(cx))),
                )
                .child(zh(
                    app,
                    div()
                        .min_w_0()
                        .truncate()
                        .text_size(gpui::rems(14.0 / 16.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rth.text())
                        .child(title),
                ))
                .when(!small_window, |d| {
                    d.child(zh(
                        app,
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(gpui::rems(12.5 / 16.0))
                            .text_color(rth.muted())
                            .child(more),
                    ))
                }),
        )
        .child(title_drag(window.is_maximized()))
        .child(
            div()
                .flex()
                .flex_shrink_0()
                .items_center()
                .gap(px(4.0))
                .child(
                    bar_button(
                        "bili-lang",
                        (!small_window).then_some(lang.spec().native),
                        Some(Icon::Languages),
                        c.panel == Some(Panel::Account),
                        rth,
                        th,
                    )
                    .child(icon(Icon::Expand, 11.0, false, rth.subtle()))
                    .tooltip(tip("The language of this comic", th.dark))
                    .on_click(cx.listener(|app, _, _, cx| {
                        app.toggle_chapter_panel(Panel::Account, cx);
                    })),
                )
                .child(
                    bar_button(
                        "bili-words",
                        (!small_window).then_some("Unknown words"),
                        Some(if words {
                            Icon::MarkUnknown
                        } else {
                            Icon::Hidden
                        }),
                        words,
                        rth,
                        th,
                    )
                    .tooltip(tip("Mark words you don’t know (Ctrl+U)", th.dark))
                    .on_click(cx.listener(|app, _, _, cx| app.toggle_web_words(cx))),
                )
                .child(
                    bar_button(
                        "bili-chapters",
                        None,
                        Some(Icon::Contents),
                        c.panel == Some(Panel::Chapters),
                        rth,
                        th,
                    )
                    .tooltip(tip("Chapters", th.dark))
                    .on_click(cx.listener(|app, _, _, cx| {
                        app.toggle_chapter_panel(Panel::Chapters, cx);
                    })),
                )
                .child(
                    bar_button(
                        "bili-view",
                        None,
                        Some(Icon::PageLayout),
                        c.panel == Some(Panel::Settings),
                        rth,
                        th,
                    )
                    .tooltip(tip("Pages, direction and more", th.dark))
                    .on_click(cx.listener(|app, _, _, cx| {
                        app.toggle_chapter_panel(Panel::Settings, cx);
                    })),
                )
                .child(
                    bar_button(
                        "bili-full",
                        None,
                        Some(if full {
                            Icon::ExitFullScreen
                        } else {
                            Icon::FullScreen
                        }),
                        false,
                        rth,
                        th,
                    )
                    .tooltip(tip(
                        if full {
                            "Leave full screen (F11)"
                        } else {
                            "Full screen (F11)"
                        },
                        th.dark,
                    ))
                    .on_click(cx.listener(|app, _, window, cx| {
                        app.toggle_web_full_screen(window, cx);
                    })),
                )
                .when(!full, |d| {
                    let (max, controls) = (window.is_maximized(), window.window_controls());
                    window_buttons(d, max, linux_csd, controls, rth, th, cx)
                }),
        )
}

fn render_chapter_bottom(
    app: &YeduApp,
    rth: &ReaderTheme,
    th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> Div {
    let Some(c) = chapter(app) else {
        return div();
    };
    let now = &c.reader.now;
    let there = now.ready && now.pages > 0;
    let last = now.pages.saturating_sub(1).max(1) as f32;
    let along = if there {
        (now.page.saturating_sub(1) as f32 / last).min(1.0)
    } else {
        0.0
    };
    let label = if there {
        format!("{} / {}", now.page.max(1), now.pages)
    } else {
        "– / –".to_owned()
    };
    let ent = cx.entity();
    let knob = 14.0;
    let slider = div()
        .id("bili-slider")
        .relative()
        .flex_1()
        .h(th.sz(28.0))
        .cursor(CursorStyle::PointingHand)
        .child(
            canvas(
                move |bounds, _, cx| {
                    ent.update(cx, |app, _| {
                        let page = app.web.page.as_mut().and_then(OpenPage::chapter_mut);
                        if let Some(c) = page {
                            c.slider = bounds;
                        }
                    });
                },
                |_, (), _, _| {},
            )
            .absolute()
            .size_full(),
        )
        .child(
            div()
                .absolute()
                .top(th.sz(12.0))
                .left_0()
                .right_0()
                .h(px(4.0))
                .rounded_full()
                .bg(with_alpha(rth.muted(), 0.28)),
        )
        .child(
            div()
                .absolute()
                .top(th.sz(12.0))
                .left_0()
                .w(gpui::relative(along))
                .h(px(4.0))
                .rounded_full()
                .bg(rth.accent()),
        )
        .child(
            div()
                .absolute()
                .top(th.sz(12.0) + px(2.0 - knob / 2.0))
                .left(gpui::relative(along))
                .ml(px(-knob / 2.0))
                .size(px(knob))
                .rounded_full()
                .bg(rth.accent()),
        )
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|app, ev: &MouseDownEvent, _, cx| {
                app.close_all_popups();
                let page = app.web.page.as_mut().and_then(OpenPage::chapter_mut);
                if let Some(c) = page {
                    c.sliding = c.reader.now.ready;
                    slide(app, ev.position.x, cx);
                }
                cx.stop_propagation();
            }),
        );
    let (prev, next, at_end) = (now.prev, now.next, c.reader.at_end());
    div()
        .occlude()
        .w_full()
        .h(th.sz(BAR))
        .px(px(14.0))
        .bg(rth.bar())
        .border_t_1()
        .border_color(rth.border())
        .flex()
        .items_center()
        .gap(px(12.0))
        .child(
            bar_button(
                "bili-prev-chapter",
                None,
                Some(Icon::PrevChapter),
                false,
                rth,
                th,
            )
            .when(!prev, |d| d.opacity(0.35))
            .tooltip(tip("Previous chapter", th.dark))
            .on_click(cx.listener(|app, _, _, cx| app.next_chapter(false, cx))),
        )
        .child(
            bar_button("bili-prev", None, Some(Icon::Previous), false, rth, th)
                .tooltip(tip("Turn left (←)", th.dark))
                .on_click(cx.listener(|app, _, _, cx| app.turn_chapter(-1, true, cx))),
        )
        .child(slider)
        .child(
            div()
                .flex_shrink_0()
                .text_size(gpui::rems(13.0 / 16.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rth.text())
                .child(label),
        )
        .child(
            bar_button("bili-next", None, Some(Icon::Next), false, rth, th)
                .tooltip(tip("Turn right (→)", th.dark))
                .on_click(cx.listener(|app, _, _, cx| app.turn_chapter(1, true, cx))),
        )
        .child(
            bar_button(
                "bili-next-chapter",
                Some("Next chapter"),
                None,
                at_end,
                rth,
                th,
            )
            .when(!next, |d| d.opacity(0.35))
            .child(icon(Icon::NextChapter, 12.0, false, rth.subtle()))
            .on_click(cx.listener(|app, _, _, cx| app.next_chapter(true, cx))),
        )
}

fn render_chapter_menu(
    app: &YeduApp,
    rth: &ReaderTheme,
    th: &YeduTheme,
    window: &Window,
    cx: &mut Context<YeduApp>,
) -> Option<Div> {
    let c = chapter(app)?;
    let menu = match c.panel? {
        Panel::Account => render_languages(app, th, window, cx),
        Panel::Chapters => render_chapter_list(app, c, th, window, cx),
        _ => render_settings(c, &app.comic_clock, th, window, cx),
    };
    let _ = rth;
    Some(
        div()
            .absolute()
            .inset_0()
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|app, _, _, cx| {
                    let page = app.web.page.as_mut().and_then(OpenPage::chapter_mut);
                    if let Some(c) = page {
                        c.panel = None;
                    }
                    cx.notify();
                }),
            )
            .child(menu),
    )
}

fn render_languages(
    app: &YeduApp,
    th: &YeduTheme,
    window: &Window,
    cx: &mut Context<YeduApp>,
) -> Stateful<Div> {
    let now = app.web.page.as_ref().map(|p| p.lang);
    let mut menu = menu_place(150.0, th, window).flex().flex_col();
    for lang in Lang::ALL {
        let chosen = now == Some(lang);
        menu = menu.child(
            menu_row(
                ("bili-lang", lang as usize),
                lang.spec().native,
                Some(if chosen {
                    Icon::Confirm
                } else {
                    Icon::Languages
                }),
                None,
                th,
            )
            .on_click(cx.listener(move |app, _, _, cx| {
                let page = app.web.page.as_mut().and_then(OpenPage::chapter_mut);
                if let Some(c) = page {
                    c.panel = None;
                }
                app.set_web_lang(lang, cx);
            })),
        );
    }
    menu
}

fn render_chapter_list(
    app: &YeduApp,
    c: &Chapter,
    th: &YeduTheme,
    window: &Window,
    cx: &mut Context<YeduApp>,
) -> Stateful<Div> {
    let menu = menu_place(8.0, th, window)
        .w(th.sz(300.0))
        .flex()
        .flex_col();
    let list = c.reader.chapters.clone();
    if list.is_empty() {
        return menu.child(small("Loading…", th.muted).p(px(14.0)));
    }
    let (open, many) = (c.reader.open, list.len());
    let (font, look) = (app.chinese_ui_font_family(), *th);
    let height = th.sz(38.0);
    let rows = gpui::uniform_list(
        "bili-chapter-list",
        many,
        cx.processor(move |_, range: std::ops::Range<usize>, _, cx| {
            let th = &look;
            range
                .map(|n| {
                    let (label, locked) = &list[n];
                    let chosen = open == Some(n);
                    let hover = th.hover_fill;
                    div()
                        .id(("bili-list", n))
                        .h(height)
                        .px(px(12.0))
                        .rounded(px(7.0))
                        .cursor(CursorStyle::PointingHand)
                        .hover(move |s| s.bg(hover))
                        .when(chosen, |d| d.bg(with_alpha(th.mauve, 0.15)))
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .when_some(font.clone(), |d, f| d.font_family(f))
                                .text_size(gpui::rems(13.5 / 16.0))
                                .text_color(if chosen { th.mauve_ink } else { th.text })
                                .child(label.clone()),
                        )
                        .when(*locked, |d| {
                            d.child(icon(Icon::Locked, 13.0, false, th.muted))
                        })
                        .on_click(cx.listener(move |app, _, _, cx| {
                            app.tell_chapter(&Do::OpenChapter(n));
                            let page = app.web.page.as_mut().and_then(OpenPage::chapter_mut);
                            if let Some(c) = page {
                                c.panel = None;
                            }
                            cx.notify();
                        }))
                })
                .collect::<Vec<_>>()
        }),
    )
    .track_scroll(c.list.clone())
    .h((height * many as f32).min(window.viewport_size().height * 0.6));
    menu.child(rows)
}

fn render_settings(
    c: &Chapter,
    clock: &hanstat_comics::sitting::Clock,
    th: &YeduTheme,
    window: &Window,
    cx: &mut Context<YeduApp>,
) -> Stateful<Div> {
    let mut menu = menu_place(8.0, th, window)
        .p(th.sz(14.0))
        .flex()
        .flex_col()
        .gap(th.sz(12.0));
    let mut n = 0usize;
    for s in &c.reader.settings {
        let mut track = segmented_track(th);
        for (i, (site, label)) in s.options.iter().enumerate() {
            let chosen = s.chosen == Some(i);
            // What the comic does not allow is not offered.
            if s.fixed && !chosen {
                continue;
            }
            n += 1;
            let (name, site) = (s.name.clone(), site.clone());
            track = track.child(
                segmented_item(("bili-setting", n), label.clone(), chosen, th).on_click(
                    cx.listener(move |app, _, _, cx| {
                        app.choose_in_chapter(name.clone(), site.clone(), cx);
                    }),
                ),
            );
        }
        menu = menu.child(setting(&s.label, track, th));
    }
    let close = |app: &mut YeduApp| {
        let page = app.web.page.as_mut().and_then(OpenPage::chapter_mut);
        if let Some(c) = page {
            c.panel = None;
        }
    };
    menu.child(
        div()
            .flex()
            .flex_col()
            .child(crate::comic_clock::clock_row(clock, th, cx))
            .child(
                menu_row(
                    "bili-chapter-again",
                    "Reload the chapter",
                    Some(Icon::Refresh),
                    Some("F5"),
                    th,
                )
                .on_click(cx.listener(|app, _, _, cx| app.reload_chapter(cx))),
            )
            .child(
                menu_row(
                    "bili-chapter-original",
                    "Open the original page",
                    Some(Icon::GoToSource),
                    None,
                    th,
                )
                .on_click(cx.listener(|app, _, window, cx| app.open_original(window, cx))),
            )
            .child(
                menu_row(
                    "bili-chapter-ocr",
                    "Text recognition settings",
                    Some(Icon::Settings),
                    None,
                    th,
                )
                .on_click(cx.listener(move |app, _, _, cx| {
                    close(app);
                    app.open_settings(SettingsPage::Comics, cx);
                })),
            ),
    )
}

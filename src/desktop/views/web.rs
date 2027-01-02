//! "Read on the web": the start page, the address bar, and what is drawn over
//! a website (docs/comics-plan.md §7.1).

use crate::app::{SettingsPage, YeduApp};
use crate::components::{
    ButtonVariant, button, card, divider_h, icon_button, menu_row, popover_surface, segmented_item,
    segmented_track, text_input, tip, two_step_danger_button,
};
use crate::icons::{Icon, icon};
use crate::theme::{YeduTheme, with_alpha};
use crate::views::comic::{Look, Words, offer_card, paint_words, progress_line};
use crate::web_tab::{Section, WebMenu};
use gpui::{
    AnyElement, Context, CursorStyle, Div, Focusable, FontWeight, HitboxBehavior, IntoElement,
    MouseButton, SharedString, Window, canvas, div, prelude::*, px,
};
use hanstat_comics::store::WebPlace;
use hanstat_comics::web;
use hanstat_reading_core::lang::Lang;

const BAR: f32 = 48.0;

/// The parts of the tab, in the header of each.
pub fn sections(app: &YeduApp, th: &YeduTheme, cx: &mut Context<YeduApp>) -> Div {
    let mut track = segmented_track(th).flex_none();
    let show_bilibili = app.has_visible_lang(Lang::Zh);
    for (id, label, part) in [
        ("comics-mine", "My comics", Section::Mine),
        ("comics-bilibili", "Bilibili", Section::Bilibili),
        ("comics-web", "Web", Section::Web),
    ] {
        if part == Section::Bilibili && !show_bilibili {
            continue;
        }
        let chosen = app.web.section == part;
        track =
            track.child(segmented_item(id, label, chosen, th).on_click(
                cx.listener(move |app, _, window, cx| app.choose_section(part, window, cx)),
            ));
    }
    track
}

/// Lets clicks through the website to the element this is in, which has
/// corners of this radius.
pub fn lies_above(app: &YeduApp, radius: f32) -> impl IntoElement {
    let above = app.web.above.clone();
    canvas(
        move |bounds, _, _| above.borrow_mut().push((bounds, radius)),
        |_, (), _, _| {},
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// The last thing drawn: by now it is known what lies above the page.
pub fn place_page(cx: &mut Context<YeduApp>) -> impl IntoElement {
    let app = cx.entity();
    canvas(
        |_, _, _| (),
        move |_, (), window, cx| {
            app.update(cx, |app, cx| app.place_web(window, cx));
        },
    )
    .absolute()
    .size_0()
}

pub fn render_web(app: &mut YeduApp, window: &mut Window, cx: &mut Context<YeduApp>) -> Div {
    let th = app.theme();
    let root = div()
        .relative()
        .flex_1()
        .min_h_0()
        .w_full()
        .flex()
        .flex_col();
    if app.web_shown().is_none() {
        return root.bg(th.mantle).child(render_start(app, &th, window, cx));
    }
    app.web_look(cx);
    app.mark_web_words(cx);
    let full = app.web.full;
    root.when(!full, |d| d.child(render_bar(app, &th, window, cx)))
        .child(render_page(app, &th, cx))
        .children(render_menu(app, &th, cx))
}

// ------------------------------------------------------------------- page

pub fn render_page(app: &YeduApp, th: &YeduTheme, cx: &mut Context<YeduApp>) -> Div {
    let room = div()
        .relative()
        .flex_1()
        .min_h_0()
        .w_full()
        .overflow_hidden();
    let Some(page) = &app.web.page else {
        return room;
    };
    if let Some(why) = &page.failed {
        return room
            .bg(th.mantle)
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(12.0))
            .child(icon(Icon::Error, 30.0, false, th.muted))
            .child(
                div()
                    .text_size(gpui::rems(18.0 / 16.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(th.text)
                    .child("This page can’t be shown"),
            )
            .child(
                div()
                    .max_w(th.sz(460.0))
                    .px(px(20.0))
                    .text_center()
                    .text_size(gpui::rems(13.5 / 16.0))
                    .line_height(gpui::rems(20.0 / 16.0))
                    .text_color(th.subtext1)
                    .child(why.clone()),
            )
            .child(
                button(
                    "web-again",
                    "Try again",
                    Some(Icon::Refresh),
                    ButtonVariant::Secondary,
                    false,
                    th,
                )
                .on_click(cx.listener(|app, _, _, cx| app.web_reload(cx))),
            );
    }
    let rth = app.effective_reader_theme();
    let look = Look::new(app, &rth);
    let scale = page.scale;
    let lookup = app.active_lookup.as_ref();
    let looked_up = lookup
        .and_then(|l| Some((l, page.bubble(l.chapter_idx, l.para_idx)?)))
        .map(|(l, bubble)| {
            let ranges = l.highlight_byte_ranges.iter();
            ranges.flat_map(|r| bubble.rects(r.clone())).collect()
        })
        .unwrap_or_default();
    let words = Words {
        marks: if page.moving {
            Default::default()
        } else {
            page.words.marks.clone()
        },
        looked_up,
        selected: None,
    };
    let targets = app.reader_hover_targets.clone();
    let ent = cx.entity();
    let painter = ent.clone();
    let mut room = room.child(
        canvas(
            move |bounds, window, cx| {
                let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
                targets.register_comic(hitbox.clone());
                ent.update(cx, |app, _| app.web.area = bounds);
                hitbox
            },
            move |bounds, hitbox, window, cx| {
                painter.update(cx, |app, cx| {
                    if let Some(page) = &app.web.page {
                        page.view
                            .paint(bounds, &hitbox, &app.focus_handle, window, cx);
                    }
                });
                window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
                    paint_words(&words, &look, bounds.origin, scale, bounds, window);
                });
            },
        )
        .size_full(),
    );
    if page.loading {
        room = room.child(progress_line(
            app.reduce_motion,
            1.0,
            gpui::relative(1.0),
            &rth,
        ));
    }
    if let Some(problem) = page.problem.as_ref().filter(|_| !app.comic_later)
        && let Some(card) = offer_card(app, problem, page.lang, "this page", &rth, th, cx)
    {
        room = room.child(
            div()
                .absolute()
                .left_0()
                .right_0()
                .bottom(px(16.0))
                .flex()
                .justify_center()
                .child(card.relative().child(lies_above(app, 14.0))),
        );
    }
    room
}

// -------------------------------------------------------------------- bar

/// The address at rest: whose page it is stands out.
fn resting_address(url: &str, th: &YeduTheme) -> Div {
    let host = web::host(url).unwrap_or(url);
    let from = url.find(host).unwrap_or(0);
    let rest = url[from + host.len()..].trim_end_matches('/').to_owned();
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .overflow_hidden()
        .whitespace_nowrap()
        .text_size(gpui::rems(13.5 / 16.0))
        .child(
            div()
                .flex_none()
                .font_weight(FontWeight::MEDIUM)
                .text_color(th.text)
                .child(host.to_owned()),
        )
        .child(div().min_w_0().truncate().text_color(th.muted).child(rest))
}

fn render_bar(
    app: &YeduApp,
    th: &YeduTheme,
    window: &mut Window,
    cx: &mut Context<YeduApp>,
) -> Div {
    let Some(page) = &app.web.page else {
        return div();
    };
    let small = window.viewport_size().width < th.sz(860.0);
    let editing = app.web.address.read(cx).focus_handle(cx).is_focused(window);
    let address = if editing {
        div()
            .flex_1()
            .min_w_0()
            .child(text_input(&app.web.address, th, window, cx))
            .into_any_element()
    } else {
        let safe = page.url.starts_with("https://");
        let marked = app.web.is_bookmarked();
        div()
            .id("web-address")
            .flex_1()
            .min_w_0()
            .h(th.sz(34.0))
            .px(th.sz(11.0))
            .rounded(px(8.0))
            .bg(th.card_bg)
            .border_1()
            .border_color(th.hairline)
            .cursor(CursorStyle::IBeam)
            .flex()
            .items_center()
            .gap(th.sz(8.0))
            .on_click(cx.listener(|app, _, window, cx| app.edit_address(window, cx)))
            .child(
                div()
                    .id("web-safe")
                    .flex_none()
                    .child(icon(
                        if safe { Icon::SafeSite } else { Icon::Warning },
                        15.0,
                        false,
                        if safe { th.subtext1 } else { th.peach_ink },
                    ))
                    .tooltip(tip(
                        if safe {
                            "The connection is encrypted"
                        } else {
                            "Not encrypted: others on the way can read and change this page"
                        },
                        th.dark,
                    )),
            )
            .child(resting_address(&page.url, th))
            .child(
                div()
                    .id("web-star")
                    .flex_none()
                    .p(px(4.0))
                    .rounded(px(6.0))
                    .cursor(CursorStyle::PointingHand)
                    .hover({
                        let fill = th.hover_fill;
                        move |s| s.bg(fill)
                    })
                    .child(icon(
                        Icon::Bookmark,
                        15.5,
                        marked,
                        if marked { th.mauve_ink } else { th.subtext1 },
                    ))
                    .tooltip(tip(
                        if marked {
                            "Remove the bookmark (Ctrl+D)"
                        } else {
                            "Bookmark this page (Ctrl+D)"
                        },
                        th.dark,
                    ))
                    .on_click(cx.listener(|app, _, _, cx| {
                        cx.stop_propagation();
                        app.toggle_bookmark(cx);
                    })),
            )
            .into_any_element()
    };
    let words = app.store.settings.comics_reader.words;
    let forward = page.forward;
    div()
        .flex_none()
        .w_full()
        .h(th.sz(BAR))
        .px(px(12.0))
        .bg(th.crust)
        .border_b_1()
        .border_color(th.hairline)
        .flex()
        .items_center()
        .gap(px(6.0))
        .child(
            icon_button("web-back", Icon::Previous, false, None, th)
                .tooltip(tip(
                    if page.back {
                        "Back (Alt+←)"
                    } else {
                        "Back to the start page"
                    },
                    th.dark,
                ))
                .on_click(cx.listener(|app, _, window, cx| app.web_back(window, cx))),
        )
        .child(
            icon_button("web-forward", Icon::Next, false, None, th)
                .when(!forward, |d| d.opacity(0.4))
                .tooltip(tip("Forward (Alt+→)", th.dark))
                .on_click(cx.listener(|app, _, _, _| app.web_forward())),
        )
        .child(
            icon_button(
                "web-reload",
                if page.loading {
                    Icon::Close
                } else {
                    Icon::Refresh
                },
                false,
                None,
                th,
            )
            .tooltip(tip(
                if page.loading {
                    "Stop"
                } else {
                    "Reload (Ctrl+R)"
                },
                th.dark,
            ))
            .on_click(cx.listener(|app, _, _, cx| app.web_reload(cx))),
        )
        .child(address)
        .child(
            button(
                "web-lang",
                if small { "" } else { page.lang.spec().native },
                Some(Icon::Languages),
                ButtonVariant::Ghost,
                false,
                th,
            )
            .px(th.sz(9.0))
            .child(icon(Icon::Expand, 11.0, false, th.subtext1))
            .tooltip(tip("The language of this site", th.dark))
            .on_click(cx.listener(|app, _, _, cx| app.toggle_web_menu(WebMenu::Language, cx))),
        )
        .child(
            button(
                "web-words",
                if small { "" } else { "Unknown words" },
                Some(if words {
                    Icon::MarkUnknown
                } else {
                    Icon::Hidden
                }),
                ButtonVariant::Ghost,
                false,
                th,
            )
            .px(th.sz(9.0))
            .when(words, |d| {
                d.bg(with_alpha(th.mauve, if th.dark { 0.18 } else { 0.13 }))
                    .text_color(th.mauve_ink)
            })
            .tooltip(tip("Mark words you don’t know (Ctrl+U)", th.dark))
            .on_click(cx.listener(|app, _, _, cx| app.toggle_web_words(cx))),
        )
        .child(
            icon_button("web-more", Icon::More, false, None, th)
                .tooltip(tip("More", th.dark))
                .on_click(cx.listener(|app, _, _, cx| app.toggle_web_menu(WebMenu::More, cx))),
        )
}

fn render_menu(app: &YeduApp, th: &YeduTheme, cx: &mut Context<YeduApp>) -> Option<Div> {
    let menu = app.web.menu?;
    let page = app.web.page.as_ref()?;
    let surface = popover_surface(th)
        .occlude()
        .absolute()
        .top(th.sz(BAR + 4.0))
        .flex()
        .flex_col()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
    let surface = match menu {
        WebMenu::Language => {
            let mut list = surface.right(th.sz(150.0));
            for lang in app.visible_languages(&[page.lang]) {
                let chosen = page.lang == lang;
                list = list.child(
                    menu_row(
                        ("web-lang", lang as usize),
                        lang.spec().native,
                        Some(if chosen {
                            Icon::Confirm
                        } else {
                            Icon::Languages
                        }),
                        None,
                        th,
                    )
                    .on_click(cx.listener(move |app, _, _, cx| app.set_web_lang(lang, cx))),
                );
            }
            list
        }
        WebMenu::More => {
            let site = web::site(&page.url).unwrap_or_default();
            surface
                .right(px(10.0))
                .child(
                    menu_row("web-start", "Start page", Some(Icon::Home), None, th)
                        .on_click(cx.listener(|app, _, window, cx| app.close_web(window, cx))),
                )
                .child(
                    menu_row(
                        "web-full",
                        "Full screen",
                        Some(Icon::FullScreen),
                        Some("F11"),
                        th,
                    )
                    .on_click(cx.listener(|app, _, window, cx| {
                        app.web.menu = None;
                        app.toggle_web_full_screen(window, cx);
                    })),
                )
                .child(crate::comic_clock::clock_row(&app.comic_clock, th, cx))
                .child(
                    menu_row(
                        "web-settings",
                        "Text recognition settings",
                        Some(Icon::Settings),
                        None,
                        th,
                    )
                    .on_click(cx.listener(|app, _, _, cx| {
                        app.web.menu = None;
                        app.open_settings(SettingsPage::Comics, cx);
                    })),
                )
                .child(divider_h(th).my(px(4.0)))
                .child(
                    menu_row(
                        "web-clear-site",
                        format!("Clear data of {site}"),
                        Some(Icon::Delete),
                        None,
                        th,
                    )
                    .tooltip(tip(
                        "Cookies, visits and recognised text. You will be signed out there.",
                        th.dark,
                    ))
                    .on_click(
                        cx.listener(|app, _, window, cx| app.clear_web_data(false, window, cx)),
                    ),
                )
        }
    };
    // A click anywhere else closes it.
    Some(
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|app, _, _, cx| {
                    app.web.menu = None;
                    cx.notify();
                }),
            )
            .child(surface),
    )
}

// ------------------------------------------------------------- start page

fn heading(text: &'static str, th: &YeduTheme) -> Div {
    div()
        .pt(px(14.0))
        .text_size(gpui::rems(14.0 / 16.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(th.text)
        .child(text)
}

fn place_row(
    n: usize,
    place: &WebPlace,
    bookmark: bool,
    th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> AnyElement {
    let (open, remove) = (place.url.clone(), place.url.clone());
    let host = web::site(&place.url).unwrap_or_default();
    let title = if place.title.trim().is_empty() {
        host.clone()
    } else {
        place.title.clone()
    };
    let group: SharedString = format!("web-place-{bookmark}-{n}").into();
    let fill = th.hover_fill;
    div()
        .id((if bookmark { "web-kept" } else { "web-seen" }, n))
        .group(group.clone())
        .px(th.sz(12.0))
        .h(th.sz(42.0))
        .rounded(px(8.0))
        .cursor(CursorStyle::PointingHand)
        .hover(move |s| s.bg(fill))
        .flex()
        .items_center()
        .gap(th.sz(11.0))
        .child(icon(
            if bookmark {
                Icon::Bookmark
            } else {
                Icon::Website
            },
            15.0,
            bookmark,
            if bookmark { th.mauve_ink } else { th.muted },
        ))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(gpui::rems(13.5 / 16.0))
                .text_color(th.text)
                .child(title),
        )
        .child(
            div()
                .flex_none()
                .max_w(th.sz(220.0))
                .truncate()
                .text_size(gpui::rems(12.0 / 16.0))
                .text_color(th.muted)
                .child(host),
        )
        .when(bookmark, |d| {
            d.child(
                div()
                    .id(("web-remove", n))
                    .flex_none()
                    .p(px(4.0))
                    .rounded(px(6.0))
                    .invisible()
                    .group_hover(group, |s| s.visible())
                    .child(icon(Icon::Close, 12.0, false, th.muted))
                    .tooltip(tip("Remove the bookmark", th.dark))
                    .on_click(cx.listener(move |app, _, _, cx| {
                        cx.stop_propagation();
                        app.remove_bookmark(remove.clone(), cx);
                    })),
            )
        })
        .on_click(cx.listener(move |app, _, window, cx| app.open_web(open.clone(), window, cx)))
        .into_any_element()
}

fn render_start(
    app: &YeduApp,
    th: &YeduTheme,
    window: &mut Window,
    cx: &mut Context<YeduApp>,
) -> impl IntoElement {
    let small = |text: String, color| {
        div()
            .text_size(gpui::rems(13.0 / 16.0))
            .line_height(gpui::rems(19.0 / 16.0))
            .text_color(color)
            .child(text)
    };
    let header = div()
        .flex()
        .items_center()
        .gap(px(18.0))
        .child(
            div()
                .text_size(gpui::rems(26.0 / 16.0))
                .line_height(th.sz(34.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(th.text)
                .child("Comics"),
        )
        .child(sections(app, th, cx));
    let fill = th.hover_fill;
    let bilibili = card(th)
        .id("web-bilibili")
        .cursor(CursorStyle::PointingHand)
        .hover(move |s| s.bg(fill))
        .p(th.sz(16.0))
        .flex()
        .items_center()
        .gap(th.sz(14.0))
        .child(icon(Icon::Comics, 26.0, false, th.mauve_ink))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .text_size(gpui::rems(15.0 / 16.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(th.text)
                        .child("Bilibili Manga"),
                )
                .child(small("manga.bilibili.com · Chinese".into(), th.muted)),
        )
        .child(icon(Icon::Next, 14.0, false, th.muted))
        .on_click(cx.listener(|app, _, window, cx| {
            app.choose_section(Section::Bilibili, window, cx);
        }));
    let left = app.web_left_at().map(str::to_owned);
    let starting = app.web.opening.is_some();
    let mut page = div()
        .w_full()
        .max_w(th.sz(760.0))
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(text_input(&app.web.address, th, window, cx))
        .child(small(
            "Hover a word in a comic’s picture, or in the page’s own text, to look it up. Pictures are read on this computer."
                .into(),
            th.subtext1,
        ))
        .when(starting, |d| {
            d.child(small("Opening…".into(), th.mauve_ink))
        })
        .when_some(app.web.problem.clone(), |d, why| {
            let why = format!("The page could not be opened. {why}");
            d.child(small(why, th.red_ink))
        })
        .when_some(left, |d, url| {
            let host = web::site(&url).unwrap_or_default();
            d.child(
                div().flex().child(
                    button(
                        "web-go-on",
                        format!("Go on reading at {host}"),
                        Some(Icon::Reader),
                        ButtonVariant::Primary,
                        starting,
                        th,
                    )
                    .on_click(cx.listener(move |app, _, window, cx| {
                        app.open_web(url.clone(), window, cx);
                    })),
                ),
            )
        })
        .when(app.has_visible_lang(Lang::Zh), |d| d.child(bilibili));
    if !app.web.bookmarks.is_empty() {
        page = page.child(heading("Bookmarks", th));
        for (n, place) in app.web.bookmarks.iter().enumerate() {
            page = page.child(place_row(n, place, true, th, cx));
        }
    }
    if !app.web.visited.is_empty() {
        page = page.child(heading("Last visited", th));
        for (n, place) in app.web.visited.iter().take(10).enumerate() {
            page = page.child(place_row(n, place, false, th, cx));
        }
    }
    let sure = app.web.sure;
    page = page.child(
        div().pt(px(18.0)).flex().child(
            two_step_danger_button(
                "web-clear-all",
                "Clear web data",
                "Clear cookies, visits and recognised text",
                Some(Icon::Delete),
                sure,
                th,
            )
            .on_click(cx.listener(move |app, _, window, cx| {
                if sure {
                    app.clear_web_data(true, window, cx);
                } else {
                    app.web.sure = true;
                    cx.notify();
                }
            })),
        ),
    );
    div()
        .id("web-start")
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .px(px(32.0))
        .pt(px(26.0))
        .pb(px(40.0))
        .flex()
        .flex_col()
        .gap(px(28.0))
        .child(header)
        .child(div().flex().justify_center().child(page))
}

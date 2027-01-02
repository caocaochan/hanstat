//! "Edit book", the cover part it shares with the details of a comic, and the
//! covers a picture can be dropped on.

use crate::app::YeduApp;
use crate::app::edit_book::NameField;
use crate::components::{
    ButtonVariant, bind_nested_uniform_list_scroll, book_cover, button, icon_button, kicker,
    modal_frame, popover_surface, segmented_item, segmented_track, text_input, tip,
};
use crate::cover_panel::{CoverPanel, Given, Pick, Tile, WIDE, picture_in};
use crate::icons::{Icon, icon};
use crate::store::book_fallback_accent;
use crate::text_input::TextInput;
use crate::theme::{YeduTheme, with_alpha};
use gpui::{
    Context, CursorStyle, Div, Entity, ExternalPaths, FontWeight, KeyDownEvent, MouseButton,
    MouseDownEvent, ObjectFit, ScrollWheelEvent, SharedString, Stateful, Window, deferred, div,
    img, prelude::*, px,
};

/// Tiles beside each other in the grid of choices.
const ACROSS: usize = 7;
const GAP: f32 = 10.0;

/// Whose cover something shows.
#[derive(Clone)]
pub enum Whose {
    Book(String),
    Comic(String),
}

/// Lets a picture be dropped on what shows a book or a comic. Other files
/// are opened as everywhere else.
pub fn takes_cover(
    el: Stateful<Div>,
    whose: Whose,
    th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> Stateful<Div> {
    let tint = with_alpha(th.mauve, 0.16);
    el.drag_over::<ExternalPaths>(move |style, files, _, _| match picture_in(files) {
        Some(_) => style.bg(tint),
        None => style,
    })
    .on_drop(cx.listener(move |app, files: &ExternalPaths, _, cx| {
        cx.stop_propagation();
        let Some(file) = picture_in(files).filter(|_| app.active_modal.is_none()) else {
            app.handle_dropped_paths(files, cx);
            return;
        };
        let given = Given::File(file);
        match &whose {
            Whose::Book(id) => app.edit_book(id, Some(given), cx),
            Whose::Comic(id) => {
                app.show_comic_details(id, false, cx);
                app.give_cover(given, cx);
            }
        }
    }))
}

/// Lies over a cover in `group` while a picture is held above it.
pub fn drop_label(group: SharedString, label: impl Into<SharedString>, th: &YeduTheme) -> Div {
    div()
        .absolute()
        .inset_0()
        .rounded(px(8.0))
        .border_2()
        .border_color(th.mauve)
        .bg(with_alpha(th.base, 0.78))
        .flex()
        .items_center()
        .justify_center()
        .p(px(4.0))
        .text_center()
        .text_size(th.sz(12.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(th.mauve_ink)
        .child(label.into())
        .invisible()
        .can_drop(|dragged, _, _| {
            let files = dragged.downcast_ref::<ExternalPaths>();
            files.and_then(picture_in).is_some()
        })
        .group_drag_over::<ExternalPaths>(group, |s| s.visible())
}

/// The pencil on a cover that opens its dialog.
pub fn pencil(group: SharedString, th: &YeduTheme) -> Div {
    div()
        .absolute()
        .right(px(5.0))
        .bottom(px(5.0))
        .w(th.sz(22.0))
        .h(th.sz(22.0))
        .rounded_full()
        .bg(with_alpha(th.base, 0.92))
        .border_1()
        .border_color(th.popover_border)
        .flex()
        .items_center()
        .justify_center()
        .invisible()
        .group_hover(group, |s| s.visible())
        .child(icon(Icon::Edit, 12.0, false, th.text))
}

/// What a title card shows.
pub struct Card {
    pub id: String,
    pub title: String,
}

fn small(text: impl Into<SharedString>, color: gpui::Hsla, th: &YeduTheme) -> Div {
    div()
        .text_size(th.sz(12.0))
        .line_height(th.sz(17.0))
        .text_color(color)
        .child(text.into())
}

/// The cover as it will be, large and as in the Library's rows.
pub fn preview(
    panel: &Entity<CoverPanel>,
    card: &Card,
    choosing: bool,
    th: &YeduTheme,
    window: &Window,
    cx: &mut Context<YeduApp>,
) -> Div {
    let (image, movable, whole, fits, blurry, right_way, dragging, focus) =
        panel.update(cx, |p, _| {
            let image = match p.pick {
                Pick::Original => p.own(),
                Pick::Card => None,
                Pick::Picture(_) => p.cut(),
            };
            let picture = p.picture();
            let size = picture.map(|p| p.size());
            (
                image,
                p.is_movable(),
                picture.is_some_and(|p| p.whole),
                size.is_none_or(|(w, h)| hanstat::covers::is_cover_shaped(w, h)),
                p.is_blurry(),
                size.is_some_and(|(w, h)| w > h),
                p.is_dragging(),
                p.focus.clone(),
            )
        });
    let accent = book_fallback_accent(&card.id, th);
    let width = WIDE * th.ui_scale;
    let shown = |w: f32, h: f32| book_cover(&card.title, image.clone(), accent, w, h, false, th);
    let on_panel = |f: fn(&mut CoverPanel, &mut Context<CoverPanel>)| {
        let panel = panel.clone();
        move |_: &gpui::ClickEvent, _: &mut Window, cx: &mut gpui::App| panel.update(cx, f)
    };
    let focused = focus.is_focused(window);
    let big = div()
        .id("cover-preview")
        .relative()
        .rounded(px(11.0))
        .track_focus(&focus)
        .tab_index(0)
        .when(focused && movable, |d| {
            d.child(
                div()
                    .absolute()
                    .inset(px(-4.0))
                    .rounded(px(14.0))
                    .border_2()
                    .border_color(with_alpha(th.mauve, 0.7)),
            )
        })
        .when(movable, |d| {
            let cursor = if dragging {
                CursorStyle::ClosedHand
            } else {
                CursorStyle::OpenHand
            };
            let (down, wheel, keys) = (panel.clone(), panel.clone(), panel.clone());
            d.cursor(cursor)
                .on_mouse_down(MouseButton::Left, move |ev: &MouseDownEvent, _, cx| {
                    down.update(cx, |p, cx| match ev.click_count {
                        2 => p.reset(cx),
                        _ => p.start_drag(ev.position, cx),
                    });
                })
                .on_scroll_wheel(move |ev: &ScrollWheelEvent, _, cx| {
                    let by = f32::from(ev.delta.pixel_delta(px(40.0)).y);
                    wheel.update(cx, |p, cx| p.zoom((by / 900.0).exp(), cx));
                    cx.stop_propagation();
                })
                .on_key_down(move |ev: &KeyDownEvent, _, cx| {
                    if ev.keystroke.modifiers.control || ev.keystroke.modifiers.platform {
                        return;
                    }
                    keys.update(cx, |p, cx| {
                        match ev.keystroke.key.as_str() {
                            "left" => p.nudge(-0.04, 0.0, cx),
                            "right" => p.nudge(0.04, 0.0, cx),
                            "up" => p.nudge(0.0, -0.04, cx),
                            "down" => p.nudge(0.0, 0.04, cx),
                            "+" | "=" => p.zoom(1.1, cx),
                            "-" => p.zoom(1.0 / 1.1, cx),
                            "0" => p.reset(cx),
                            _ => return,
                        }
                        cx.stop_propagation();
                    });
                })
        })
        .child(shown(width, width * 1.5));
    let row = 34.0 * th.ui_scale;
    let covers = div().flex().items_end().gap(th.sz(14.0)).child(big).child(
        div()
            .id("cover-in-a-row")
            .tooltip(tip("In the Library's rows", th.dark))
            .child(shown(row, row * 48.0 / 34.0)),
    );
    let ways = (!fits).then(|| {
        segmented_track(th)
            .child(
                segmented_item("cover-fill", "Fill", !whole, th)
                    .on_click(on_panel(|p, cx| p.set_whole(false, cx))),
            )
            .child(
                segmented_item("cover-whole", "Whole picture", whole, th)
                    .on_click(on_panel(|p, cx| p.set_whole(true, cx))),
            )
    });
    let (hint, color) = match (movable, right_way) {
        _ if blurry => ("This picture is small and may look blurry.", th.yellow_ink),
        (true, true) => ("Drag to choose the part. Scroll to zoom.", th.muted),
        (true, false) => ("Drag to move, scroll to zoom.", th.muted),
        _ => ("You can also drop a picture here.", th.muted),
    };
    div()
        .flex_none()
        .w(th.sz(WIDE + 48.0))
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(covers)
        // As high as with both rows and two lines of text while choosing:
        // what is below must not move under the pointer.
        .child(
            div()
                .when(choosing, |d| d.min_h(th.sz(78.0)))
                .flex()
                .flex_col()
                .gap(px(10.0))
                .children(ways.map(|w| div().flex().child(w)))
                .child(small(hint, color, th)),
        )
}

/// Where a cover can come from.
pub fn choices(
    panel: &Entity<CoverPanel>,
    card: Card,
    search: String,
    th: &YeduTheme,
    window: &Window,
    cx: &mut Context<YeduApp>,
) -> Div {
    let p = panel.read(cx);
    let (copied, online) = (p.copied.is_some(), p.went_online);
    let (opening, unpacked, lost) = (p.opening, p.unpacked(), p.is_out_of_reach());
    let (comic, reading, said, scroll) =
        (p.is_comic(), p.reading, p.said.clone(), p.scroll.clone());
    let tiles = p.tiles();
    let (pick, paste, web) = (panel.clone(), panel.clone(), panel.clone());
    let paste_as = if copied {
        ButtonVariant::Primary
    } else {
        ButtonVariant::Secondary
    };
    let find = button(
        "cover-online",
        "Find online",
        Some(Icon::Website),
        ButtonVariant::Secondary,
        false,
        th,
    )
    .tooltip(tip(
        "Opens an image search for this title and author in your browser",
        th.dark,
    ))
    .on_click(move |_, _, cx| {
        cx.open_url(&search);
        web.update(cx, |p, cx| {
            p.went_online = true;
            cx.notify();
        });
    });
    let buttons = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(8.0))
        .child(
            button(
                "cover-file",
                "Choose picture…",
                Some(Icon::Picture),
                ButtonVariant::Secondary,
                false,
                th,
            )
            .on_click(move |_, _, cx| pick.update(cx, |p, cx| p.choose_file(cx))),
        )
        .child(
            button(
                "cover-paste",
                "Paste copied picture",
                Some(Icon::Paste),
                paste_as,
                false,
                th,
            )
            .on_click(move |_, _, cx| paste.update(cx, |p, cx| p.paste(cx))),
        )
        .child(find);
    let note = if let Some(done) = unpacked {
        Some(format!("Unpacking the comic… {done}%"))
    } else if opening {
        Some("Looking for pictures…".to_owned())
    } else if lost && comic {
        Some("The comic's file can't be reached, so its pages can't be shown.".to_owned())
    } else if reading {
        Some("Reading the picture…".to_owned())
    } else if online && !copied {
        Some("Copy a picture in the browser, come back and paste it.".to_owned())
    } else {
        None
    };

    // The dialog is 720 wide, with 20 on both sides.
    let tile_w = ((680.0 - GAP * (ACROSS as f32 - 1.0)) / ACROSS as f32 * th.ui_scale).floor();
    let row_h = tile_w * 1.5 + 20.0 * th.ui_scale + GAP;
    let rows = tiles.len().div_ceil(ACROSS);
    // Half a row more shows that there are more.
    let high = if rows > 1 { 1.6 } else { 1.0 } * row_h;
    let (list_of, th2) = (panel.clone(), *th);
    let pixels = (tile_w * window.scale_factor()).ceil() as u32;
    let list = gpui::uniform_list("cover-choices", rows, move |range, _, cx| {
        let th = &th2;
        list_of.update(cx, |p, cx| {
            p.begin_thumbs();
            let drawn: Vec<Div> = range
                .map(|row| {
                    let these = tiles.iter().skip(row * ACROSS).take(ACROSS);
                    let mut line = div().h(px(row_h)).flex().gap(px(GAP));
                    for (i, tile) in these.enumerate() {
                        let at = row * ACROSS + i;
                        line = line.child(choice(p, &list_of, at, *tile, &card, tile_w, th));
                    }
                    line
                })
                .collect();
            p.make_thumbs(pixels, cx);
            drawn
        })
    })
    .h(px(high));
    div()
        .flex()
        .flex_col()
        .gap(px(12.0))
        .child(kicker("COVER", th.muted))
        .child(buttons)
        .children(said.map(|s| small(s, th.red_ink, th)))
        .children(note.map(|n| small(n, th.subtext1, th)))
        .child(bind_nested_uniform_list_scroll(list, scroll))
}

fn choice(
    p: &mut CoverPanel,
    panel: &Entity<CoverPanel>,
    at: usize,
    tile: Tile,
    card: &Card,
    width: f32,
    th: &YeduTheme,
) -> Stateful<Div> {
    let height = width * 1.5;
    let accent = book_fallback_accent(&card.id, th);
    let drawn = |image| book_cover(&card.title, image, accent, width, height, false, th);
    let place = |inside: Div| {
        inside
            .w(px(width))
            .h(px(height))
            .rounded(px(6.0))
            .overflow_hidden()
            .bg(th.crust)
            .flex()
            .items_center()
            .justify_center()
    };
    let whole = |image: Option<_>| {
        place(div()).children(image.map(|i| img(i).size_full().object_fit(ObjectFit::Contain)))
    };
    let later = p.later();
    let (inside, label): (Div, String) = match tile {
        Tile::Original => {
            let label = if p.is_comic() {
                "First page"
            } else {
                "Original"
            };
            (drawn(p.own()), label.into())
        }
        Tile::Card => (drawn(None), "Title card".into()),
        Tile::Mine => (whole(p.mine()), "Your picture".into()),
        Tile::Inside(i) => {
            let label = if p.is_comic() {
                format!("Page {}", i + 1)
            } else {
                String::new()
            };
            (whole(p.thumb(i)), label)
        }
        Tile::Later => {
            let text = match (p.is_comic(), later) {
                (true, 1) => "1 page you haven't read".to_owned(),
                (true, n) => format!("{n} pages you haven't read"),
                (false, n) => format!("{n} from chapters you haven't read"),
            };
            let text = small(text, th.subtext1, th).text_center().px(px(6.0));
            let eye = icon(Icon::Reveal, 16.0, false, th.subtext1);
            let both = place(div()).flex_col().gap(px(6.0)).child(eye).child(text);
            (both, String::new())
        }
    };
    let picked = p.is_picked(tile);
    let ring = if picked {
        th.mauve
    } else {
        with_alpha(th.mauve, 0.0)
    };
    let hover = with_alpha(th.mauve, 0.45);
    let panel = panel.clone();
    div()
        .id(("cover-choice", at))
        .flex()
        .flex_col()
        .gap(px(3.0))
        .w(px(width))
        .cursor(CursorStyle::PointingHand)
        .on_click(move |_, _, cx| panel.update(cx, |p, cx| p.choose(tile, cx)))
        .child(
            div()
                .relative()
                .child(inside)
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .rounded(px(6.0))
                        .border_2()
                        .border_color(ring)
                        .when(!picked, |d| d.hover(move |s| s.border_color(hover))),
                )
                .when(picked, |d| {
                    d.child(
                        div()
                            .absolute()
                            .right(px(5.0))
                            .top(px(5.0))
                            .w(th.sz(18.0))
                            .h(th.sz(18.0))
                            .rounded_full()
                            .bg(th.mauve)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(icon(Icon::Confirm, 11.0, true, th.on_accent)),
                    )
                }),
        )
        .child(
            div()
                .h(th.sz(16.0))
                .text_size(th.sz(11.0))
                .text_center()
                .truncate()
                .text_color(if picked { th.mauve_ink } else { th.muted })
                .child(label),
        )
}

pub fn labelled(label: &'static str, control: impl IntoElement, th: &YeduTheme) -> Div {
    div()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(small(label, th.subtext1, th))
        .child(control)
}

/// A field for a name, with those in the Library that go on with it.
pub fn name_field(
    app: &YeduApp,
    field: NameField,
    input: &Entity<TextInput>,
    comics: bool,
    th: &YeduTheme,
    window: &Window,
    cx: &mut Context<YeduApp>,
) -> Div {
    let focused = input.read(cx).is_focused(window);
    let typed = input.read(cx).value.clone();
    let names = match focused {
        true => app.known_names(field, &typed, comics),
        false => Vec::new(),
    };
    let label = match field {
        NameField::Author => "Author",
        NameField::Series => "Series",
    };
    let list = (!names.is_empty()).then(|| {
        let mut list = popover_surface(th).w_full().occlude().flex().flex_col();
        for (i, name) in names.into_iter().enumerate() {
            let (input, hover) = (input.clone(), th.hover_fill);
            let set = name.clone();
            list = list.child(
                div()
                    .id(("known-name", i))
                    .px(px(10.0))
                    .py(px(6.0))
                    .rounded(px(7.0))
                    .cursor(CursorStyle::PointingHand)
                    .hover(move |s| s.bg(hover))
                    .text_size(th.sz(13.0))
                    .text_color(th.text)
                    .truncate()
                    // Before the field loses the focus, and this list with it.
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |app, _, window, cx| {
                            cx.stop_propagation();
                            window.prevent_default();
                            input.update(cx, |t, _| t.set_value(set.clone()));
                            app.name_chosen(field);
                            cx.notify();
                        }),
                    )
                    .child(name),
            );
        }
        deferred(
            div()
                .absolute()
                .top(th.sz(58.0))
                .left_0()
                .right_0()
                .child(list),
        )
        .with_priority(2)
    });
    let control = text_input(input, th, window, cx);
    labelled(label, control, th).relative().children(list)
}

fn link(id: &'static str, label: &'static str, th: &YeduTheme) -> Stateful<Div> {
    button(id, label, None, ButtonVariant::Ghost, false, th)
        .flex_none()
        .h(th.sz(24.0))
        .px(th.sz(8.0))
        .text_size(th.sz(12.0))
}

/// "In the file: …" with a way back to it.
fn from_file(
    id: &'static str,
    theirs: &str,
    use_it: fn(&mut YeduApp, &mut Context<YeduApp>),
    th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> Div {
    let said = match theirs {
        "" => "In the file: none".to_owned(),
        t => format!("In the file: {t}"),
    };
    div()
        .flex()
        .items_center()
        .gap(px(8.0))
        .child(small(said, th.muted, th).min_w_0().truncate())
        .child(link(id, "Use this", th).on_click(cx.listener(move |app, _, _, cx| use_it(app, cx))))
}

pub fn render(
    app: &YeduApp,
    th: &YeduTheme,
    window: &Window,
    cx: &mut Context<YeduApp>,
) -> Option<Div> {
    let e = app.book_edit.as_ref()?;
    let read = |t: &Entity<TextInput>, cx: &Context<YeduApp>| t.read(cx).value.trim().to_owned();
    let (title, author) = (read(&e.title, cx), read(&e.author, cx));
    let series = read(&e.series, cx);
    let (lang, panel) = (e.lang, e.cover.clone());
    let card = |title: &str| Card {
        id: e.id.clone(),
        title: title.to_owned(),
    };
    let font = lang.is_zh().then(|| app.chinese_ui_font_family()).flatten();
    let title_field = div()
        .when_some(font, |d, f| d.font_family(f))
        .child(text_input(&e.title, th, window, cx));
    let title_part = labelled("Title", title_field, th).when(
        !e.file_title.is_empty() && title != e.file_title,
        |d| {
            let back = |app: &mut YeduApp, cx: &mut Context<YeduApp>| app.use_file_title(cx);
            d.child(from_file("title-of-file", &e.file_title, back, th, cx))
        },
    );
    let theirs = e.file_author.as_deref().unwrap_or_default();
    let author_part = name_field(app, NameField::Author, &e.author, false, th, window, cx).when(
        e.file_author.is_some() && author != theirs,
        |d| {
            let back = |app: &mut YeduApp, cx: &mut Context<YeduApp>| app.use_file_author(cx);
            d.child(from_file("author-of-file", theirs, back, th, cx))
        },
    );
    let series_part = div()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(
            div()
                .flex()
                .gap(px(12.0))
                .child(
                    name_field(app, NameField::Series, &e.series, false, th, window, cx).flex_1(),
                )
                .child(
                    labelled("Volume", text_input(&e.volume, th, window, cx), th)
                        .w(th.sz(84.0))
                        .flex_none(),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .h(th.sz(24.0))
                .when(!e.series_by_hand && !series.is_empty(), |d| {
                    d.child(small("From the title", th.muted, th))
                })
                .when(e.series_by_hand || series.is_empty(), |d| {
                    d.child(
                        link("series-detect", "Take from the title", th)
                            .on_click(cx.listener(|app, _, _, cx| app.set_book_series(true, cx))),
                    )
                })
                .when(!series.is_empty(), |d| {
                    d.child(
                        link("series-clear", "Clear", th)
                            .on_click(cx.listener(|app, _, _, cx| app.set_book_series(false, cx))),
                    )
                }),
        );
    let fields = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(14.0))
        .child(title_part)
        .child(author_part)
        .child(series_part)
        .children(e.error.clone().map(|e| small(e, th.red_ink, th)));
    let search = hanstat::covers::search_page(&title, &author, lang);
    let body = div()
        .id("edit-book")
        .p(px(20.0))
        .flex()
        .flex_col()
        .gap(px(20.0))
        .on_drop(cx.listener(|app, files: &ExternalPaths, _, cx| {
            cx.stop_propagation();
            app.drop_on_dialog(files, cx);
        }))
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap(px(22.0))
                .child(preview(&panel, &card(&title), true, th, window, cx))
                .child(fields),
        )
        .child(choices(&panel, card(&title), search, th, window, cx));
    let reading = panel.read(cx).reading;
    let footer = div()
        .flex()
        .flex_wrap()
        .justify_end()
        .gap(px(8.0))
        .child(
            button(
                "edit-book-cancel",
                "Cancel",
                None,
                ButtonVariant::Secondary,
                false,
                th,
            )
            .on_click(cx.listener(|app, _, window, cx| {
                app.close_active_modal(Some(window), cx);
            })),
        )
        .child(
            button(
                "edit-book-save",
                "Save",
                None,
                ButtonVariant::Primary,
                reading,
                th,
            )
            .on_click(cx.listener(|app, _, _, cx| app.save_book_edit(cx))),
        );
    let close = icon_button("edit-book-close", Icon::Close, false, None, th)
        .on_click(cx.listener(|app, _, window, cx| app.close_active_modal(Some(window), cx)));
    Some(modal_frame(
        720.0,
        None,
        "Edit book",
        None,
        close.into_any_element(),
        body.into_any_element(),
        Some(footer.into_any_element()),
        th,
    ))
}

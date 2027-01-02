//! The shelf of the Comics tab and its dialogs (docs/comics-plan.md §4.2).
//! The reader is in `views/comic.rs`.

use crate::app::YeduApp;
use crate::app::edit_book::NameField;
use crate::comics_tab::CardMenu;
use crate::components::{
    ButtonVariant, book_cover, button, card, divider_h, icon_button, inline_banner, kicker,
    menu_row, modal_frame, popover_surface, progress_bar, segmented_item, segmented_track,
    text_input, tip,
};
use crate::icons::{Icon, icon};
use crate::store::book_fallback_accent;
use crate::text_input::TextInput;
use crate::theme::{YeduTheme, with_alpha};
use crate::views::edit_book::{
    Card as Shown, Whose, choices, drop_label, labelled, name_field, preview, takes_cover,
};
use crate::views::home::format_relative_read_age;
use gpui::{
    AnyElement, Context, CursorStyle, Div, ElementId, FontWeight, MouseButton, MouseDownEvent,
    ObjectFit, RenderImage, SharedString, Stateful, Window, div, img, prelude::*, px,
};
use hanstat::comics::{Comic, shelf};
use hanstat_comics::cards::{self, Card, Sort};
use hanstat_reading_core::lang::Lang;
use std::sync::{Arc, OnceLock};

/// Free space at both sides.
const SIDE: f32 = 32.0;
const WIDEST: f32 = 1720.0;
const GAP: f32 = 22.0;
/// The narrowest card.
const CARD: f32 = 156.0;

/// How the rows of the shelf are cut.
#[derive(Clone, Copy, PartialEq)]
struct Rows {
    left: f32,
    width: f32,
    columns: usize,
    card: f32,
}

impl Rows {
    fn new(window: &Window, th: &YeduTheme) -> Self {
        let all = f32::from(window.viewport_size().width);
        let width = (all - SIDE * 2.0).clamp(200.0, WIDEST);
        let columns = ((width + GAP) / (CARD * th.ui_scale + GAP))
            .floor()
            .max(2.0);
        Self {
            left: ((all - width) / 2.0).round(),
            width,
            columns: columns as usize,
            card: ((width - GAP * (columns - 1.0)) / columns).floor(),
        }
    }
}

pub fn render_comics(app: &mut YeduApp, window: &mut Window, cx: &mut Context<YeduApp>) -> Div {
    let th = app.theme();
    let root = div()
        .relative()
        .flex_1()
        .min_h_0()
        .w_full()
        .flex()
        .flex_col()
        .bg(th.mantle);
    if app.comics.returning || !app.comics.loaded {
        return root;
    }
    app.comics.next_frame();
    app.trim_comic_covers();
    let rows = Rows::new(window, &th);
    let empty = app.comics.comics.is_empty();
    let header = render_header(app, rows, empty, &th, window, cx);
    let root = root.child(header);
    if empty {
        return root
            .child(render_empty(app, &th, cx))
            .children(render_elsewhere(app, &th, cx).map(|d| d.px(px(SIDE)).pb(px(24.0))));
    }
    let tiles = match app.comics.open_series() {
        Some(series) => series.comics.len(),
        None => app.comics.cards.len(),
    };
    // What is on top, the rows, and some room below them.
    app.comics
        .lay_out(tiles.div_ceil(rows.columns) + 2, rows.width);
    let entity = cx.entity();
    let list = gpui::list(app.comics.scroll.clone(), move |ix, window, cx| {
        entity.update(cx, |app, cx| render_item(app, ix, rows, window, cx))
    });
    root.child(list.flex_1().min_h_0().w_full())
        .children(render_menu(app, window, cx))
}

fn font_of(app: &YeduApp, comic: &Comic) -> Option<SharedString> {
    let zh = comic.lang.as_deref() == Some(Lang::Zh.tag());
    zh.then(|| app.chinese_ui_font_family()).flatten()
}

fn render_header(
    app: &YeduApp,
    rows: Rows,
    empty: bool,
    th: &YeduTheme,
    window: &Window,
    cx: &mut Context<YeduApp>,
) -> Div {
    let tab = &app.comics;
    let small = rows.width < f32::from(th.sz(760.0));
    let series = tab.open_series();
    let title = series.map_or("Comics".into(), |s| s.title.clone());
    let font = series.and_then(|s| font_of(app, &tab.comics[s.next]));
    let heading = div()
        .min_w_0()
        .truncate()
        .when_some(font, |d, f| d.font_family(f))
        .text_size(gpui::rems(26.0 / 16.0))
        .line_height(th.sz(34.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(th.text)
        .child(title);
    let left = div()
        .min_w_0()
        .flex_1()
        .flex()
        .items_center()
        .gap(px(12.0))
        .when(series.is_some(), |d| {
            d.child(
                icon_button("comics-back", Icon::Back, false, None, th)
                    .tooltip(tip("All comics (Esc)", th.dark))
                    .on_click(cx.listener(|app, _, _, cx| app.open_comic_series(None, cx))),
            )
        })
        .child(heading)
        .when(series.is_none(), |d| {
            d.child(crate::views::web::sections(app, th, cx))
        })
        .when_some(tab.adding, |d, (n, of)| {
            d.child(
                div()
                    .flex_none()
                    .text_size(gpui::rems(12.5 / 16.0))
                    .text_color(th.muted)
                    .child(format!("Adding… {n} of {of}")),
            )
        });
    let mut right = div().flex_none().flex().items_center().gap(px(10.0));
    if !empty {
        right = right
            .when(series.is_none(), |d| {
                d.child(
                    div()
                        .w(th.sz(if small { 170.0 } else { 260.0 }))
                        .child(text_input(&tab.search, th, window, cx)),
                )
            })
            .child(
                icon_button("comics-add-folder", Icon::Folder, false, None, th)
                    .w(th.sz(34.0))
                    .h(th.sz(34.0))
                    .tooltip(tip(
                        "Add a folder of comics, or of a comic's pages",
                        th.dark,
                    ))
                    .on_click(cx.listener(|app, _, _, cx| app.pick_comics(true, cx))),
            )
            .child(
                button(
                    "comics-add",
                    if small { "Add" } else { "Add comics" },
                    Some(Icon::AddBooks),
                    ButtonVariant::Primary,
                    false,
                    th,
                )
                .tooltip(tip(
                    "CBZ, CBR, CB7, CBT, ZIP, RAR, 7z, TAR or .mokuro. You can also drop them on the window.",
                    th.dark,
                ))
                .on_click(cx.listener(|app, _, _, cx| app.pick_comics(false, cx))),
            );
    }
    div()
        .flex_none()
        .pl(px(rows.left))
        .w(px(rows.left + rows.width))
        .pt(px(26.0))
        .pb(px(16.0))
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(20.0))
        .child(left)
        .child(right)
}

fn empty_picture() -> Option<Arc<RenderImage>> {
    static PICTURE: OnceLock<Option<Arc<RenderImage>>> = OnceLock::new();
    PICTURE
        .get_or_init(|| {
            let png = include_bytes!("../../../assets/comics-empty.png");
            let mut image = image::load_from_memory(png).ok()?.to_rgba8();
            for p in image.pixels_mut() {
                p.0.swap(0, 2);
            }
            Some(Arc::new(RenderImage::new(vec![image::Frame::new(image)])))
        })
        .clone()
}

fn render_empty(app: &YeduApp, th: &YeduTheme, cx: &mut Context<YeduApp>) -> Stateful<Div> {
    let text = |size: f32, color, text: &'static str| {
        div()
            .text_center()
            .text_size(gpui::rems(size / 16.0))
            .text_color(color)
            .child(text)
    };
    div()
        .id("comics-empty")
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .px(px(SIDE))
        .pt(px(24.0))
        .pb(px(40.0))
        .flex()
        .flex_col()
        .items_center()
        .gap(px(12.0))
        .children(empty_picture().map(|p| {
            img(p)
                .flex_none()
                .w(th.sz(390.0))
                .h(th.sz(236.0))
                .object_fit(ObjectFit::Contain)
        }))
        .child(
            text(22.0, th.text, "Read comics, look up any word").font_weight(FontWeight::SEMIBOLD),
        )
        .child(text(
            14.0,
            th.subtext1,
            "Hover a word in the picture to see its meaning, just like in your books.",
        ))
        .child(
            card(th)
                .mt(px(20.0))
                .w(th.sz(440.0))
                .max_w_full()
                .p(px(28.0))
                .flex()
                .flex_col()
                .items_center()
                .gap(px(10.0))
                .child(icon(Icon::AddBooks, 26.0, false, th.mauve_ink))
                .child(
                    text(16.0, th.text, "Add comics").font_weight(FontWeight::SEMIBOLD),
                )
                .child(text(
                    13.0,
                    th.subtext1,
                    "CBZ, CBR, CB7, CBT, folders or .mokuro. Drop them anywhere on this window. The files stay where they are.",
                ))
                .child(
                    div()
                        .pt(px(8.0))
                        .flex()
                        .flex_wrap()
                        .justify_center()
                        .gap(px(10.0))
                        .child(
                            button(
                                "comics-first-files",
                                if app.comics.adding.is_some() {
                                    "Adding…"
                                } else {
                                    "Choose files…"
                                },
                                Some(Icon::AddBooks),
                                ButtonVariant::Primary,
                                app.comics.adding.is_some(),
                                th,
                            )
                            .on_click(cx.listener(|app, _, _, cx| app.pick_comics(false, cx))),
                        )
                        .child(
                            button(
                                "comics-first-folder",
                                "Choose a folder…",
                                Some(Icon::Folder),
                                ButtonVariant::Secondary,
                                false,
                                th,
                            )
                            .on_click(cx.listener(|app, _, _, cx| app.pick_comics(true, cx))),
                        ),
                ),
        )
}

fn render_item(
    app: &mut YeduApp,
    ix: usize,
    rows: Rows,
    window: &mut Window,
    cx: &mut Context<YeduApp>,
) -> AnyElement {
    let th = app.theme();
    let row = div().pl(px(rows.left)).w(px(rows.left + rows.width));
    let series = app.comics.open_series().cloned();
    if ix == 0 {
        return match &series {
            Some(series) => row.child(render_series_top(app, series, &th, cx)),
            None => row.child(render_shelf_top(app, rows, &th, window, cx)),
        }
        .into_any_element();
    }
    let from = (ix - 1) * rows.columns;
    let mut tiles = div().flex().gap(px(GAP)).pb(px(26.0));
    for n in from..from + rows.columns {
        let tile = match &series {
            Some(series) => {
                let Some(&i) = series.comics.get(n) else {
                    break;
                };
                volume_tile(app, i, rows, &th, window, cx)
            }
            None => {
                let Some(card) = app.comics.cards.get(n).cloned() else {
                    break;
                };
                card_tile(app, &card, rows, &th, window, cx)
            }
        };
        tiles = tiles.child(tile);
    }
    let shown = series
        .as_ref()
        .map_or(app.comics.cards.len(), |s| s.comics.len());
    if series.is_none() && from >= shown {
        return row
            .children(render_elsewhere(app, &th, cx).map(|d| d.pb(px(40.0))))
            .into_any_element();
    }
    row.child(tiles).into_any_element()
}

/// Comics on the user's other devices, with the place that waits for the file.
fn render_elsewhere(
    app: &YeduApp,
    th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> Option<Stateful<Div>> {
    let comics = &app.comics.elsewhere;
    if comics.is_empty() {
        return None;
    }
    let open = app.comics.elsewhere_open;
    let small = |color| div().text_size(gpui::rems(12.5 / 16.0)).text_color(color);
    let head = div()
        .id("comics-elsewhere-head")
        .flex()
        .items_center()
        .gap(px(7.0))
        .cursor(CursorStyle::PointingHand)
        .on_click(cx.listener(|app, _, _, cx| {
            app.comics.elsewhere_open = !app.comics.elsewhere_open;
            cx.notify();
        }))
        .child(small(th.subtext1).child(format!("On your other devices  {}", comics.len())))
        .child(icon(
            if open { Icon::Expand } else { Icon::Next },
            11.5,
            false,
            th.muted,
        ));
    let list = div()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(small(th.muted).child("Add the same file here, and it opens where you stopped."))
        .children(comics.iter().map(|c| {
            div()
                .flex()
                .items_baseline()
                .gap(px(10.0))
                .child(title_line(app, c, 13.5, th).truncate())
                .child(small(th.muted).flex_none().child(whereabouts(c)))
        }));
    Some(
        div()
            .id("comics-elsewhere")
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(head)
            .when(open, |d| d.child(list)),
    )
}

/// A cover 2 wide and 3 high.
fn cover(
    app: &mut YeduApp,
    comic: &Comic,
    width: f32,
    th: &YeduTheme,
    window: &Window,
    cx: &mut Context<YeduApp>,
) -> Div {
    let height = (width * 1.5).round();
    let pixels = (width * window.scale_factor()).ceil() as u32;
    let radius = px((width * 0.06).clamp(4.0, 10.0));
    let Some(image) = app.comic_cover(comic, pixels, cx) else {
        let accent = book_fallback_accent(&comic.id, th);
        return book_cover(&comic.title, None, accent, width, height, false, th);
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

struct Tile {
    id: ElementId,
    cover: Comic,
    title: String,
    note: String,
    progress: f32,
    stacked: bool,
    comics: Vec<String>,
}

fn card_tile(
    app: &mut YeduApp,
    card: &Card,
    rows: Rows,
    th: &YeduTheme,
    window: &Window,
    cx: &mut Context<YeduApp>,
) -> Stateful<Div> {
    let all = &app.comics.comics;
    let tile = Tile {
        id: ElementId::Name(format!("comic-card-{}", card.key).into()),
        cover: all[card.next].clone(),
        title: card.title.clone(),
        note: card.note.clone(),
        progress: card.progress,
        stacked: card.is_series(),
        comics: card.comics.iter().map(|&i| all[i].id.clone()).collect(),
    };
    let (series, id) = (
        card.is_series().then(|| card.key.clone()),
        tile.cover.id.clone(),
    );
    draw_tile(app, tile, rows, th, window, cx).on_click(cx.listener(move |app, _, _, cx| {
        match &series {
            Some(key) => app.open_comic_series(Some(key.clone()), cx),
            None => app.open_comic(&id, cx),
        }
    }))
}

fn volume_tile(
    app: &mut YeduApp,
    i: usize,
    rows: Rows,
    th: &YeduTheme,
    window: &Window,
    cx: &mut Context<YeduApp>,
) -> Stateful<Div> {
    let comic = app.comics.comics[i].clone();
    let id = comic.id.clone();
    let tile = Tile {
        id: ElementId::Name(format!("comic-volume-{id}").into()),
        title: comic.volume_name().unwrap_or_else(|| comic.title.clone()),
        note: cards::place(&comic),
        progress: cards::progress(&comic),
        stacked: false,
        comics: vec![id.clone()],
        cover: comic,
    };
    draw_tile(app, tile, rows, th, window, cx)
        .on_click(cx.listener(move |app, _, _, cx| app.open_comic(&id, cx)))
}

fn draw_tile(
    app: &mut YeduApp,
    tile: Tile,
    rows: Rows,
    th: &YeduTheme,
    window: &Window,
    cx: &mut Context<YeduApp>,
) -> Stateful<Div> {
    let width = rows.card;
    let group: SharedString = format!("tile-{}", tile.cover.id).into();
    let next = tile.cover.id.clone();
    let open = app.comics.menu.as_ref();
    let open = open.is_some_and(|m| m.next == next && m.comics == tile.comics);
    let menu = move |app: &mut YeduApp, at, cx: &mut Context<YeduApp>| {
        app.comics.menu = Some(CardMenu {
            comics: tile.comics.clone(),
            next: next.clone(),
            at,
        });
        cx.notify();
    };
    let menu = Arc::new(menu);
    let picture = cover(app, &tile.cover, width, th, window, cx);
    let hover = with_alpha(th.surface1, 0.96);
    let dots = div()
        .id("dots")
        .absolute()
        .top(px(7.0))
        .right(px(7.0))
        .w(th.sz(28.0))
        .h(th.sz(28.0))
        .rounded_full()
        .bg(with_alpha(th.base, 0.90))
        .border_1()
        .border_color(th.popover_border)
        .flex()
        .items_center()
        .justify_center()
        .cursor(CursorStyle::PointingHand)
        .hover(move |s| s.bg(hover))
        .when(!open, |d| {
            d.invisible().group_hover(group.clone(), |s| s.visible())
        })
        .when(!open, |d| d.tooltip(tip("More", th.dark)))
        .on_click({
            let menu = menu.clone();
            cx.listener(move |app, ev: &gpui::ClickEvent, _, cx| {
                cx.stop_propagation();
                menu(app, ev.position(), cx);
            })
        })
        .child(icon(Icon::More, 16.0, false, th.text));
    let edge = if th.dark { th.surface0 } else { th.surface1 };
    let drop = match tile.cover.volume_name().filter(|_| tile.stacked) {
        Some(volume) => format!("Set as cover of {}", volume.to_lowercase()),
        None => "Set as cover".to_owned(),
    };
    let whose = Whose::Comic(tile.cover.id.clone());
    takes_cover(div().id(tile.id), whose, th, cx)
        .group(group.clone())
        .flex_none()
        .w(px(width))
        .flex()
        .flex_col()
        .cursor(CursorStyle::PointingHand)
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |app, ev: &MouseDownEvent, _, cx| menu(app, ev.position, cx)),
        )
        .child(
            div()
                .relative()
                .pt(px(8.0))
                // The volumes behind the one on top.
                .when(tile.stacked, |d| {
                    d.child(
                        div()
                            .absolute()
                            .top_0()
                            .left(px(10.0))
                            .right(px(10.0))
                            .h(px(24.0))
                            .rounded(px(9.0))
                            .bg(edge),
                    )
                })
                .child(
                    picture
                        .child(drop_label(group.clone(), drop, th))
                        .child(dots),
                ),
        )
        .child(
            div()
                .id("title")
                .pt(px(10.0))
                .truncate()
                .when_some(font_of(app, &tile.cover), |d, f| d.font_family(f))
                .text_size(gpui::rems(14.0 / 16.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(th.text)
                .tooltip(tip(tile.title.clone(), th.dark))
                .child(tile.title),
        )
        .child(
            div()
                .pt(px(2.0))
                .truncate()
                .text_size(gpui::rems(12.0 / 16.0))
                .text_color(th.muted)
                .child(tile.note),
        )
        .child(
            div()
                .pt(px(8.0))
                .h(px(12.0))
                .when(tile.progress > 0.0, |d| {
                    let shown = tile.progress.max(0.02);
                    d.child(progress_bar(shown, 4.0, th.mauve, th.lavender, th))
                }),
        )
}

/// "Volume 2 · Page 41 of 188"
fn whereabouts(comic: &Comic) -> String {
    let parts = [comic.volume_name(), Some(cards::place(comic))];
    parts.into_iter().flatten().collect::<Vec<_>>().join(" · ")
}

/// The series' name for a volume, else the title.
fn name(comic: &Comic) -> &str {
    if comic.volume.is_empty() || comic.series.is_empty() {
        &comic.title
    } else {
        &comic.series
    }
}

fn render_shelf_top(
    app: &mut YeduApp,
    rows: Rows,
    th: &YeduTheme,
    window: &Window,
    cx: &mut Context<YeduApp>,
) -> Div {
    let tab = &app.comics;
    let finding = !tab.search.read(cx).value.trim().is_empty();
    let going: Vec<Comic> = tab
        .going
        .iter()
        .take(if finding { 0 } else { 4 })
        .map(|&i| tab.comics[i].clone())
        .collect();
    let mut top = div().flex().flex_col();
    if let Some((first, others)) = going.split_first() {
        let beside = rows.width >= f32::from(th.sz(860.0));
        let hero = render_hero(app, first, th, window, cx);
        let mut both = div().pb(px(30.0)).flex().gap(px(GAP));
        both = if others.is_empty() {
            both.child(hero.flex_1())
        } else if beside {
            both.child(hero.flex_1())
                .child(render_others(app, others, th, window, cx).w(gpui::relative(0.32)))
        } else {
            both.flex_col()
                .child(hero)
                .child(render_others(app, others, th, window, cx))
        };
        top = top.child(both);
    }

    let tab = &app.comics;
    let mut sorts = segmented_track(th);
    for (id, label, sort) in [
        ("comics-recent", "Recent", Sort::Recent),
        ("comics-title", "Title", Sort::Title),
        ("comics-added", "Added", Sort::Added),
    ] {
        sorts = sorts.child(
            segmented_item(id, label, tab.sort == sort, th)
                .on_click(cx.listener(move |app, _, _, cx| app.sort_comics(sort, cx))),
        );
    }
    let mut bar = div()
        .pb(px(14.0))
        .flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .child(
            div()
                .flex()
                .items_baseline()
                .gap(px(9.0))
                .child(
                    div()
                        .text_size(gpui::rems(17.0 / 16.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(th.text)
                        .child(if finding { "Found" } else { "All comics" }),
                )
                .child(
                    div()
                        .text_size(gpui::rems(13.0 / 16.0))
                        .text_color(th.muted)
                        .child(tab.cards.len().to_string()),
                ),
        );
    let mut right = div().flex().flex_wrap().items_center().gap(px(10.0));
    if tab.languages.len() > 1 {
        let mut track = segmented_track(th);
        let all = [None]
            .into_iter()
            .chain(tab.languages.iter().copied().map(Some));
        for lang in all {
            let label = lang.map_or("All", |l| l.spec().native);
            let id = ("comics-lang", lang.map_or(0, |l| l as usize + 1));
            track = track.child(
                segmented_item(id, label, tab.lang == lang, th)
                    .on_click(cx.listener(move |app, _, _, cx| app.filter_comics(lang, cx))),
            );
        }
        right = right.child(track);
    }
    bar = bar.child(right.child(sorts));
    top = top.child(bar);
    if tab.cards.is_empty() {
        top = top.child(
            div()
                .py(px(40.0))
                .text_center()
                .text_color(th.muted)
                .child("No comic matches."),
        );
    }
    top
}

fn title_line(app: &YeduApp, comic: &Comic, size: f32, th: &YeduTheme) -> Div {
    div()
        .when_some(font_of(app, comic), |d, f| d.font_family(f))
        .text_size(gpui::rems(size / 16.0))
        .line_height(th.sz(size * 1.3))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(th.text)
        .child(name(comic).to_owned())
}

fn render_hero(
    app: &mut YeduApp,
    comic: &Comic,
    th: &YeduTheme,
    window: &Window,
    cx: &mut Context<YeduApp>,
) -> Div {
    let width = f32::from(th.sz(140.0)).round();
    let picture = cover(app, comic, width, th, window, cx);
    let card_of = |c: &&Card| {
        c.comics
            .iter()
            .any(|&i| app.comics.comics[i].id == comic.id)
    };
    let series = app.comics.cards.iter().find(card_of);
    let ids: Vec<String> = series.map_or(vec![comic.id.clone()], |card| {
        card.comics
            .iter()
            .map(|&i| app.comics.comics[i].id.clone())
            .collect()
    });
    let series = series.filter(|c| c.is_series()).map(|c| c.key.clone());
    let lang = comic.lang.as_deref().and_then(Lang::from_code);
    let mut place = whereabouts(comic);
    if let Some(lang) = lang {
        place = format!("{place} · {}", lang.spec().native);
    }
    let begun = comic.opened.is_some();
    let (read, again, next) = (comic.id.clone(), comic.id.clone(), comic.id.clone());
    card(th).min_w_0().p(px(22.0)).child(
        div()
            .flex()
            .items_center()
            .gap(px(26.0))
            .child(
                div()
                    .id("comics-hero-cover")
                    .flex_none()
                    .cursor(CursorStyle::PointingHand)
                    .on_click(cx.listener(move |app, _, _, cx| app.open_comic(&read, cx)))
                    .child(picture),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(11.0))
                    .child(kicker(
                        if begun {
                            "CONTINUE READING"
                        } else {
                            "NEXT VOLUME"
                        },
                        th.mauve_ink,
                    ))
                    .child(title_line(app, comic, 24.0, th).line_clamp(2))
                    .child(
                        div()
                            .text_size(gpui::rems(13.5 / 16.0))
                            .text_color(th.subtext1)
                            .child(place),
                    )
                    .child(div().py(px(3.0)).child(progress_bar(
                        cards::progress(comic),
                        6.0,
                        th.mauve,
                        th.lavender,
                        th,
                    )))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(10.0))
                            .child(
                                button(
                                    "comics-continue",
                                    if begun { "Continue" } else { "Start" },
                                    Some(Icon::Reader),
                                    ButtonVariant::Primary,
                                    false,
                                    th,
                                )
                                .on_click(
                                    cx.listener(move |app, _, _, cx| app.open_comic(&again, cx)),
                                ),
                            )
                            .when_some(series, |d, key| {
                                d.child(
                                    button(
                                        "comics-volumes",
                                        "Volumes",
                                        Some(Icon::Contents),
                                        ButtonVariant::Secondary,
                                        false,
                                        th,
                                    )
                                    .on_click(cx.listener(
                                        move |app, _, _, cx| {
                                            app.open_comic_series(Some(key.clone()), cx);
                                        },
                                    )),
                                )
                            })
                            .child(
                                icon_button("comics-hero-more", Icon::More, false, None, th)
                                    .w(th.sz(34.0))
                                    .h(th.sz(34.0))
                                    .when(app.comics.menu.is_none(), |d| {
                                        d.tooltip(tip("More", th.dark))
                                    })
                                    .on_click(cx.listener(
                                        move |app, ev: &gpui::ClickEvent, _, cx| {
                                            app.comics.menu = Some(CardMenu {
                                                comics: ids.clone(),
                                                next: next.clone(),
                                                at: ev.position(),
                                            });
                                            cx.notify();
                                        },
                                    )),
                            ),
                    ),
            ),
    )
}

fn render_others(
    app: &mut YeduApp,
    comics: &[Comic],
    th: &YeduTheme,
    window: &Window,
    cx: &mut Context<YeduApp>,
) -> Div {
    let mut list = card(th)
        .flex_none()
        .px(px(14.0))
        .py(px(16.0))
        .flex()
        .flex_col()
        .child(
            div()
                .px(px(8.0))
                .pb(px(6.0))
                .child(kicker("ALSO OPEN", th.mauve_ink)),
        );
    for (n, comic) in comics.iter().enumerate() {
        let picture = cover(app, comic, f32::from(th.sz(38.0)).round(), th, window, cx);
        let (id, hover) = (comic.id.clone(), th.hover_fill);
        let age = comic
            .opened
            .map(|t| format_relative_read_age((t / 1000) as u64));
        list = list.child(
            div()
                .id(("comics-other", n))
                .p(px(8.0))
                .rounded(px(9.0))
                .flex()
                .items_center()
                .gap(px(13.0))
                .cursor(CursorStyle::PointingHand)
                .hover(move |s| s.bg(hover))
                .on_click(cx.listener(move |app, _, _, cx| app.open_comic(&id, cx)))
                .child(picture)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(title_line(app, comic, 14.0, th).truncate())
                        .child(
                            div()
                                .truncate()
                                .text_size(gpui::rems(12.0 / 16.0))
                                .text_color(th.subtext1)
                                .child(whereabouts(comic)),
                        ),
                )
                .children(age.map(|age| {
                    div()
                        .flex_none()
                        .text_size(gpui::rems(12.0 / 16.0))
                        .text_color(th.muted)
                        .child(age)
                })),
        );
    }
    list
}

fn render_series_top(
    app: &YeduApp,
    series: &Card,
    th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> Div {
    let all = &app.comics.comics;
    let next = &all[series.next];
    let done = series.comics.iter();
    let done = done.filter(|&&i| cards::progress(&all[i]) >= 1.0).count();
    let id = next.id.clone();
    let label = match (done == series.comics.len(), next.volume_name()) {
        (true, _) => None,
        (_, Some(volume)) if next.opened.is_some() => {
            Some(format!("Continue {}", volume.to_lowercase()))
        }
        (_, Some(volume)) => Some(format!("Start {}", volume.to_lowercase())),
        (_, None) => Some("Continue".into()),
    };
    div()
        .pb(px(22.0))
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(18.0))
        .child(
            div()
                .text_size(gpui::rems(13.5 / 16.0))
                .text_color(th.subtext1)
                .child(format!("{} volumes · {done} finished", series.comics.len())),
        )
        .child(div().w(th.sz(200.0)).child(progress_bar(
            series.progress,
            5.0,
            th.mauve,
            th.lavender,
            th,
        )))
        .when_some(label, |d, label| {
            d.child(
                button(
                    "comics-series-next",
                    label,
                    Some(Icon::Reader),
                    ButtonVariant::Primary,
                    false,
                    th,
                )
                .on_click(cx.listener(move |app, _, _, cx| app.open_comic(&id, cx))),
            )
        })
}

fn render_menu(app: &YeduApp, window: &Window, cx: &mut Context<YeduApp>) -> Option<Div> {
    let menu = app.comics.menu.as_ref()?;
    let next = app.comics.get(&menu.next)?;
    let th = app.theme();
    let one = menu.comics.len() == 1;
    let of: Vec<&Comic> = menu
        .comics
        .iter()
        .filter_map(|i| app.comics.get(i))
        .collect();
    let begun = of
        .iter()
        .any(|c| c.opened.is_some() || c.finished.is_some());
    let done = of.iter().all(|c| cards::progress(c) >= 1.0);

    let (width, view) = (232.0 * th.ui_scale, window.viewport_size());
    let count = 4 + usize::from(begun && !done) + usize::from(one) * 2;
    let height = (count as f32 * 34.0 + 30.0) * th.ui_scale;
    // The list is below the toolbar, which the pointer's place counts from.
    let bar = f32::from(th.sz(44.0));
    let fits = |at: f32, room: f32| at.min(room - 14.0).max(8.0);
    let left = fits(f32::from(menu.at.x), f32::from(view.width) - width);
    let top = fits(
        f32::from(menu.at.y) - bar + 6.0,
        f32::from(view.height) - bar * 2.0 - height,
    );
    let row = |id, label: &str, ic| menu_row(id, label.to_owned(), Some(ic), None, &th);

    let id = next.id.clone();
    let open = if done {
        "Read again"
    } else if next.opened.is_some() {
        "Continue"
    } else {
        "Read"
    };
    let mut rows = popover_surface(&th)
        .absolute()
        .left(px(left))
        .top(px(top))
        .w(px(width))
        .occlude()
        .child(
            row("comic-menu-open", open, Icon::Reader).on_click(cx.listener(
                move |app, _, _, cx| {
                    app.comics.menu = None;
                    app.open_comic(&id, cx);
                },
            )),
        );
    for (id, label, ic, finished) in [
        ("comic-menu-done", "Mark as finished", Icon::Complete, true),
        (
            "comic-menu-unread",
            "Mark as not started",
            Icon::Undo,
            false,
        ),
    ] {
        if if finished { !done } else { begun } {
            let ids = menu.comics.clone();
            rows = rows.child(row(id, label, ic).on_click(
                cx.listener(move |app, _, _, cx| app.finish_comics(ids.clone(), finished, cx)),
            ));
        }
    }
    if one {
        let (details, file) = (next.id.clone(), next.id.clone());
        rows = rows
            .child(row("comic-menu-details", "Details…", Icon::Edit).on_click(
                cx.listener(move |app, _, _, cx| app.show_comic_details(&details, false, cx)),
            ))
            .child(
                row("comic-menu-file", "Show in folder", Icon::Folder)
                    .on_click(cx.listener(move |app, _, _, cx| app.reveal_comic(&file, cx))),
            );
    }
    let ids = menu.comics.clone();
    let remove = if one {
        "Remove from Comics…"
    } else {
        "Remove the series…"
    };
    rows = rows.child(divider_h(&th)).child(
        row("comic-menu-remove", remove, Icon::Delete)
            .on_click(cx.listener(move |app, _, _, cx| app.ask_to_remove_comics(&ids, cx))),
    );
    let close = cx.listener(|app: &mut YeduApp, _: &MouseDownEvent, _, cx| {
        app.comics.menu = None;
        cx.stop_propagation();
        cx.notify();
    });
    let close_too = cx.listener(|app: &mut YeduApp, _: &MouseDownEvent, _, cx| {
        app.comics.menu = None;
        cx.stop_propagation();
        cx.notify();
    });
    Some(
        div()
            .absolute()
            .inset_0()
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .occlude()
                    .on_mouse_down(MouseButton::Left, close)
                    .on_mouse_down(MouseButton::Right, close_too),
            )
            .child(rows),
    )
}

// ---------------------------------------------------------------- dialogs

fn read_volume(comic: &Comic) -> String {
    match hanstat_reading_core::series::volume_label(&comic.volume) {
        v if v == "0" => String::new(),
        v => v,
    }
}

pub fn render_details(
    app: &mut YeduApp,
    th: &YeduTheme,
    window: &Window,
    cx: &mut Context<YeduApp>,
) -> Option<Div> {
    let comic = app.comics.details.as_ref()?.comic.clone();
    let d = app.comics.details.as_ref()?;
    let (panel, choosing) = (d.cover.clone(), d.choosing);
    let read = |t: &gpui::Entity<TextInput>| t.read(cx).value.trim().to_owned();
    let (title, author) = (read(&d.title), read(&d.author));
    let reading = panel.read(cx).reading;
    let shown = || Shown {
        id: comic.id.clone(),
        title: title.clone(),
    };
    let picture = preview(&panel, &shown(), choosing, th, window, cx);
    let toggle = button(
        "comic-cover",
        if choosing { "Done" } else { "Change cover…" },
        Some(Icon::Picture),
        ButtonVariant::Secondary,
        false,
        th,
    )
    .on_click(cx.listener(|app, _, _, cx| {
        if let Some(d) = app.comics.details.as_mut() {
            d.choosing = !d.choosing;
            cx.notify();
        }
    }));
    let picture = picture.child(div().flex().child(toggle));
    let choices = choosing.then(|| {
        let lang = comic.lang.as_deref().and_then(Lang::from_code);
        let words = match comic.series.is_empty() {
            true => title.clone(),
            false => format!("{} {}", comic.series, read_volume(&comic)),
        };
        let search = hanstat::covers::search_page(&words, &author, lang.unwrap_or_default());
        choices(&panel, shown(), search, th, window, cx)
    });
    let d = app.comics.details.as_ref()?;
    let busy = d.busy.is_some();

    let cur_lang = comic.lang.as_deref().and_then(Lang::from_code);
    let mut languages = segmented_track(th).flex_wrap();
    for lang in app.visible_languages(cur_lang.as_slice()) {
        let chosen = comic.lang.as_deref() == Some(lang.tag());
        languages = languages.child(
            segmented_item(
                ("comic-lang-is", lang as usize),
                lang.spec().native,
                chosen,
                th,
            )
            .on_click(cx.listener(move |app, _, _, cx| {
                if let Some(d) = app.comics.details.as_mut() {
                    d.comic.lang = Some(lang.tag().to_owned());
                    cx.notify();
                }
            })),
        );
    }
    let mut direction = segmented_track(th);
    for (id, label, rtl) in [
        ("comic-ltr", "Left to right", false),
        ("comic-rtl", "Right to left", true),
    ] {
        direction = direction.child(
            segmented_item(id, label, comic.right_to_left == rtl, th).on_click(cx.listener(
                move |app, _, _, cx| {
                    if let Some(d) = app.comics.details.as_mut() {
                        d.comic.right_to_left = rtl;
                        cx.notify();
                    }
                },
            )),
        );
    }
    let fields = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(12.0))
        .child(labelled("Title", text_input(&d.title, th, window, cx), th))
        .child(name_field(
            app,
            NameField::Author,
            &d.author,
            true,
            th,
            window,
            cx,
        ))
        .child(
            div()
                .flex()
                .gap(px(12.0))
                .child(name_field(app, NameField::Series, &d.series, true, th, window, cx).flex_1())
                .child(
                    labelled("Volume", text_input(&d.volume, th, window, cx), th)
                        .w(th.sz(96.0))
                        .flex_none(),
                ),
        )
        .child(labelled("Language", div().flex().child(languages), th))
        .child(labelled("Pages run", div().flex().child(direction), th));

    let small = |id: &'static str, label: &'static str, ic| {
        button(id, label, Some(ic), ButtonVariant::Secondary, busy, th)
    };
    let mut files = div().flex().flex_wrap().gap(px(8.0));
    if !d.missing {
        let id = comic.id.clone();
        files = files.child(
            small("comic-reveal", "Show in folder", Icon::Folder)
                .on_click(cx.listener(move |app, _, _, cx| app.reveal_comic(&id, cx))),
        );
        if !comic.copied {
            files = files.child(
                small("comic-keep", "Keep a copy", Icon::Copy)
                    .tooltip(tip(
                        "Copies the comic into 夜读's data folder. Then the original may be moved or deleted.",
                        th.dark,
                    ))
                    .on_click(cx.listener(|app, _, _, cx| app.keep_comic_copy(cx))),
            );
        }
        files = files.child(
            small("comic-text", "Add text file…", Icon::TextFile)
                .tooltip(tip(
                    "A .mokuro file with the text of these pages. One beside the comic is found by itself.",
                    th.dark,
                ))
                .on_click(cx.listener(|app, _, _, cx| app.pick_comic_text(cx))),
        );
    }
    let place = if comic.copied {
        "Kept in 夜读's data folder".to_owned()
    } else {
        shelf().path(&comic.location).to_string_lossy().into_owned()
    };
    let banner = if let Some(other) = &d.other {
        let path = other.clone();
        Some(inline_banner(
            Icon::Warning,
            th.yellow,
            th.yellow_ink,
            "This looks like another comic",
            format!(
                "{} has other pages. Your place and corrections stay if you use it.",
                other.file_name().unwrap_or_default().to_string_lossy()
            ),
            Some(
                small("comic-use-other", "Use it anyway", Icon::Confirm)
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.find_comic_again(path.clone(), true, cx);
                    }))
                    .into_any_element(),
            ),
            th,
        ))
    } else if d.missing {
        Some(inline_banner(
            Icon::Warning,
            th.yellow,
            th.yellow_ink,
            hanstat::comics::MISSING,
            "It was moved, renamed or deleted, or its drive is not connected.",
            Some(
                button(
                    "comic-find",
                    "Find it again…",
                    Some(Icon::Find),
                    ButtonVariant::Primary,
                    busy,
                    th,
                )
                .on_click(cx.listener(|app, _, _, cx| app.pick_comic_again(cx)))
                .into_any_element(),
            ),
            th,
        ))
    } else {
        None
    };
    let line = |text: String, color| {
        div()
            .truncate()
            .text_size(th.sz(12.0))
            .text_color(color)
            .child(text)
    };
    let body = div()
        .id("comic-details")
        .p(px(20.0))
        .flex()
        .flex_col()
        .gap(px(18.0))
        .children(banner)
        .on_drop(cx.listener(|app, files: &gpui::ExternalPaths, _, cx| {
            cx.stop_propagation();
            app.drop_on_dialog(files, cx);
        }))
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap(px(20.0))
                .child(picture)
                .child(fields),
        )
        .children(choices)
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(kicker("FILE", th.muted))
                .child(line(d.about.clone(), th.text))
                .child(line(place, th.muted))
                .child(files),
        )
        .when_some(d.busy, |b, busy| b.child(line(busy.into(), th.subtext1)))
        .when_some(d.error.clone(), |b, e| {
            b.child(div().text_size(th.sz(12.0)).text_color(th.red_ink).child(e))
        });
    let ids = vec![comic.id.clone()];
    let footer = div()
        .w_full()
        .flex()
        .flex_wrap()
        .items_center()
        .justify_end()
        .gap(px(8.0))
        .child(
            button(
                "comic-remove",
                "Remove…",
                Some(Icon::Delete),
                ButtonVariant::Danger,
                busy,
                th,
            )
            .on_click(cx.listener(move |app, _, _, cx| app.ask_to_remove_comics(&ids, cx))),
        )
        .child(div().flex_1())
        .child(
            button(
                "comic-cancel",
                "Cancel",
                None,
                ButtonVariant::Secondary,
                false,
                th,
            )
            .on_click(cx.listener(|app, _, window, cx| app.close_active_modal(Some(window), cx))),
        )
        .child(
            button(
                "comic-save",
                "Save",
                None,
                ButtonVariant::Primary,
                busy || reading,
                th,
            )
            .on_click(cx.listener(|app, _, _, cx| app.save_comic_details(cx))),
        );
    let close = icon_button("comic-details-close", Icon::Close, false, None, th)
        .on_click(cx.listener(|app, _, window, cx| app.close_active_modal(Some(window), cx)));
    Some(modal_frame(
        720.0,
        None,
        "Comic details",
        None,
        close.into_any_element(),
        body.into_any_element(),
        Some(footer.into_any_element()),
        th,
    ))
}

pub fn render_removing(app: &YeduApp, th: &YeduTheme, cx: &mut Context<YeduApp>) -> Option<Div> {
    let comics = &app.comics.removing.as_ref()?.comics;
    let copied = comics.iter().filter(|c| c.copied).count();
    let what = match comics.as_slice() {
        [one] => format!("“{}”", one.title),
        [first, ..] => format!("“{}”, {} volumes,", name(first), comics.len()),
        [] => return None,
    };
    let files = match (copied, comics.len()) {
        (0, 1) => "The file stays where it is.".to_owned(),
        (0, _) => "The files stay where they are.".to_owned(),
        (1, 1) => "夜读's own copy is deleted.".to_owned(),
        (n, all) if n == all => "夜读's own copies are deleted.".to_owned(),
        (n, _) => format!(
            "The files stay where they are, but 夜读's own copies of {n} of them are deleted."
        ),
    };
    let body = div().p(px(20.0)).text_color(th.subtext1).child(format!(
        "{what} will leave your Comics, with your place and corrections. {files}"
    ));
    let footer = div()
        .flex()
        .flex_wrap()
        .justify_end()
        .gap(px(8.0))
        .child(
            button(
                "comics-remove-no",
                "Cancel",
                None,
                ButtonVariant::Secondary,
                false,
                th,
            )
            .on_click(cx.listener(|app, _, window, cx| app.close_active_modal(Some(window), cx))),
        )
        .child(
            button(
                "comics-remove-yes",
                "Remove",
                Some(Icon::Delete),
                ButtonVariant::Danger,
                false,
                th,
            )
            .on_click(cx.listener(|app, _, _, cx| app.remove_comics(cx))),
        );
    let close = icon_button("comics-remove-close", Icon::Close, false, None, th)
        .on_click(cx.listener(|app, _, window, cx| app.close_active_modal(Some(window), cx)));
    Some(modal_frame(
        460.0,
        None,
        if comics.len() == 1 {
            "Remove this comic?"
        } else {
            "Remove this series?"
        },
        None,
        close.into_any_element(),
        body.into_any_element(),
        Some(footer.into_any_element()),
        th,
    ))
}

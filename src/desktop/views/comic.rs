//! The comic reader: pages, the text over them, bars and the text panel
//! (docs/comics-plan.md §4.3). Artwork is never recoloured.

use crate::app::{SettingsPage, YeduApp};
use crate::comic_reader::{ComicReader, Drag, FADE, Marks, Menu, PANEL, TILE, TURN};
use crate::components::{
    ButtonVariant, button, menu_row, popover_surface, segmented_item, segmented_track, tip,
    toggle_switch,
};
use crate::icons::{Icon, icon};
use crate::motion::ease_out_cubic;
use crate::theme::{ReaderTheme, ReaderThemeGpui, YeduTheme, hex, with_alpha};
use crate::views::reader::{bar_button, title_drag, window_buttons};
use gpui::{
    Animation, AnimationExt, AnyElement, Bounds, ContentMask, Context, CursorStyle, Decorations,
    Div, FontWeight, HitboxBehavior, Hsla, MouseButton, MouseDownEvent, MouseMoveEvent, Pixels,
    RenderImage, ScrollWheelEvent, SharedString, Stateful, Window, canvas, div, fill, point,
    prelude::*, px, size,
};
use hanstat::anki::Status;
use hanstat::ocr::OcrError;
use hanstat_comics::pages::Fit;
use hanstat_comics::store::Mode;
use hanstat_comics::text::Rect;
use hanstat_reading_core::lang::Lang;
use std::sync::Arc;
use std::time::Duration;

const BAR: f32 = 44.0;
/// Free space between the bars and a page.
const MARGIN: f32 = 10.0;

/// A page as it is drawn: everything in the window's coordinates.
struct Sheet {
    /// Screen pixels.
    left: i32,
    top: i32,
    width: i32,
    height: i32,
    tiles: Vec<Arc<RenderImage>>,
    /// The picture's own size, for [`TILE`] rows.
    rows: u32,
    /// Size of a picture pixel in the window.
    scale: f32,
    words: Words,
}

/// What is drawn over the text of a picture, in its own pixels.
pub struct Words {
    pub marks: Arc<Marks>,
    pub looked_up: Vec<Rect>,
    pub selected: Option<Rect>,
}

pub struct Look {
    desk: Hsla,
    empty: Hsla,
    line: Hsla,
    accent: Hsla,
    words: [Hsla; 5],
    underline: bool,
    dark: bool,
}

impl Look {
    pub fn new(app: &YeduApp, rth: &ReaderTheme) -> Self {
        Self {
            desk: rth.desk(),
            empty: rth.page(),
            line: with_alpha(gpui::black(), 0.35),
            accent: rth.accent(),
            words: rth.words.map(hex),
            underline: app.reader_prefs.highlight_underline,
            dark: rth.dark,
        }
    }
}

pub fn render_comic(app: &mut YeduApp, window: &mut Window, cx: &mut Context<YeduApp>) -> Div {
    let rth = app.effective_reader_theme();
    let th = YeduTheme::for_reader_theme(&rth, app.store.settings.text_scale());
    let Some(c) = app.comic.as_ref() else {
        return div().flex_1().size_full().bg(rth.desk());
    };
    let viewport = window.viewport_size();
    let bar = f32::from(th.sz(BAR));
    let panel = if c.panel {
        th.sz(PANEL).min(viewport.width * 0.5)
    } else {
        px(0.0)
    };
    let stage = size(viewport.width - panel, viewport.height);
    // Pages keep their place when the bars go. A strip runs under them.
    let edge = if c.is_strip() || window.is_fullscreen() {
        px(0.0)
    } else {
        px(bar + MARGIN)
    };
    let area = Bounds::new(
        point(px(0.0), edge),
        size(stage.width, (stage.height - edge * 2.0).max(px(1.0))),
    );
    app.prepare_comic(area, window, cx);

    let mut root = div()
        .id("comic-reader")
        .relative()
        .flex_1()
        .size_full()
        .overflow_hidden()
        .bg(rth.desk())
        .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _, cx| {
            if ev.pressed_button == Some(MouseButton::Left) {
                slide(this, ev.position.x, cx);
            }
        }))
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(|this, _, _, cx| {
                if let Some(c) = this.comic.as_mut()
                    && std::mem::take(&mut c.sliding)
                {
                    this.show_comic_bars(cx);
                }
            }),
        )
        // First, so it runs after the pages have said whether the pointer is
        // on text (see `render_reader`).
        .child({
            let app = cx.entity();
            canvas(
                |_, _, _| (),
                move |_, _, window: &mut Window, _| {
                    window.on_mouse_event(move |ev: &MouseMoveEvent, phase, _, cx| {
                        if phase == gpui::DispatchPhase::Bubble {
                            app.update(cx, |this, cx| {
                                this.reader_pointer_moved(ev.position, cx);
                                this.comic_pointer(ev.position, bar, cx);
                            });
                        }
                    });
                },
            )
            .absolute()
            .size_0()
        })
        .child(render_stage(app, stage, &rth, window, cx));

    let Some(c) = app.comic.as_ref() else {
        return div().flex_1().child(root);
    };
    for (page, place) in c.places() {
        if let Some(why) = c.broken.get(&page) {
            root = root.child(notice(
                &rth,
                "This page could not be opened",
                why.clone(),
                (
                    area.origin.x + px((place.x0 + place.x1) / 2.0),
                    area.origin.y
                        + px((place.y0.max(0.0) + place.y1.min(f32::from(area.size.height))) / 2.0),
                ),
            ));
        }
    }

    let faded = c.bars_changed.elapsed().as_secs_f32() / FADE.as_secs_f32();
    let faded = if app.reduce_motion {
        1.0
    } else {
        faded.min(1.0)
    };
    if faded < 1.0 {
        window.request_animation_frame();
    }
    let shown = if c.bars { faded } else { 1.0 - faded };
    if shown > 0.0 {
        root = root
            .child(
                render_top(app, &rth, &th, window, cx)
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .opacity(shown),
            )
            .child(
                render_bottom(app, &rth, &th, cx)
                    .absolute()
                    .bottom_0()
                    .left_0()
                    .right_0()
                    .opacity(shown),
            );
    }
    let Some(c) = app.comic.as_ref() else {
        return div().flex_1().child(root);
    };
    if c.reading.is_some_and(|page| c.shown().contains(&page)) {
        root = root.child(progress_line(
            app.reduce_motion,
            bar,
            stage.width.into(),
            &rth,
        ));
    }
    if c.panel {
        root = root.child(
            render_panel(app, &rth, &th, window, cx)
                .absolute()
                .top(px(bar))
                .bottom(px(bar))
                .right_0()
                .w(panel),
        );
    }
    if let Some(card) = render_offer(app, &rth, &th, cx) {
        root = root.child(
            div()
                .absolute()
                .left_0()
                .w(stage.width)
                .bottom(px(bar + 16.0))
                .flex()
                .justify_center()
                .child(card),
        );
    }
    match app.comic.as_ref().and_then(|c| c.menu) {
        Some(Menu::Language) => root = root.child(render_languages(app, &th, window, cx)),
        Some(Menu::View) => root = root.child(render_view_menu(app, &th, window, cx)),
        None => {}
    }
    if app.active_lookup.is_some() {
        root = root.child(app.dict_popup_view.clone());
    }
    div().flex().flex_1().size_full().child(root)
}

fn notice(rth: &ReaderTheme, title: &str, why: String, at: (Pixels, Pixels)) -> Div {
    let width = px(300.0);
    div()
        .absolute()
        .left(at.0 - width / 2.0)
        .top(at.1 - px(40.0))
        .w(width)
        .flex()
        .flex_col()
        .items_center()
        .gap(px(6.0))
        .text_center()
        .child(icon(Icon::Error, 22.0, false, rth.muted()))
        .child(
            div()
                .text_size(gpui::rems(14.0 / 16.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rth.text())
                .child(title.to_owned()),
        )
        .child(
            div()
                .text_size(gpui::rems(12.0 / 16.0))
                .text_color(rth.muted())
                .child(why),
        )
}

// ------------------------------------------------------------------ pages

fn sheets(app: &YeduApp, stage: gpui::Size<Pixels>) -> Vec<Sheet> {
    let Some(c) = app.comic.as_ref() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let wide = f32::from(stage.width);
    let mut add = |places: Vec<(usize, Rect)>, shift: f32| {
        for (page, place) in places {
            let place = place.shifted(shift, 0.0);
            out.push(sheet(app, c, page, place));
        }
    };
    match &c.turn {
        Some(turn) => {
            let passed = turn.started.elapsed().as_secs_f32() / TURN.as_secs_f32();
            let t = ease_out_cubic(passed);
            let from = if turn.from_right { wide } else { -wide };
            add(c.places_of(turn.from), -from * t);
            add(c.places(), from * (1.0 - t));
        }
        None => add(c.places(), 0.0),
    }
    out
}

fn sheet(app: &YeduApp, c: &ComicReader, page: usize, place: Rect) -> Sheet {
    let corner = c.area.origin;
    let on = |v: f32, from: Pixels| ((v + f32::from(from)) * c.screen).round() as i32;
    let (left, top) = (on(place.x0, corner.x), on(place.y0, corner.y));
    let mut width = on(place.x1, corner.x) - left;
    let mut height = on(place.y1, corner.y) - top;
    let drawn = c.drawn.get(&page);
    if let Some(d) = drawn
        && (d.width as i32 - width).abs() <= 1
    {
        // Pixel for pixel. A strip's pages still have to meet.
        width = d.width as i32;
        if !c.is_strip() {
            height = d.height as i32;
        }
    }
    let words = c.words.get(&page);
    let lookup = app.active_lookup.as_ref();
    let lookup = lookup.filter(|l| l.chapter_idx == page && c.turn.is_none());
    let looked_up = lookup
        .and_then(|l| Some((l, &words?.bubbles.get(l.para_idx)?.bubble)))
        .map(|(l, bubble)| {
            let ranges = l.highlight_byte_ranges.iter();
            ranges.flat_map(|r| bubble.rects(r.clone())).collect()
        })
        .unwrap_or_default();
    let selected = c
        .selected
        .filter(|s| s.0 == page)
        .and_then(|s| Some(words?.bubbles.get(s.1)?.bubble.rect));
    Sheet {
        left,
        top,
        width,
        height,
        tiles: drawn.map(|d| d.tiles.clone()).unwrap_or_default(),
        rows: drawn.map_or(1, |d| d.height),
        scale: place.width() / c.sizes[page].map_or(1000, |s| s.0).max(1) as f32,
        words: Words {
            marks: words.map(|w| w.marks.clone()).unwrap_or_default(),
            looked_up,
            selected,
        },
    }
}

fn paint(sheets: &[Sheet], look: &Look, screen: f32, bounds: Bounds<Pixels>, window: &mut Window) {
    // `paint_image` rounds the corner down and the size up; a little inside
    // the pixel it lands exactly on it.
    let exact = |left: i32, top: i32, width: i32, height: i32| {
        Bounds::new(
            point(
                px((left as f32 + 0.01) / screen),
                px((top as f32 + 0.01) / screen),
            ),
            size(
                px((width as f32 - 0.02) / screen),
                px((height as f32 - 0.02) / screen),
            ),
        )
    };
    for s in sheets {
        if s.tiles.is_empty() {
            window.paint_quad(fill(exact(s.left, s.top, s.width, s.height), look.empty));
            continue;
        }
        let row = |n: usize| {
            let rows = (n as u32 * TILE).min(s.rows);
            (f64::from(rows) * f64::from(s.height) / f64::from(s.rows)).round() as i32
        };
        for (n, tile) in s.tiles.iter().enumerate() {
            let (from, to) = (row(n), row(n + 1));
            let place = exact(s.left, s.top + from, s.width, to - from);
            if place.intersects(&bounds) {
                let _ = window.paint_image(place, Default::default(), tile.clone(), 0, false);
            }
        }
    }
    // Where two pages of a spread meet.
    for pair in sheets.windows(2) {
        let (a, b) = (&pair[0], &pair[1]);
        let meet = if a.left < b.left { b.left } else { a.left };
        if a.top == b.top
            && (a.left + a.width - meet)
                .abs()
                .min((b.left + b.width - meet).abs())
                <= 2
        {
            let line = exact(meet, a.top, 1, a.height.max(b.height));
            window.paint_quad(fill(line, look.line));
        }
    }
    for s in sheets {
        let corner = point(px(s.left as f32 / screen), px(s.top as f32 / screen));
        paint_words(&s.words, look, corner, s.scale, bounds, window);
    }
}

/// `corner` is the picture's, and `scale` the size of one of its pixels.
pub fn paint_words(
    s: &Words,
    look: &Look,
    corner: gpui::Point<Pixels>,
    scale: f32,
    bounds: Bounds<Pixels>,
    window: &mut Window,
) {
    let on_page = |r: &Rect, grow: f32| {
        Bounds::new(
            point(
                corner.x + px(r.x0 * scale - grow),
                corner.y + px(r.y0 * scale - grow),
            ),
            size(
                px(r.width() * scale + grow * 2.0),
                px(r.height() * scale + grow * 2.0),
            ),
        )
    };
    if let Some(r) = &s.selected {
        let mut quad = fill(on_page(r, 5.0), with_alpha(look.accent, 0.16));
        quad.corner_radii = px(8.0).into();
        quad.border_widths = px(2.0).into();
        quad.border_color = look.accent;
        window.paint_quad(quad);
    }
    for r in &s.looked_up {
        let mut quad = fill(on_page(r, 1.5), with_alpha(look.accent, 0.36));
        quad.corner_radii = px(4.0).into();
        window.paint_quad(quad);
    }
    for (status, vertical, rects) in s.marks.iter() {
        let n = match status {
            Status::NotInAnki => 0,
            Status::New => 1,
            Status::Learning => 2,
            Status::Young => 3,
            Status::Mature | Status::Listed => 4,
        };
        for r in rects {
            let place = on_page(r, 0.0);
            if !place.intersects(&bounds) {
                continue;
            }
            let quad = if look.underline {
                // Beside a column of text, under a row.
                let across = if *vertical {
                    place.size.width
                } else {
                    place.size.height
                };
                let thick = (across * 0.14).clamp(px(2.0), px(5.0));
                let line = if *vertical {
                    Bounds::new(
                        point(place.right() - thick * 0.25, place.top()),
                        size(thick, place.size.height),
                    )
                } else {
                    Bounds::new(
                        point(place.left(), place.bottom() - thick * 0.25),
                        size(place.size.width, thick),
                    )
                };
                let mut quad = fill(line, with_alpha(look.words[n], 0.95));
                quad.corner_radii = (thick / 2.0).into();
                quad
            } else {
                let alpha = if look.dark { 0.34 } else { 0.28 };
                fill(place, with_alpha(look.words[n], alpha))
            };
            window.paint_quad(quad);
        }
    }
}

fn render_stage(
    app: &mut YeduApp,
    stage: gpui::Size<Pixels>,
    rth: &ReaderTheme,
    window: &mut Window,
    cx: &mut Context<YeduApp>,
) -> impl IntoElement {
    let sheets = sheets(app, stage);
    let turning = app.comic.as_ref().is_some_and(|c| c.turn.is_some());
    // Pictures of the next pages go to the graphics card ahead, one with each
    // frame, so that a page turn has nothing left to do.
    let ahead = if turning {
        None
    } else {
        app.comic.as_mut().and_then(ComicReader::next_to_warm)
    };
    if ahead.is_some() {
        window.request_animation_frame();
    }
    let look = Look::new(app, rth);
    let screen = window.scale_factor();
    let targets = app.reader_hover_targets.clone();
    let grabbing = app
        .comic
        .as_ref()
        .is_some_and(|c| c.drag.as_ref().is_some_and(|d| d.moved));

    div()
        .id("comic-pages")
        .absolute()
        .top_0()
        .left_0()
        .w(stage.width)
        .h(stage.height)
        .overflow_hidden()
        .when(grabbing, |d| d.cursor(CursorStyle::ClosedHand))
        .child(
            canvas(
                move |bounds, window, _| {
                    targets.register_comic(window.insert_hitbox(bounds, HitboxBehavior::Normal));
                },
                move |bounds, (), window, _| {
                    window.paint_quad(fill(bounds, look.desk));
                    if let Some(tile) = ahead {
                        let nowhere = ContentMask {
                            bounds: Bounds::new(bounds.origin, size(px(0.0), px(0.0))),
                        };
                        window.with_content_mask(Some(nowhere), |window| {
                            let place = Bounds::new(bounds.origin, size(px(1.0), px(1.0)));
                            let _ = window.paint_image(place, Default::default(), tile, 0, false);
                        });
                    }
                    paint(&sheets, &look, screen, bounds, window);
                },
            )
            .size_full(),
        )
        .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _, cx| {
            let at = ev.position;
            if ev.pressed_button == Some(MouseButton::Left) {
                let Some(d) = this.comic.as_mut().and_then(|c| c.drag.as_mut()) else {
                    return;
                };
                let away = at - d.start;
                d.moved |= f32::from(away.x).hypot(f32::from(away.y)) > 4.0;
                if d.moved {
                    let by = at - d.last;
                    d.last = at;
                    this.comic_pan(f32::from(by.x), f32::from(by.y), cx);
                }
                return;
            }
            if this.popup_resize_drag.is_none()
                && !this.popup_lookup_off()
                && this.dict_engine.modifier.is_held(&ev.modifiers)
            {
                this.comic_lookup(at, false, cx);
            } else if this.comic.as_ref().is_some_and(|c| c.text_at(at).is_some()) {
                this.note_pointer_on_text(at);
            }
        }))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, ev: &MouseDownEvent, _, cx| {
                let closed = this.close_all_popups();
                if closed {
                    this.popup_dismissed_at = std::time::Instant::now();
                }
                let Some(c) = this.comic.as_mut() else {
                    return;
                };
                // A click that closes something does nothing else, unless it
                // is on another word.
                let closed = c.menu.take().is_some() || closed;
                let other = c.text_at(ev.position).is_some();
                c.drag = (!closed || other).then_some(Drag {
                    start: ev.position,
                    last: ev.position,
                    moved: false,
                });
                cx.notify();
            }),
        )
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(|this, ev: &gpui::MouseUpEvent, _, cx| {
                let drag = this.comic.as_mut().and_then(|c| c.drag.take());
                if drag.is_some_and(|d| !d.moved) {
                    this.comic_click(ev.position, cx);
                }
                cx.notify();
            }),
        )
        .on_scroll_wheel(cx.listener(|this, ev: &ScrollWheelEvent, _, cx| {
            this.comic_wheel(ev, cx);
        }))
}

/// Moves along the slider; `false` when nobody holds it.
fn slide(app: &mut YeduApp, x: Pixels, cx: &mut Context<YeduApp>) -> bool {
    let Some(c) = app.comic.as_ref().filter(|c| c.sliding) else {
        return false;
    };
    let along = ((x - c.slider.left()) / c.slider.size.width.max(px(1.0))).clamp(0.0, 1.0);
    let page = (along * c.sizes.len().saturating_sub(1) as f32).round() as usize;
    if page != c.page {
        app.comic_go(page, cx);
    }
    true
}

pub fn progress_line(
    reduce: bool,
    top: f32,
    width: gpui::DefiniteLength,
    rth: &ReaderTheme,
) -> AnyElement {
    let line = div().absolute().h(px(2.0)).bg(rth.accent());
    let holder = div()
        .absolute()
        .top(px(top - 1.0))
        .left_0()
        .w(width)
        .h(px(2.0))
        .overflow_hidden();
    if reduce {
        return holder
            .child(line.left_0().w_full().opacity(0.7))
            .into_any_element();
    }
    let sweep = Animation::new(Duration::from_millis(1100)).repeat();
    holder
        .child(line.w(gpui::relative(0.25)).with_animation(
            "comic-reading",
            sweep,
            move |line, t| line.left(gpui::relative(t * 1.25 - 0.25)),
        ))
        .into_any_element()
}

// ------------------------------------------------------------------- bars

fn font_of(app: &YeduApp, lang: Lang) -> Option<SharedString> {
    lang.is_zh().then(|| app.chinese_ui_font_family()).flatten()
}

fn render_top(
    app: &YeduApp,
    rth: &ReaderTheme,
    th: &YeduTheme,
    window: &Window,
    cx: &mut Context<YeduApp>,
) -> Div {
    let Some(c) = app.comic.as_ref() else {
        return div();
    };
    let small = window.viewport_size().width < th.sz(820.0);
    let full = window.is_fullscreen();
    let linux_csd = cfg!(target_os = "linux")
        && matches!(window.window_decorations(), Decorations::Client { .. });
    let (name, more) = match c.comic.volume_name() {
        Some(volume) if !c.comic.series.is_empty() => (&c.comic.series, Some(volume)),
        volume => (&c.comic.title, volume),
    };
    let left = if cfg!(target_os = "macos") && !full {
        76.0
    } else {
        14.0
    };
    let right = if cfg!(windows) || linux_csd {
        0.0
    } else {
        14.0
    };
    let words = app.store.settings.comics_reader.words;
    div()
        .occlude()
        .w_full()
        .h(th.sz(BAR))
        .pl(px(left))
        .pr(px(right))
        .bg(rth.bar())
        .border_b_1()
        .border_color(rth.border())
        .flex()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .child(
            div()
                .flex()
                .flex_shrink()
                .min_w_0()
                .items_center()
                .gap(px(10.0))
                .child(
                    bar_button("comic-back", None, Some(Icon::Back), false, rth, th)
                        .tooltip(tip("Back (Esc)", th.dark))
                        .on_click(cx.listener(|this, _, _, cx| this.exit_comic(cx))),
                )
                .child(
                    div()
                        .when_some(font_of(app, c.lang), |d, f| d.font_family(f))
                        .min_w_0()
                        .truncate()
                        .text_size(gpui::rems(14.0 / 16.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rth.text())
                        .child(name.clone()),
                )
                .when_some(more.filter(|_| !small), |d, more| {
                    d.child(
                        div()
                            .flex_shrink_0()
                            .text_size(gpui::rems(12.5 / 16.0))
                            .text_color(rth.muted())
                            .child(more),
                    )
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
                        "comic-lang",
                        (!small).then_some(c.lang.spec().native),
                        Some(Icon::Languages),
                        c.menu == Some(Menu::Language),
                        rth,
                        th,
                    )
                    .child(icon(Icon::Expand, 11.0, false, rth.subtle()))
                    .tooltip(tip("The language this comic is in", th.dark))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.toggle_comic_menu(Menu::Language, cx);
                    })),
                )
                .child(
                    bar_button(
                        "comic-words",
                        (!small).then_some("Unknown words"),
                        Some(if words {
                            Icon::MarkUnknown
                        } else {
                            Icon::Hidden
                        }),
                        words,
                        rth,
                        th,
                    )
                    .tooltip(tip("Mark words you don’t know (U)", th.dark))
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_comic_words(cx))),
                )
                .child(
                    bar_button("comic-text", None, Some(Icon::TextFile), c.panel, rth, th)
                        .tooltip(tip("Text on this page (C)", th.dark))
                        .on_click(cx.listener(|this, _, _, cx| this.toggle_comic_panel(cx))),
                )
                .child(
                    bar_button(
                        "comic-view",
                        None,
                        Some(Icon::PageLayout),
                        c.menu == Some(Menu::View),
                        rth,
                        th,
                    )
                    .tooltip(tip("Pages, direction and size", th.dark))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.toggle_comic_menu(Menu::View, cx);
                    })),
                )
                .child(
                    bar_button(
                        "comic-full",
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
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.toggle_comic_full_screen(window, cx);
                    })),
                )
                .when(!full, |d| {
                    let (max, controls) = (window.is_maximized(), window.window_controls());
                    window_buttons(d, max, linux_csd, controls, rth, th, cx)
                }),
        )
}

fn render_bottom(
    app: &YeduApp,
    rth: &ReaderTheme,
    th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> Div {
    let Some(c) = app.comic.as_ref() else {
        return div();
    };
    let last = c.sizes.len().saturating_sub(1).max(1);
    let along = (c.page as f32 / last as f32).min(1.0);
    let ent = cx.entity();
    let knob = 14.0;
    let slider = div()
        .id("comic-slider")
        .relative()
        .flex_1()
        .h(th.sz(28.0))
        .cursor(CursorStyle::PointingHand)
        .child(
            canvas(
                move |bounds, _, cx| {
                    ent.update(cx, |this, _| {
                        if let Some(c) = this.comic.as_mut() {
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
            cx.listener(|this, ev: &MouseDownEvent, _, cx| {
                if let Some(c) = this.comic.as_mut() {
                    c.sliding = true;
                    slide(this, ev.position.x, cx);
                }
                cx.stop_propagation();
            }),
        );
    let at_end = c.at_end();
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
            bar_button("comic-prev", None, Some(Icon::Previous), false, rth, th)
                .tooltip(tip("Turn left (←)", th.dark))
                .on_click(cx.listener(|this, _, _, cx| this.comic_side(false, cx))),
        )
        .child(slider)
        .child(
            div()
                .flex_shrink_0()
                .text_size(gpui::rems(13.0 / 16.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rth.text())
                .child(c.page_label()),
        )
        .child(
            bar_button("comic-next", None, Some(Icon::Next), false, rth, th)
                .tooltip(tip("Turn right (→)", th.dark))
                .on_click(cx.listener(|this, _, _, cx| this.comic_side(true, cx))),
        )
        .when_some(c.next.as_ref(), |d, next| {
            let id = next.id.clone();
            d.child(
                bar_button("comic-volume", Some("Next volume"), None, at_end, rth, th)
                    .child(icon(Icon::NextChapter, 12.0, false, rth.subtle()))
                    .tooltip(tip(next.title.clone(), th.dark))
                    .on_click(cx.listener(move |this, _, _, cx| this.open_comic(&id, cx))),
            )
        })
}

// ------------------------------------------------------------------ menus

pub fn menu_place(right: f32, th: &YeduTheme, window: &Window) -> Stateful<Div> {
    let caption = if window.is_fullscreen() {
        0.0
    } else if cfg!(windows) || cfg!(target_os = "linux") {
        138.0
    } else {
        0.0
    };
    let vp = window.viewport_size();
    let vp_w = f32::from(vp.width);
    let vp_h = f32::from(vp.height);
    let desired_r = f32::from(th.sz(right + caption));
    let clamped_r = desired_r.min((vp_w - 260.0 * th.ui_scale).max(14.0));
    let max_h = (vp_h - f32::from(th.sz(BAR + 20.0))).max(180.0);
    popover_surface(th)
        .id("comic-menu-popover")
        .occlude()
        .absolute()
        .top(th.sz(BAR + 6.0))
        .right(px(clamped_r))
        .max_w(px((vp_w - 28.0).max(200.0)))
        .max_h(px(max_h))
        .overflow_y_scroll()
        .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
}

fn render_languages(
    app: &YeduApp,
    th: &YeduTheme,
    window: &Window,
    cx: &mut Context<YeduApp>,
) -> Stateful<Div> {
    let now = app.comic.as_ref().map(|c| c.lang);
    let mut menu = menu_place(150.0, th, window).flex().flex_col();
    for lang in app.visible_languages(now.as_slice()) {
        menu = menu.child(
            menu_row(
                ("comic-lang", lang as usize),
                lang.spec().native,
                Some(if now == Some(lang) {
                    Icon::Confirm
                } else {
                    Icon::Languages
                }),
                None,
                th,
            )
            .on_click(cx.listener(move |this, _, _, cx| this.set_comic_lang(lang, cx))),
        );
    }
    menu
}

pub fn setting(label: &str, control: impl IntoElement, th: &YeduTheme) -> Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(th.sz(20.0))
        .child(
            div()
                .text_size(gpui::rems(13.0 / 16.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(th.text)
                .child(label.to_owned()),
        )
        .child(control)
}

fn render_view_menu(
    app: &YeduApp,
    th: &YeduTheme,
    window: &Window,
    cx: &mut Context<YeduApp>,
) -> Stateful<Div> {
    let Some(c) = app.comic.as_ref() else {
        return div().id("comic-view-empty");
    };
    let mut pages = segmented_track(th);
    for (id, label, mode) in [
        ("comic-single", "One page", Mode::Single),
        ("comic-spread", "Two pages", Mode::Spread),
        ("comic-strip", "Long strip", Mode::Strip),
    ] {
        pages = pages.child(
            segmented_item(id, label, c.comic.mode == mode, th).on_click(
                cx.listener(move |this, _, _, cx| this.change_comic(|c| c.mode = mode, cx)),
            ),
        );
    }
    let mut direction = segmented_track(th);
    for (id, label, rtl) in [
        ("comic-ltr", "Left to right", false),
        ("comic-rtl", "Right to left", true),
    ] {
        direction = direction.child(
            segmented_item(id, label, c.comic.right_to_left == rtl, th)
                .on_click(cx.listener(move |this, _, _, cx| this.set_comic_direction(rtl, cx))),
        );
    }
    let mut fits = segmented_track(th);
    for (id, label, fit) in [
        ("comic-fit-page", "Page", Fit::Page),
        ("comic-fit-width", "Width", Fit::Width),
        ("comic-fit-height", "Height", Fit::Height),
        ("comic-fit-original", "Original", Fit::Original),
    ] {
        fits = fits.child(
            segmented_item(id, label, c.fit == fit, th)
                .on_click(cx.listener(move |this, _, _, cx| this.set_comic_fit(fit, cx))),
        );
    }
    let zoom = segmented_track(th)
        .child(
            segmented_item("comic-zoom-out", "", false, th)
                .px(th.sz(9.0))
                .child(icon(Icon::Remove, 12.0, false, th.subtext1))
                .on_click(cx.listener(|this, _, _, cx| this.comic_zoom(0.8, None, cx))),
        )
        .child(
            segmented_item("comic-zoom", format!("{:.0}%", c.zoom * 100.0), false, th)
                .on_click(cx.listener(|this, _, _, cx| this.comic_unzoom(cx))),
        )
        .child(
            segmented_item("comic-zoom-in", "", false, th)
                .px(th.sz(9.0))
                .child(icon(Icon::Add, 12.0, false, th.subtext1))
                .on_click(cx.listener(|this, _, _, cx| this.comic_zoom(1.25, None, cx))),
        );
    let shift = c.comic.shift;
    menu_place(8.0, th, window)
        .p(th.sz(14.0))
        .flex()
        .flex_col()
        .gap(th.sz(12.0))
        .child(setting("Pages", pages, th))
        .when(!c.is_strip(), |d| {
            d.child(setting("Direction", direction, th))
        })
        .when(c.comic.mode == Mode::Spread, |d| {
            let on = toggle_switch("comic-shift", !shift, th).on_click(
                cx.listener(move |this, _, _, cx| this.change_comic(|c| c.shift = !shift, cx)),
            );
            d.child(setting("First page alone", on, th))
        })
        .when(!c.is_strip(), |d| d.child(setting("Fit", fits, th)))
        .child(setting("Size", zoom, th))
        .child(crate::comic_clock::clock_row(&app.comic_clock, th, cx))
        .child(
            menu_row(
                "comic-settings",
                "Text recognition settings",
                Some(Icon::Settings),
                None,
                th,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                if let Some(c) = this.comic.as_mut() {
                    c.menu = None;
                }
                this.open_settings(SettingsPage::Comics, cx);
            })),
        )
}

// ------------------------------------------------------------------- text

fn engine_name(app: &YeduApp, lang: Lang) -> &'static str {
    match hanstat::ocr::engine_for(app.store.settings.comics_ocr, lang) {
        hanstat::ocr::Engine::PpOcr if lang.is_ja() => "PP-OCRv6 Manga",
        hanstat::ocr::Engine::PpOcr => "PP-OCRv6",
        hanstat::ocr::Engine::ScreenAi => "Chrome Screen AI",
    }
}

/// A card for what is missing before words can be looked up.
fn render_offer(
    app: &YeduApp,
    rth: &ReaderTheme,
    th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> Option<Div> {
    let c = app.comic.as_ref()?;
    if app.comic_later {
        return None;
    }
    offer_card(app, c.problem.as_ref()?, c.lang, "this comic", rth, th, cx)
}

/// `place` is what can't be read yet.
pub fn offer_card(
    app: &YeduApp,
    problem: &OcrError,
    lang: Lang,
    place: &str,
    rth: &ReaderTheme,
    th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> Option<Div> {
    let (title, text, download) = match problem {
        OcrError::NotInstalled => {
            let engine = hanstat::ocr::engine_for(app.store.settings.comics_ocr, lang);
            let missing = hanstat::ocr::missing(engine, lang);
            let size: u64 = missing.iter().map(|m| m.total_size()).sum();
            let size = format!("{} MB", size.div_ceil(1_000_000));
            let name = engine_name(app, lang);
            let text = format!(
                "Download the {name} text reader ({size}). It works offline and nothing leaves your computer."
            );
            (
                format!("Look up words in {place}"),
                text,
                Some((size, missing)),
            )
        }
        e @ OcrError::Unavailable(_) => (
            "Words can’t be looked up here".to_owned(),
            e.to_string(),
            None,
        ),
        // In the panel: the next page may be read again.
        OcrError::Failed(_) => return None,
    };
    let waiting = app.model_downloading.is_some();
    let buttons = div()
        .flex()
        .gap(px(8.0))
        .when_some(download, |d, (size, missing)| {
            let label = if waiting {
                "Downloading…".to_owned()
            } else {
                format!("Download {size}")
            };
            d.child(
                button(
                    "comic-download",
                    label,
                    Some(Icon::Download),
                    ButtonVariant::Primary,
                    waiting,
                    th,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.download_models_bg(missing.clone(), cx);
                })),
            )
        })
        .when(!waiting, |d| {
            d.child(
                button(
                    "comic-later",
                    "Not now",
                    None,
                    ButtonVariant::Secondary,
                    false,
                    th,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.comic_later = true;
                    cx.notify();
                })),
            )
        });
    Some(
        div()
            .occlude()
            .w(th.sz(440.0))
            .max_w_full()
            .p(th.sz(16.0))
            .rounded(px(14.0))
            .bg(rth.bar())
            .border_1()
            .border_color(rth.border())
            .shadow(th.popover_shadow())
            .flex()
            .flex_col()
            .gap(th.sz(10.0))
            .child(
                div()
                    .text_size(gpui::rems(14.0 / 16.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rth.text())
                    .child(title),
            )
            .child(
                div()
                    .text_size(gpui::rems(13.0 / 16.0))
                    .line_height(gpui::rems(19.0 / 16.0))
                    .text_color(rth.subtle())
                    .child(text),
            )
            .child(buttons),
    )
}

fn render_panel(
    app: &YeduApp,
    rth: &ReaderTheme,
    th: &YeduTheme,
    window: &mut Window,
    cx: &mut Context<YeduApp>,
) -> Div {
    let Some(c) = app.comic.as_ref() else {
        return div();
    };
    let small = |text: String| {
        div()
            .text_size(gpui::rems(12.0 / 16.0))
            .line_height(gpui::rems(18.0 / 16.0))
            .text_color(rth.muted())
            .child(text)
    };
    let shown = c.shown();
    let several = shown.len() > 1;
    let mut list = div().flex().flex_col().gap(px(4.0));
    let mut any = false;
    for page in shown.clone() {
        let Some(words) = c.words.get(&page) else {
            continue;
        };
        if several && !words.bubbles.is_empty() {
            list = list.child(small(format!("Page {}", page + 1)).pt(px(8.0)).px(px(12.0)));
        }
        for (n, b) in words.bubbles.iter().enumerate() {
            any = true;
            let chosen = c.selected == Some((page, n));
            let editing = c.editing.as_ref();
            let editing = editing.filter(|e| e.page == page && e.key == b.key);
            let hover = with_alpha(rth.muted(), 0.10);
            let text = match editing {
                Some(e) => div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(e.input.update(cx, |input, cx| {
                        input.render_with_theme(th, window, cx).into_any_element()
                    }))
                    .child(small("Enter saves, Esc cancels.".to_owned())),
                None => div()
                    .flex_1()
                    .min_w_0()
                    .when_some(font_of(app, c.lang), |d, f| d.font_family(f))
                    .text_size(gpui::rems(15.0 / 16.0))
                    .line_height(gpui::rems(22.0 / 16.0))
                    .text_color(rth.text())
                    .child(b.bubble.text.clone())
                    .when(b.corrected, |d| d.child(small("Edited".to_owned()))),
            };
            list = list.child(
                div()
                    .id(("comic-line", page * 1000 + n))
                    .flex()
                    .items_start()
                    .gap(px(10.0))
                    .px(px(12.0))
                    .py(px(9.0))
                    .rounded(px(9.0))
                    .border_1()
                    .border_color(with_alpha(rth.border(), 0.0))
                    .when(chosen, |d| {
                        d.bg(with_alpha(rth.muted(), 0.16))
                            .border_color(rth.border())
                    })
                    .when(editing.is_none(), |d| {
                        d.cursor(CursorStyle::PointingHand)
                            .hover(move |s| s.bg(hover))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.select_comic_text(page, n, cx);
                            }))
                    })
                    .child(
                        div()
                            .w(px(16.0))
                            .pt(px(1.0))
                            .flex_shrink_0()
                            .text_size(gpui::rems(12.0 / 16.0))
                            .text_color(rth.muted())
                            .child((n + 1).to_string()),
                    )
                    .child(text)
                    .when(chosen && editing.is_none() && b.corrected, |d| {
                        d.child(
                            bar_button("comic-undo", None, Some(Icon::Undo), false, rth, th)
                                .tooltip(tip("Use the text that was read", th.dark))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.correct_comic(None, cx);
                                })),
                        )
                    })
                    .when(chosen && editing.is_none(), |d| {
                        d.child(
                            bar_button("comic-edit", None, Some(Icon::Edit), false, rth, th)
                                .tooltip(tip("Correct this text", th.dark))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.edit_comic_text(window, cx);
                                })),
                        )
                    }),
            );
        }
    }
    let note = if c.reading.is_some_and(|p| shown.contains(&p)) && !any {
        "Reading the text…".to_owned()
    } else if let Some(problem) = &c.problem {
        format!("{problem}.")
    } else if !any && shown.clone().all(|p| c.words.contains_key(&p)) {
        "There is no text on this page.".to_owned()
    } else if !any {
        "Reading the text…".to_owned()
    } else if c.has_given_text() {
        "From this comic’s Mokuro file. Select a line to find it in the picture. Edits are kept for this page.".to_owned()
    } else {
        format!(
            "Read with {}. Select a line to find it in the picture. Edits are kept for this page.",
            engine_name(app, app.comic.as_ref().map_or(Lang::Zh, |c| c.lang))
        )
    };
    div()
        .occlude()
        .bg(rth.page())
        .border_l_1()
        .border_color(rth.border())
        .flex()
        .flex_col()
        .child(
            div()
                .flex()
                .flex_shrink_0()
                .items_center()
                .gap(px(4.0))
                .px(px(18.0))
                .pt(px(12.0))
                .pb(px(8.0))
                .child(
                    div()
                        .flex_1()
                        .text_size(gpui::rems(15.0 / 16.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rth.text())
                        .child("Text on this page"),
                )
                .child(
                    bar_button("comic-copy", None, Some(Icon::Copy), false, rth, th)
                        .tooltip(tip("Copy it all", th.dark))
                        .on_click(cx.listener(|this, _, _, cx| this.copy_comic_text(cx))),
                )
                .child(
                    bar_button("comic-panel-close", None, Some(Icon::Close), false, rth, th)
                        .tooltip(tip("Close", th.dark))
                        .on_click(cx.listener(|this, _, _, cx| this.toggle_comic_panel(cx))),
                ),
        )
        .child(
            div()
                .id("comic-lines")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .px(px(6.0))
                .pb(px(16.0))
                .child(list)
                .child(small(note).px(px(12.0)).pt(px(14.0))),
        )
}

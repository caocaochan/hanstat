//! What decorates Home through the year. The dashboard is cached apart from the
//! clock, so only the layers that move are drawn again.
use super::{YeduApp, dashboard};
use crate::theme::hex_a;
use gpui::{
    AnyElement, AnyView, Background, Bounds, BoxShadow, Context, Div, Entity, FillOptions, LineCap,
    LineJoin, Path, PathBuilder, PathStyle, Pixels, Point, ScrollHandle, StrokeOptions,
    StyleRefinement, Task, WeakEntity, Window, canvas, div, fill, linear_color_stop,
    linear_gradient, point, prelude::*, px, size,
};
use hanstat_reading_core::seasonal::{self, Card, Drawing, Paint, Season, Shape, Stage};
use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

impl YeduApp {
    pub fn season(&self) -> Option<Season> {
        if !self.store.settings.seasonal_effects {
            return None;
        }
        let date = self.season_date();
        Season::on(date.year(), date.month() as u8, date.day() as u8)
    }

    /// The season's words for the line under the greeting.
    pub(super) fn season_greeting(&self) -> Option<String> {
        let date = self.season_date();
        Some(
            self.season()?
                .greeting(date.month() as u8, date.day() as u8),
        )
    }

    fn season_date(&self) -> jiff::civil::Date {
        // Scratch runs can look at any day: HANSTAT_SEASON_DATE=2027-02-20.
        #[cfg(debug_assertions)]
        {
            use std::sync::LazyLock;
            static DATE: LazyLock<Option<jiff::civil::Date>> =
                LazyLock::new(|| std::env::var("HANSTAT_SEASON_DATE").ok()?.parse().ok());
            if let Some(date) = *DATE {
                return date;
            }
        }
        self.local_date
    }
}

type Cards = Rc<[Cell<Option<Bounds<Pixels>>>; 4]>;

pub struct Scenery {
    dashboard: Entity<Dashboard>,
    clock: Entity<Clock>,
    cards: Cards,
    pub(super) scroll: ScrollHandle,
    timer: Option<Task<()>>,
}

/// Seconds of motion shown so far. It stands still while the timer is stopped.
struct Clock(f32);
struct Dashboard(WeakEntity<YeduApp>);

impl Render for Dashboard {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.0
            .update(cx, |app, cx| {
                let cards = app.home_scenery.as_ref().unwrap().cards.clone();
                for card in cards.iter() {
                    card.set(None);
                }
                let dark = app.theme().dark;
                let season = app.season();
                let tops = canvas(
                    |_, _, _| (),
                    move |viewport, _, window, _| {
                        let Some(season) = season else { return };
                        // One layer keeps all tops above the cards' blurred shadows
                        // even when what moves changes GPUI's primitive batching.
                        window.paint_layer(viewport, |window| {
                            for (i, card) in cards.iter().enumerate() {
                                if let Some(bounds) = card.get()
                                    && bounds.top() >= viewport.top()
                                    && bounds.top() < viewport.bottom() + px(12.0)
                                {
                                    let width = f32::from(bounds.size.width);
                                    let drawing = seasonal::tops(season, i as u8, width, dark);
                                    paint(window, bounds.origin, &drawing);
                                }
                            }
                        });
                    },
                )
                .absolute()
                .inset_0();
                // Cached with the cards. Only what moves needs the clock.
                div()
                    .relative()
                    .size_full()
                    .child(dashboard(app, window, cx))
                    .child(tops)
            })
            .unwrap()
    }
}

impl Scenery {
    fn new(window: &mut Window, cx: &mut Context<YeduApp>) -> Self {
        let parent = cx.entity();
        let dashboard = cx.new(|cx| {
            cx.observe(&parent, |_, _, cx| cx.notify()).detach();
            Dashboard(parent.downgrade())
        });
        let clock = cx.new(|cx| {
            cx.observe_window_activation(window, |_, _, cx| cx.notify())
                .detach();
            Clock(0.0)
        });
        Self {
            dashboard,
            clock,
            cards: Default::default(),
            scroll: ScrollHandle::new(),
            timer: None,
        }
    }

    fn animate(&mut self, running: bool, cx: &mut Context<YeduApp>) {
        if !running {
            self.timer = None;
        } else if self.timer.is_none() {
            self.timer = Some(self.clock.update(cx, |_, cx| {
                cx.spawn(async move |clock, cx| {
                    let mut last = Instant::now();
                    loop {
                        cx.background_executor()
                            .timer(Duration::from_millis(33))
                            .await;
                        let now = Instant::now();
                        // After a stall or sleep it goes on where it was.
                        let passed = (now - last).as_secs_f32().min(0.1);
                        last = now;
                        let ticked = clock.update(cx, |clock, cx| {
                            clock.0 += passed;
                            cx.notify();
                        });
                        if ticked.is_err() {
                            break;
                        }
                    }
                })
            }));
        }
    }
}

pub fn render_home(
    app: &mut YeduApp,
    window: &mut Window,
    cx: &mut Context<YeduApp>,
) -> AnyElement {
    let Some(season) = app.season() else {
        return dashboard(app, window, cx).into_any_element();
    };
    let th = app.theme();
    let animate = !app.reduce_motion;
    let scenery = app
        .home_scenery
        .get_or_insert_with(|| Scenery::new(window, cx));
    // An open dialog leaves Home in view, so it goes on moving behind it.
    scenery.animate(animate && window.is_window_active(), cx);
    let scene = Scene {
        season,
        dark: th.dark,
        animate,
        seconds: scenery.clock.read(cx).0,
        cards: scenery.cards.clone(),
        scroll: scenery.scroll.clone(),
    };
    let live = season.lives_on_cards(th.dark).then(|| scene.clone());
    div()
        .relative()
        .flex_1()
        .size_full()
        .overflow_hidden()
        .bg(th.mantle)
        .child(scene.layer(seasonal::behind))
        .child(
            AnyView::from(scenery.dashboard.clone()).cached(StyleRefinement::default().size_full()),
        )
        .children(live.map(|scene| scene.layer(seasonal::live)))
        .into_any_element()
}

#[derive(Clone)]
struct Scene {
    season: Season,
    dark: bool,
    animate: bool,
    seconds: f32,
    cards: Cards,
    scroll: ScrollHandle,
}

impl Scene {
    fn layer(self, draw: fn(Season, &Stage) -> Drawing) -> impl IntoElement {
        canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                let drawing = draw(self.season, &self.stage(bounds));
                window.paint_layer(bounds, |window| paint(window, bounds.origin, &drawing));
            },
        )
        .absolute()
        .inset_0()
    }

    fn stage(&self, area: Bounds<Pixels>) -> Stage {
        let cards = std::array::from_fn(|i| {
            self.cards[i].get().map(|card| Card {
                x: (card.left() - area.left()).into(),
                y: (card.top() - area.top()).into(),
                width: card.size.width.into(),
                height: card.size.height.into(),
            })
        });
        let width = f32::from(area.size.width);
        let (margin, header) = cards[0].map_or((0.0, 0.0), |card| {
            (
                card.x.min(width - card.x - card.width),
                card.y - f32::from(self.scroll.offset().y),
            )
        });
        Stage {
            width,
            height: area.size.height.into(),
            dark: self.dark,
            animate: self.animate,
            margin,
            // The greeting is there.
            free_corner: false,
            bar: 0.0,
            header,
            cards,
            seconds: self.seconds,
        }
    }
}

/// Measure after wrapping and scrolling. A sibling canvas paints outside the
/// cards' overflow clips, without adding layout space or mouse targets.
pub(super) fn track(app: &YeduApp, card: Div, index: usize) -> Div {
    let Some(scenery) = &app.home_scenery else {
        return card;
    };
    let cards = scenery.cards.clone();
    card.child(
        canvas(
            move |bounds, _, _| cards[index].set(Some(bounds)),
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0(),
    )
}

/// Call inside one layer: GPUI then draws the glows, the dots and the shapes in
/// this order, and all shapes in one pass.
fn paint(window: &mut Window, origin: Point<Pixels>, drawing: &Drawing) {
    let place = |[x, y]: [f32; 2]| origin + point(px(x), px(y));
    for glow in &drawing.glows {
        // A blurred disc that fades out at the radius. Half of its light stays in the middle.
        let blur = glow.radius * 0.29;
        let core = Bounds::centered_at(place(glow.at), size(px(blur * 2.4), px(blur * 2.4)));
        window.paint_shadows(
            core,
            px(blur * 1.2).into(),
            &[BoxShadow {
                color: hex_a(glow.rgb, (glow.alpha / 0.51).min(1.0)),
                offset: Point::default(),
                blur_radius: px(blur),
                spread_radius: px(0.0),
            }],
        );
    }
    for dot in &drawing.dots {
        let r = px(dot.radius);
        let disc = Bounds::centered_at(place(dot.at), size(r * 2.0, r * 2.0));
        window.paint_quad(fill(disc, hex_a(dot.rgb, dot.alpha)).corner_radii(r));
    }
    for (shape, contours) in drawing.contours() {
        if let Some(path) = path(shape, contours, place) {
            window.paint_path(path, background(shape.paint));
        }
    }
}

fn background(paint: Paint) -> Background {
    let [top, bottom] = [paint.top, paint.bottom].map(|(rgb, alpha)| hex_a(rgb, alpha));
    if paint.top == paint.bottom {
        top.into()
    } else {
        linear_gradient(
            180.0,
            linear_color_stop(top, 0.0),
            linear_color_stop(bottom, 1.0),
        )
    }
}

fn path<'a>(
    shape: &Shape,
    contours: impl Iterator<Item = &'a [[f32; 2]]>,
    place: impl Fn([f32; 2]) -> Point<Pixels>,
) -> Option<Path<Pixels>> {
    if shape.ribbons {
        // Thin blades need no tessellator: each is a strip between its two sides.
        let mut contours = contours.peekable();
        let mut path = Path::new(place(*contours.peek()?.first()?));
        let solid = (point(0.0, 1.0), point(0.0, 1.0), point(0.0, 1.0));
        for blade in contours {
            let at = |i: usize| place(blade[i]);
            let last = blade.len() - 1;
            for i in 0..blade.len() / 2 - 1 {
                path.push_triangle((at(i), at(i + 1), at(last - i)), solid);
                path.push_triangle((at(i + 1), at(last - i - 1), at(last - i)), solid);
            }
        }
        return Some(path);
    }
    let style = match shape.stroke {
        Some(width) => PathStyle::Stroke(
            StrokeOptions::default()
                .with_line_width(width)
                .with_line_cap(LineCap::Round)
                .with_line_join(LineJoin::Round),
        ),
        None => PathStyle::Fill(FillOptions::non_zero()),
    };
    let mut path = PathBuilder::default().with_style(style);
    for contour in contours {
        path.move_to(place(contour[0]));
        for &at in &contour[1..] {
            path.line_to(place(at));
        }
        if shape.stroke.is_none() {
            path.close();
        }
    }
    path.build().ok()
}

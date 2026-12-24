//! Home-only animation. Cache the dashboard independently of the snow clock.
use super::{YeduApp, dashboard};
use crate::theme::hex_a;
use gpui::{
    AnyElement, AnyView, Bounds, Context, Div, Entity, PathBuilder, Pixels, StyleRefinement, Task,
    WeakEntity, Window, canvas, div, fill, point, prelude::*, px, size,
};
use hanstat_reading_core::seasonal::{self, Effects};
use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

impl YeduApp {
    pub fn seasonal_effects(&self) -> Effects {
        Effects::on(
            self.local_date.month() as u8,
            self.local_date.day() as u8,
            self.store.settings.seasonal_effects,
        )
    }
}

pub struct Snow {
    dashboard: Entity<Dashboard>,
    clock: Entity<Clock>,
    cards: Rc<[Cell<Option<Bounds<Pixels>>>; 4]>,
    timer: Option<Task<()>>,
}

struct Clock(Instant);
struct Dashboard(WeakEntity<YeduApp>);

impl Render for Dashboard {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.0
            .update(cx, |app, cx| {
                let cards = app.home_snow.as_ref().unwrap().cards.clone();
                for card in cards.iter() {
                    card.set(None);
                }
                let dark = app.theme().dark;
                let caps = canvas(
                    |_, _, _| (),
                    move |viewport, _, window, _| {
                        // Keep all caps above the cards' blurred shadows even when
                        // the moving flakes change GPUI's primitive batching.
                        window.paint_layer(viewport, |window| {
                            for (i, card) in cards.iter().enumerate() {
                                if let Some(bounds) = card.get()
                                    && bounds.top() >= viewport.top()
                                    && bounds.top() < viewport.bottom() + px(8.0)
                                {
                                    paint_cap(window, bounds, i as u8, dark);
                                }
                            }
                        });
                    },
                )
                .absolute()
                .inset_0();
                // Cache the snow with the cards. Only the falling flakes need the clock.
                div()
                    .relative()
                    .size_full()
                    .child(dashboard(app, window, cx))
                    .child(caps)
            })
            .unwrap()
    }
}

impl Snow {
    fn new(window: &mut Window, cx: &mut Context<YeduApp>) -> Self {
        let parent = cx.entity();
        let dashboard = cx.new(|cx| {
            cx.observe(&parent, |_, _, cx| cx.notify()).detach();
            Dashboard(parent.downgrade())
        });
        let clock = cx.new(|cx| {
            cx.observe_window_activation(window, |_, _, cx| cx.notify())
                .detach();
            Clock(Instant::now())
        });
        Self {
            dashboard,
            clock,
            cards: Default::default(),
            timer: None,
        }
    }

    fn animate(&mut self, running: bool, cx: &mut Context<YeduApp>) {
        if !running {
            self.timer = None;
        } else if self.timer.is_none() {
            self.timer = Some(self.clock.update(cx, |_, cx| {
                cx.spawn(async move |clock, cx| {
                    loop {
                        cx.background_executor()
                            .timer(Duration::from_millis(33))
                            .await;
                        if clock.update(cx, |_, cx| cx.notify()).is_err() {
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
    if !app.seasonal_effects().snow {
        return dashboard(app, window, cx).into_any_element();
    }
    let th = app.theme();
    let snow = app.home_snow.get_or_insert_with(|| Snow::new(window, cx));
    let reduced = app.reduce_motion;
    snow.animate(
        !reduced && window.is_window_active() && app.active_modal.is_none(),
        cx,
    );
    let elapsed = snow.clock.read(cx).0.elapsed().as_secs_f32();
    let cards = snow.cards.clone();
    let dark = th.dark;
    div()
        .relative()
        .flex_1()
        .size_full()
        .overflow_hidden()
        .bg(th.mantle)
        .when(!reduced, |layer| {
            layer.child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, _| {
                        let w = f32::from(bounds.size.width);
                        let h = f32::from(bounds.size.height);
                        let color = if dark { 0xeff8ff } else { 0x94afd2 };
                        window.paint_layer(bounds, |window| {
                            for [x, y, r, mut a] in seasonal::flakes(w, h, elapsed) {
                                // Fade before the ridge so even its anti-aliased
                                // edge never blends against a passing flake.
                                let center = bounds.origin + point(px(x), px(y));
                                for card in cards.iter().filter_map(Cell::get) {
                                    if center.x >= card.left()
                                        && center.x <= card.right()
                                        && center.y <= card.top() + px(4.0)
                                    {
                                        let gap = f32::from(card.top() - center.y) - r;
                                        a *= ((gap - 9.0) / 5.0).clamp(0.0, 1.0);
                                    }
                                }
                                if a == 0.0 {
                                    continue;
                                }
                                let origin = bounds.origin + point(px(x - r), px(y - r));
                                let rect = Bounds::new(origin, size(px(2.0 * r), px(2.0 * r)));
                                window.paint_quad(fill(rect, hex_a(color, a)).corner_radii(px(r)));
                            }
                        });
                    },
                )
                .absolute()
                .inset_0(),
            )
        })
        .child(AnyView::from(snow.dashboard.clone()).cached(StyleRefinement::default().size_full()))
        .into_any_element()
}

/// Measure after wrapping and scrolling. A sibling canvas paints outside the
/// cards' overflow clips, without adding layout space or mouse targets.
pub(super) fn track(app: &YeduApp, card: Div, index: usize) -> Div {
    let Some(snow) = &app.home_snow else {
        return card;
    };
    let cards = snow.cards.clone();
    card.child(
        canvas(
            move |bounds, _, _| cards[index].set(Some(bounds)),
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0(),
    )
}

fn paint_cap(window: &mut Window, bounds: Bounds<Pixels>, index: u8, dark: bool) {
    let left = bounds.left() + px(9.0);
    let top = bounds.top() - px(1.0);
    let width = f32::from(bounds.size.width) - 18.0;
    let profile = seasonal::ridge(width, index);
    let dx = width / (profile.len() - 1) as f32;
    let mut path = PathBuilder::fill();
    path.move_to(point(left, top));
    for (i, height) in profile.into_iter().enumerate().skip(1) {
        path.line_to(point(left + px(i as f32 * dx), top - px(height)));
    }
    path.close();
    if let Ok(path) = path.build() {
        window.paint_path(path, hex_a(if dark { 0xdceafb } else { 0xadcae7 }, 0.96));
    }
}

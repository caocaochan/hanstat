//! `hanstat --cards <folder> [note type] [places]`, in builds for
//! testing only: cards of a store side by side, to look at. The folder holds
//! `review.db` and `media`. With `HANSTAT_CARDS_TIMES` it only measures.

use super::art::Art;
use super::card::{CardLookParts, CardView, Look};
use crate::fonts::active_reader_font_for_script;
use gpui::{
    App, Application, Bounds, Context, Entity, FontWeight, Window, WindowBounds, WindowOptions,
    div, prelude::*, px, size,
};
use hanstat_review::Store;
use hanstat_review::card::{self as cards, Drawn, Place};
use hanstat_review::store::{Card, Kind, Note};
use std::path::Path;
use std::sync::Arc;

struct Gallery {
    views: Vec<Entity<CardView>>,
    times: Option<Times>,
}

struct Times {
    cards: Vec<Arc<Drawn>>,
    at: usize,
    /// Question, answer, and the frame after it with more of a long entry.
    step: usize,
    /// Milliseconds from the change to the end of painting, by step.
    took: [Vec<f64>; 3],
}

fn look(lang: Option<hanstat_reading_core::lang::Lang>, traditional: bool, light: bool) -> Look {
    use std::sync::LazyLock;
    static FONTS: LazyLock<Vec<crate::fonts::ReaderFontFamily>> =
        LazyLock::new(crate::fonts::initial_bundled_fonts);
    let lang = lang.unwrap_or(hanstat_reading_core::lang::Lang::En);
    let prefs = crate::reader_state::ReaderPrefs::default();
    let id = if light {
        "catppuccin-latte"
    } else {
        "catppuccin-mocha"
    };
    let scale = std::env::var("HANSTAT_CARDS_SCALE").ok();
    let font: gpui::SharedString =
        active_reader_font_for_script(&prefs, &FONTS, lang, traditional).into();
    Look {
        th: crate::theme::YeduTheme::for_dark(!light)
            .with_scale(scale.and_then(|s| s.parse().ok()).unwrap_or(1.0)),
        rth: *crate::theme::reader_theme_by_id(id),
        typo: CardLookParts::default_for(Some(lang), font.clone(), FontWeight::NORMAL),
        font,
        weight: FontWeight::NORMAL,
        popup: crate::dict_popup::PopupConfig::default(),
    }
}

impl Gallery {
    fn step(&mut self, took: f64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(t) = &mut self.times else { return };
        t.took[t.step].push(took);
        t.step = (t.step + 1) % 3;
        if t.step == 0 {
            t.at += 1;
        }
        let Some(card) = t.cards.get(t.at).cloned() else {
            for (what, times) in ["question", "answer", "after"].iter().zip(&mut t.took) {
                times.sort_by(f64::total_cmp);
                let at = |p: usize| times[(times.len() - 1) * p / 100];
                println!(
                    "{what}: {} cards, median {:.1} ms, p95 {:.1}, most {:.1}",
                    times.len(),
                    at(50),
                    at(95),
                    at(100)
                );
            }
            cx.quit();
            return;
        };
        let step = t.step;
        cx.on_next_frame(window, move |g, _, cx| {
            g.views[0].update(cx, |v, cx| match step {
                0 => v.show(card, cx),
                1 => v.answer(cx),
                _ => {}
            });
            cx.notify();
        });
    }
}

impl Render for Gallery {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let from = std::time::Instant::now();
        let this = cx.entity();
        let light = std::env::var_os("HANSTAT_CARDS_LIGHT").is_some();
        let th = look(None, false, light).th;
        div()
            .size_full()
            .bg(th.crust)
            .flex()
            .flex_col()
            .flex_wrap()
            .content_start()
            .gap(px(18.0))
            .p(px(14.0))
            .children(self.views.iter().cloned())
            .when(self.times.is_some(), |d| {
                d.child(
                    gpui::canvas(
                        |_, _, _| (),
                        move |_, _, window, cx| {
                            let took = from.elapsed().as_secs_f64() * 1e3;
                            let this = this.clone();
                            window.defer(cx, move |window, cx| {
                                this.update(cx, |g, cx| g.step(took, window, cx));
                            });
                        },
                    )
                    .size(px(1.0)),
                )
            })
    }
}

fn load(
    folder: &Path,
    kind: Option<&str>,
    places: &[usize],
) -> hanstat_review::Result<Vec<Arc<Drawn>>> {
    let store = Store::open(&folder.join("review.db"))?;
    let kinds: std::collections::HashMap<i64, Kind> =
        Kind::all(&store)?.into_iter().map(|k| (k.id, k)).collect();
    let mut q = store.prepare("SELECT id FROM cards ORDER BY id")?;
    let ids: Vec<i64> = q.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?;
    let (mut out, mut n) = (vec![], 0);
    for id in ids {
        let Some(card) = Card::read(&store, id)? else {
            continue;
        };
        let Some(note) = Note::read(&store, card.note)? else {
            continue;
        };
        let of = &kinds[&note.kind];
        if kind.is_some_and(|k| k != of.name) {
            continue;
        }
        if places.is_empty() || places.contains(&n) {
            let place = Place::default();
            let drawn = cards::draw(&store, &folder.join("media"), of, &note, card.ord, &place)?;
            out.push(Arc::new(drawn));
        }
        n += 1;
    }
    Ok(out)
}

/// The arguments after `--cards`: a folder, a note type and the places of
/// its cards, such as `3,14`.
pub fn run(args: &[String]) -> std::process::ExitCode {
    let Some(folder) = args.first() else {
        return std::process::ExitCode::FAILURE;
    };
    let kind = args.get(1).filter(|k| !k.is_empty());
    let places = args.get(2).map_or("", String::as_str);
    let places: Vec<usize> = places.split(',').filter_map(|p| p.parse().ok()).collect();
    let cards = match load(Path::new(folder), kind.map(String::as_str), &places) {
        Ok(cards) => cards,
        Err(e) => {
            eprintln!("{e}");
            return std::process::ExitCode::FAILURE;
        }
    };
    let measure = std::env::var_os("HANSTAT_CARDS_TIMES").is_some();
    let light = std::env::var_os("HANSTAT_CARDS_LIGHT").is_some();
    let width: f32 = std::env::var("HANSTAT_CARDS_WIDTH")
        .ok()
        .and_then(|w| w.parse().ok())
        .unwrap_or(super::card::WIDEST);
    println!("{} cards", cards.len());
    Application::new()
        .with_assets(crate::icons::ReedAssets)
        .run(move |cx: &mut App| {
            crate::icons::register_ui_fonts(cx);
            crate::icons::register_literary_font(cx);
            let bounds = Bounds::centered(None, size(px(1720.0), px(1180.0)), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..Default::default()
            };
            let made = cx.open_window(options, |window, cx| {
                window.set_window_title("cards");
                let art = cx.new(|_| Art::default());
                cx.new(|cx| {
                    let mut views = vec![];
                    let shown = if measure { &cards[..1] } else { &cards[..] };
                    for card in shown {
                        for answered in [false, true] {
                            if measure && answered {
                                continue;
                            }
                            let look = look(card.lang, card.traditional, light);
                            let art = art.clone();
                            views.push(cx.new(|cx| {
                                let mut v = CardView::new(look, art, cx);
                                v.show(card.clone(), cx);
                                if let Some(right) = card.expects.as_ref().filter(|_| answered) {
                                    let typed = right.chars().skip(1).collect::<String>() + "x";
                                    v.input().clone().update(cx, |i, _| i.set_value(typed));
                                }
                                if answered {
                                    v.answer(cx);
                                }
                                v.set_width(width, cx);
                                v
                            }));
                        }
                    }
                    Gallery {
                        views,
                        times: measure.then_some(Times {
                            cards,
                            at: 0,
                            step: 0,
                            took: Default::default(),
                        }),
                    }
                })
            });
            if let Err(e) = made {
                eprintln!("{e}");
                cx.quit();
            }
            cx.on_window_closed(|cx| cx.quit()).detach();
        });
    std::process::ExitCode::SUCCESS
}

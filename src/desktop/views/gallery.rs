//! Live `--ui-gallery` Design System Showcase: inspect every Catppuccin Mocha
//! & Latte token, button variant, spring/toggle/segmented control, paperback
//! book cover, difficulty badge, and GPU-painted chart side-by-side.

use crate::app::YeduApp;
use crate::charts::{
    BarItem, HeatmapDay, ScatterDot, activity_heatmap, bar_chart, coverage_curve, progress_ring,
    scatter_plot,
};
use crate::components::{
    ButtonVariant, book_cover, button, card, difficulty_pill, keycap, kicker, pill_badge,
    progress_bar, segmented_item, segmented_track, toggle_switch,
};
use crate::icons::Icon;
use crate::theme::with_alpha;
use gpui::{Context, Div, FontWeight, SharedString, Stateful, div, prelude::*, px};
use hanstat::anki::Difficulty;

pub fn render_gallery(app: &mut YeduApp, cx: &mut Context<YeduApp>) -> Stateful<Div> {
    let th = app.theme();

    let swatch = |name: &'static str, c: gpui::Hsla| {
        div()
            .w(px(92.0))
            .flex()
            .flex_col()
            .gap(px(5.0))
            .child(
                div()
                    .w_full()
                    .h(px(40.0))
                    .rounded(px(8.0))
                    .bg(c)
                    .border_1()
                    .border_color(th.hairline),
            )
            .child(
                div()
                    .text_size(gpui::rems(11.0 / 16.0))
                    .text_color(th.subtext1)
                    .child(name),
            )
    };

    let sample_bars = vec![
        BarItem {
            label: SharedString::from("Mon"),
            value: 24.0,
            color: th.blue,
            tooltip_title: None,
            tooltip_detail: None,
            book_id: None,
            drill_day: None,
        },
        BarItem {
            label: SharedString::from("Tue"),
            value: 42.0,
            color: th.blue,
            tooltip_title: None,
            tooltip_detail: None,
            book_id: None,
            drill_day: None,
        },
        BarItem {
            label: SharedString::from("Wed"),
            value: 18.0,
            color: th.blue,
            tooltip_title: None,
            tooltip_detail: None,
            book_id: None,
            drill_day: None,
        },
        BarItem {
            label: SharedString::from("Thu"),
            value: 55.0,
            color: th.mauve,
            tooltip_title: None,
            tooltip_detail: None,
            book_id: None,
            drill_day: None,
        },
        BarItem {
            label: SharedString::from("Fri"),
            value: 36.0,
            color: th.blue,
            tooltip_title: None,
            tooltip_detail: None,
            book_id: None,
            drill_day: None,
        },
        BarItem {
            label: SharedString::from("Sat"),
            value: 68.0,
            color: th.mauve,
            tooltip_title: None,
            tooltip_detail: None,
            book_id: None,
            drill_day: None,
        },
        BarItem {
            label: SharedString::from("Sun"),
            value: 49.0,
            color: th.teal,
            tooltip_title: None,
            tooltip_detail: None,
            book_id: None,
            drill_day: None,
        },
    ];

    let sample_curve: Vec<(f32, f32)> = (0..=20)
        .map(|i| {
            let x = i as f32 / 20.0;
            (x, 1.0 - (-4.5 * x).exp())
        })
        .collect();

    let sample_dots = vec![
        ScatterDot {
            x: 0.12,
            y_pct: 98.4,
            color: th.green,
            label: String::new(),
            detail: String::new(),
            book_id: None,
        },
        ScatterDot {
            x: 0.25,
            y_pct: 96.1,
            color: th.teal,
            label: String::new(),
            detail: String::new(),
            book_id: None,
        },
        ScatterDot {
            x: 0.42,
            y_pct: 92.8,
            color: th.blue,
            label: String::new(),
            detail: String::new(),
            book_id: None,
        },
        ScatterDot {
            x: 0.58,
            y_pct: 87.3,
            color: th.peach,
            label: String::new(),
            detail: String::new(),
            book_id: None,
        },
        ScatterDot {
            x: 0.74,
            y_pct: 95.6,
            color: th.teal,
            label: String::new(),
            detail: String::new(),
            book_id: None,
        },
        ScatterDot {
            x: 0.88,
            y_pct: 78.2,
            color: th.red,
            label: String::new(),
            detail: String::new(),
            book_id: None,
        },
    ];

    let sample_heat: Vec<HeatmapDay> = (0..112)
        .map(|i| HeatmapDay {
            level: ((i * 7 + 3) % 5) as u8,
            is_today: i == 111,
            day_num: 0,
            date_label: String::new(),
            secs: 0.0,
            chars: 0,
            goal_met: false,
            books: Vec::new(),
        })
        .collect();

    div()
        .id("gallery-scroll")
        .flex_1()
        .size_full()
        .overflow_y_scroll()
        .bg(th.mantle)
        .px(px(32.0))
        .py(px(28.0))
        .child(
            div()
                .w_full()
                .max_w(px(1120.0))
                .mx_auto()
                .flex()
                .flex_col()
                .gap(px(24.0))
                .child(
                    div()
                        .flex()
                        .items_end()
                        .justify_between()
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(4.0))
                                .child(kicker("DESIGN SYSTEM · GPUI FROM SCRATCH", th.mauve_ink))
                                .child(
                                    div()
                                        .text_size(gpui::rems(26.0 / 16.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(th.text)
                                        .child("夜读 UI Gallery"),
                                ),
                        )
                        .child(
                            button(
                                "gal-flip-theme",
                                if app.dark_mode {
                                    "Preview Catppuccin Latte"
                                } else {
                                    "Preview Catppuccin Mocha"
                                },
                                Some(if app.dark_mode { Icon::Sun } else { Icon::Moon }),
                                ButtonVariant::Primary,
                                false,
                                &th,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.set_dark_mode(!this.dark_mode, cx);
                            })),
                        ),
                )
                // Palette swatches
                .child(
                    card(&th)
                        .p(px(20.0))
                        .flex()
                        .flex_col()
                        .gap(px(14.0))
                        .child(kicker(
                            if app.dark_mode {
                                "CATPPUCCIN MOCHA TOKENS"
                            } else {
                                "CATPPUCCIN LATTE TOKENS"
                            },
                            th.subtext1,
                        ))
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap(px(10.0))
                                .child(swatch("Crust", th.crust))
                                .child(swatch("Mantle", th.mantle))
                                .child(swatch("Base", th.base))
                                .child(swatch("Surface 0", th.surface0))
                                .child(swatch("Surface 1", th.surface1))
                                .child(swatch("Mauve", th.mauve))
                                .child(swatch("Blue", th.blue))
                                .child(swatch("Teal", th.teal))
                                .child(swatch("Green", th.green))
                                .child(swatch("Peach", th.peach))
                                .child(swatch("Yellow", th.yellow))
                                .child(swatch("Red", th.red)),
                        ),
                )
                // Buttons, toggles, segmented controls, pills
                .child(
                    card(&th)
                        .p(px(20.0))
                        .flex()
                        .flex_col()
                        .gap(px(18.0))
                        .child(kicker("BUTTONS, CONTROLS & BADGES", th.subtext1))
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap(px(10.0))
                                .child(button(
                                    "g-p",
                                    "Continue reading",
                                    Some(Icon::Play),
                                    ButtonVariant::Primary,
                                    false,
                                    &th,
                                ))
                                .child(button(
                                    "g-s",
                                    "Overview",
                                    Some(Icon::BookBookmark),
                                    ButtonVariant::Secondary,
                                    false,
                                    &th,
                                ))
                                .child(button(
                                    "g-g",
                                    "Ghost action",
                                    Some(Icon::Gear),
                                    ButtonVariant::Ghost,
                                    false,
                                    &th,
                                ))
                                .child(button(
                                    "g-d",
                                    "Delete",
                                    Some(Icon::Trash),
                                    ButtonVariant::Danger,
                                    false,
                                    &th,
                                ))
                                .child(button(
                                    "g-ds",
                                    "Confirm delete?",
                                    Some(Icon::Warning),
                                    ButtonVariant::DangerSolid,
                                    false,
                                    &th,
                                ))
                                .child(button(
                                    "g-dis",
                                    "Disabled",
                                    None,
                                    ButtonVariant::Primary,
                                    true,
                                    &th,
                                )),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap(px(14.0))
                                .child(
                                    segmented_track(&th)
                                        .child(
                                            segmented_item(
                                                "g-seg-0",
                                                "Chinese",
                                                app.gallery_seg == 0,
                                                &th,
                                            )
                                            .on_click(
                                                cx.listener(|this, _, _, cx| {
                                                    this.gallery_seg = 0;
                                                    cx.notify();
                                                }),
                                            ),
                                        )
                                        .child(
                                            segmented_item(
                                                "g-seg-1",
                                                "Korean",
                                                app.gallery_seg == 1,
                                                &th,
                                            )
                                            .on_click(
                                                cx.listener(|this, _, _, cx| {
                                                    this.gallery_seg = 1;
                                                    cx.notify();
                                                }),
                                            ),
                                        ),
                                )
                                .child(toggle_switch("g-tog", app.gallery_toggle, &th).on_click(
                                    cx.listener(|this, _, _, cx| {
                                        this.gallery_toggle = !this.gallery_toggle;
                                        cx.notify();
                                    }),
                                ))
                                .child(difficulty_pill(Difficulty::Easy, &th))
                                .child(difficulty_pill(Difficulty::Moderate, &th))
                                .child(difficulty_pill(Difficulty::Challenging, &th))
                                .child(difficulty_pill(Difficulty::Hard, &th))
                                .child(difficulty_pill(Difficulty::VeryHard, &th))
                                .child(pill_badge("简体", th.blue, th.blue_ink, th.dark))
                                .child(keycap("Ctrl+F", &th)),
                        )
                        .child(div().w(px(360.0)).child(progress_bar(
                            0.68,
                            6.0,
                            th.mauve,
                            th.lavender,
                            &th,
                        ))),
                )
                // Tactile paperback covers + Progress Ring + Heatmap
                .child(
                    div()
                        .flex()
                        .gap(px(18.0))
                        .child(
                            card(&th)
                                .flex_1()
                                .p(px(20.0))
                                .flex()
                                .flex_col()
                                .gap(px(14.0))
                                .child(kicker("PAPERBACK BOOK COVERS", th.subtext1))
                                .child(
                                    div()
                                        .flex()
                                        .gap(px(18.0))
                                        .child(book_cover(
                                            "荒潮", None, th.mauve, 112.0, 159.0, false, &th,
                                        ))
                                        .child(book_cover(
                                            "活着", None, th.teal, 112.0, 159.0, true, &th,
                                        ))
                                        .child(book_cover(
                                            "三体", None, th.blue, 112.0, 159.0, false, &th,
                                        ))
                                        .child(book_cover(
                                            "소년이 온다",
                                            None,
                                            th.peach,
                                            112.0,
                                            159.0,
                                            false,
                                            &th,
                                        )),
                                ),
                        )
                        .child(
                            card(&th)
                                .w(px(320.0))
                                .p(px(20.0))
                                .flex()
                                .flex_col()
                                .items_center()
                                .justify_center()
                                .gap(px(14.0))
                                .child(kicker("GPU PROGRESS RING", th.subtext1))
                                .child(progress_ring(
                                    0.72,
                                    112.0,
                                    10.0,
                                    th.mauve,
                                    with_alpha(th.surface0, 0.9),
                                    div()
                                        .flex()
                                        .flex_col()
                                        .items_center()
                                        .child(
                                            div()
                                                .text_size(gpui::rems(22.0 / 16.0))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(th.text)
                                                .child("22"),
                                        )
                                        .child(
                                            div()
                                                .text_size(gpui::rems(11.0 / 16.0))
                                                .text_color(th.muted)
                                                .child("min"),
                                        ),
                                )),
                        ),
                )
                // Custom GPU Charts
                .child(
                    div()
                        .flex()
                        .gap(px(18.0))
                        .child(
                            card(&th)
                                .flex_1()
                                .p(px(20.0))
                                .flex()
                                .flex_col()
                                .gap(px(10.0))
                                .child(kicker("COLUMN CHART", th.subtext1))
                                .child(bar_chart(&sample_bars, 180.0, &th)),
                        )
                        .child(
                            card(&th)
                                .flex_1()
                                .p(px(20.0))
                                .flex()
                                .flex_col()
                                .gap(px(10.0))
                                .child(kicker("COVERAGE CURVE", th.subtext1))
                                .child(coverage_curve(sample_curve, 180.0, th.mauve, &th)),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .gap(px(18.0))
                        .child(
                            card(&th)
                                .flex_1()
                                .p(px(20.0))
                                .flex()
                                .flex_col()
                                .gap(px(10.0))
                                .child(kicker("DIFFICULTY SCATTER PLOT", th.subtext1))
                                .child(scatter_plot(sample_dots, 180.0, &th)),
                        )
                        .child(
                            card(&th)
                                .flex_1()
                                .p(px(20.0))
                                .flex()
                                .flex_col()
                                .gap(px(10.0))
                                .child(kicker("ACTIVITY HEATMAP", th.subtext1))
                                .child(activity_heatmap(&sample_heat, 12.0, 3.5, &th)),
                        ),
                ),
        )
}

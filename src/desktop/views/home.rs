//! Editorial Home Dashboard: Greeting + Continue Reading Hero (with ambient
//! cover aura) + Today Ring Card + Recently Read Shelf + Activity & Totals.

use crate::app::{HomeCoverMenu, LibraryStatsSub, LibraryTab, Route, VocabPage, YeduApp};
use crate::charts::{activity_heatmap_interactive, progress_ring};
use crate::components::{
    ButtonVariant, book_cover, button, card, difficulty_pill, dropzone_card, kicker, progress_bar,
    rich_tip, tip,
};
use crate::icons::{Icon, icon};
use crate::motion;
use crate::store::{BookRow, book_fallback_accent, fmt_duration, fmt_int, greeting_and_date};
use crate::theme::{YeduTheme, with_alpha};
use gpui::{
    AnimationExt, Context, CursorStyle, Div, FontWeight, SharedString, Stateful, div,
    linear_color_stop, linear_gradient, prelude::*, px,
};

pub fn render_home(app: &mut YeduApp, cx: &mut Context<YeduApp>) -> Stateful<Div> {
    let th = app.theme();
    let reduce = app.reduce_motion;
    let (greeting, date_str) = greeting_and_date();
    let total_books = app.store.books.len();

    let mut page = div()
        .id("home-scroll")
        .flex_1()
        .size_full()
        .overflow_y_scroll()
        .bg(th.mantle)
        .px(px(32.0))
        .py(px(28.0));

    let mut col = div()
        .w_full()
        .max_w(th.sz(1120.0))
        .mx_auto()
        .flex()
        .flex_col()
        .gap(px(32.0));

    // 1. Header row: Greeting + Date on left, Library link on right
    let header = div()
        .flex()
        .flex_wrap()
        .items_end()
        .justify_between()
        .gap(px(16.0))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(
                    div()
                        .text_size(gpui::rems(28.0 / 16.0))
                        .line_height(th.sz(34.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(th.text)
                        .child(greeting),
                )
                .child(
                    div()
                        .text_size(gpui::rems(13.5 / 16.0))
                        .text_color(th.muted)
                        .child(date_str),
                ),
        )
        .child(
            div()
                .id("home-go-library")
                .flex()
                .items_center()
                .gap(px(6.0))
                .px(px(12.0))
                .py(px(6.0))
                .rounded(px(8.0))
                .cursor(CursorStyle::PointingHand)
                .text_size(gpui::rems(13.0 / 16.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(th.subtext1)
                .hover(move |s| s.bg(th.hover_fill).text_color(th.text))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.navigate(Route::Library, cx);
                }))
                .child(icon(Icon::Books, 14.5, false, th.mauve_ink))
                .child(format!(
                    "{total_books} {} in your Library",
                    if total_books == 1 { "book" } else { "books" }
                ))
                .child(icon(Icon::CaretRight, 12.0, false, th.muted)),
        );

    col = col.child(header);

    // 2. Empty-Library Welcome vs Hero + Today Split
    if app.store.books.is_empty() {
        col = col.child(render_empty_welcome(app, &th, cx));
    } else {
        let hero = app.store.hero_book().cloned();
        let hero_row = div()
            .flex()
            .flex_wrap()
            .gap(px(20.0))
            .when_some(hero, |row, b| {
                row.child(render_hero_card(app, &b, &th, reduce, cx))
            })
            .child(render_today_card(app, &th, reduce, cx));
        col = col.child(hero_row);

        // 3. Recently Read Shelf
        let recent: Vec<BookRow> = app.store.recent_books().into_iter().cloned().collect();
        if !recent.is_empty() {
            col = col.child(render_recent_shelf(app, &recent, &th, cx));
        }

        // 4. Activity Heatmap & Lifetime Totals
        col = col.child(render_activity_and_totals(app, &th, cx));
    }

    page = page.child(col);
    page
}

fn render_hero_card(
    app: &YeduApp,
    book: &BookRow,
    th: &YeduTheme,
    reduce: bool,
    cx: &mut Context<YeduApp>,
) -> impl IntoElement {
    let cover_asset = app.store.cover_for(&book.id);
    let cover_img = cover_asset.map(|c| c.image.clone());
    let fallback_accent = book_fallback_accent(&book.id, th);
    let aura_color = cover_asset.map(|c| c.aura).unwrap_or(fallback_accent);
    let aura_alpha = if th.dark { 0.14 } else { 0.10 };

    let completed = book.is_completed();
    let pct_str = if book.progress <= 0.0 {
        "Not started".to_owned()
    } else if book.progress < 0.01 {
        "<1% read".to_owned()
    } else {
        format!("{:.0}% read", book.progress * 100.0)
    };
    let time_left = if completed {
        "Finished".to_owned()
    } else {
        format!("about {} left", fmt_duration(book.est_minutes_left * 60.0))
    };
    let cta_label = if completed {
        "Read again"
    } else if book.progress > 0.0 {
        "Continue reading"
    } else {
        "Start reading"
    };

    let book_id_read = book.id.clone();
    let book_id_overview = book.id.clone();
    #[cfg(feature = "lastingtales")]
    let book_id_lt = book.id.clone();
    let book_id_hide = book.id.clone();
    let book_id_mark = book.id.clone();
    let is_marked = book.marked_read;

    card(th)
        .flex_1()
        .min_w(th.sz(440.0))
        .p(px(24.0))
        // Subtle ambient cover aura wash in upper-left of the Hero card
        .child(
            div()
                .absolute()
                .inset_0()
                .bg(linear_gradient(
                    125.0,
                    linear_color_stop(with_alpha(aura_color, aura_alpha), 0.0),
                    linear_color_stop(with_alpha(th.card_bg, 0.0), 0.58),
                )),
        )
        .child(
            div()
                .relative()
                .flex()
                .items_center()
                .gap(px(24.0))
                .child(render_cover_with_menu(
                    app,
                    book,
                    cover_img,
                    fallback_accent,
                    162.0,
                    230.0,
                    28.0,
                    8.0,
                    false,
                    "hero",
                    th,
                    cx,
                ))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(12.0))
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap(px(10.0))
                                .child(kicker(
                                    if completed {
                                        "RECENTLY FINISHED"
                                    } else {
                                        "CONTINUE READING"
                                    },
                                    th.mauve_ink,
                                ))
                                .when_some(book.difficulty, |d, diff| {
                                    let band = match diff {
                                        hanstat::anki::Difficulty::Easy => "Easy (98%+ known) — smooth effortless reading",
                                        hanstat::anki::Difficulty::Moderate => "Moderate (95–98% known) — ideal extensive reading comfort zone",
                                        hanstat::anki::Difficulty::Challenging => "Challenging (90–95% known) — frequent lookups but readable",
                                        hanstat::anki::Difficulty::Hard => "Hard (80–90% known) — intensive reading / pre-study recommended",
                                        hanstat::anki::Difficulty::VeryHard => "Very hard (<80% known) — heavy unknown vocabulary",
                                    };
                                    d.child(
                                        div()
                                            .id("hero-diff-tip")
                                            .tooltip(tip(band, th.dark))
                                            .child(difficulty_pill(diff, th)),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .when_some(
                                    (!book.korean)
                                        .then(|| app.chinese_ui_font_family())
                                        .flatten(),
                                    |d, f| d.font_family(f),
                                )
                                .text_size(gpui::rems(22.0 / 16.0))
                                .line_height(th.sz(28.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(th.text)
                                .child(book.title.clone()),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap(px(8.0))
                                .text_size(gpui::rems(13.0 / 16.0))
                                .text_color(th.subtext1)
                                .child(format!(
                                    "{} {}",
                                    fmt_int(book.han_total),
                                    if book.korean { "syllables" } else { "characters" }
                                ))
                                .child("·")
                                .child(pct_str)
                                .child("·")
                                .child(time_left)
                                .when_some(book.known_pct, |d, k| {
                                    d.child("·").child(format!("{k:.1}% known"))
                                }),
                        )
                        .child(
                            div()
                                .w_full()
                                .max_w(px(420.0))
                                .py(px(4.0))
                                .child(progress_bar(
                                    if book.progress > 0.0 {
                                        book.progress.max(0.02)
                                    } else {
                                        0.0
                                    },
                                    6.0,
                                    th.mauve,
                                    th.lavender,
                                    th,
                                )),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap(px(10.0))
                                .pt(px(4.0))
                                .child(
                                    button(
                                        "hero-continue-btn",
                                        cta_label,
                                        Some(Icon::Play),
                                        ButtonVariant::Primary,
                                        false,
                                        th,
                                    )
                                    .tooltip(tip("Open this book at your saved reading position", th.dark))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.open_book_in_reader(&book_id_read, cx);
                                    })),
                                )
                                .child(
                                    button(
                                        "hero-overview-btn",
                                        "Overview",
                                        Some(Icon::BookBookmark),
                                        ButtonVariant::Secondary,
                                        false,
                                        th,
                                    )
                                    .tooltip(tip("Inspect vocabulary coverage, word frequency list & character breakdown", th.dark))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.open_book_in_analysis(&book_id_overview, cx);
                                    })),
                                )
                                .when(cfg!(feature = "lastingtales"), |d| {
                                    #[cfg(feature = "lastingtales")]
                                    {
                                        let summary = app.lt_book_summary(&book_id_lt);
                                        let active = app.lt_book_has_active_journey(&book_id_lt);
                                        d.child(
                                            crate::lastingtales::lt_action_button(
                                                "hero-lastingtales-btn",
                                                summary,
                                                active,
                                                th,
                                            )
                                            .tooltip(tip(
                                                "Link to LastingTales, post progress, or finish journey",
                                                th.dark,
                                            ))
                                            .on_click(cx.listener(
                                                move |this, _, _, cx| {
                                                    if let Some(entry) =
                                                        this.store.history.find(&book_id_lt).cloned()
                                                    {
                                                        this.lt_open_book(
                                                            &entry.id,
                                                            &entry.path,
                                                            None,
                                                            cx,
                                                        );
                                                    }
                                                },
                                            )),
                                        )
                                    }
                                    #[cfg(not(feature = "lastingtales"))]
                                    {
                                        d
                                    }
                                })
                                .child(
                                    button(
                                        "hero-mark-read",
                                        if is_marked { "Read ✓" } else { "Mark read" },
                                        None,
                                        ButtonVariant::Ghost,
                                        false,
                                        th,
                                    )
                                    .tooltip(tip(
                                        if is_marked {
                                            "Unmark as read — removes words learned from this book"
                                        } else {
                                            "Mark as read — adds this book's frequent words to your known vocabulary"
                                        },
                                        th.dark,
                                    ))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if let Some((t, st)) = this.store.toggle_book_read(&book_id_mark) {
                                            this.trigger_library_recompute(cx);
                                            this.push_toast(
                                                if st {
                                                    format!("Marked “{t}” read")
                                                } else {
                                                    format!("Unmarked “{t}”")
                                                },
                                                cx,
                                            );
                                        }
                                    })),
                                )
                                .child(
                                    button(
                                        "hero-hide-recent",
                                        "Hide",
                                        None,
                                        ButtonVariant::Ghost,
                                        false,
                                        th,
                                    )
                                    .tooltip(tip("Hide from Home Continue Reading (book stays in your Library)", th.dark))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.hide_book_from_recent(&book_id_hide, cx);
                                    })),
                                ),
                        ),
                ),
        )
        .with_animation(
            ("hero-enter", app.route_epoch),
            motion::editorial(reduce),
            move |el, t| {
                let dy = if reduce { 0.0 } else { (1.0 - t) * 10.0 };
                el.opacity(t).mt(px(dy))
            },
        )
}

fn render_today_card(
    app: &YeduApp,
    th: &YeduTheme,
    reduce: bool,
    cx: &mut Context<YeduApp>,
) -> impl IntoElement {
    let today = app
        .store
        .summary
        .days
        .get(&app.store.summary.today)
        .copied()
        .unwrap_or_default();
    let goal_today = app.store.summary.goal_day(&today);
    let mins = (goal_today.read_secs / 60.0).round() as u32;
    let goal = app.store.summary.goal;
    let target_mins = goal.map(|g| g.minutes).unwrap_or(0);
    let target_chars = goal.map(|g| g.chars).unwrap_or(0);
    let mins_frac = if target_mins > 0 {
        (goal_today.read_secs as f32 / (target_mins as f32 * 60.0)).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let chars_frac = if target_chars > 0 {
        (goal_today.read_chars as f32 / target_chars as f32).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let ring_frac = if target_mins > 0 && target_chars > 0 {
        mins_frac.min(chars_frac)
    } else if target_mins > 0 {
        mins_frac
    } else if target_chars > 0 {
        chars_frac
    } else if goal_today.read_secs > 0.0 {
        (goal_today.read_secs as f32 / (30.0 * 60.0)).clamp(0.08, 1.0)
    } else {
        0.0
    };
    let has_goal = target_mins > 0 || target_chars > 0;
    let goal_met = has_goal && ring_frac >= 1.0;
    let ring_color = if goal_met { th.green } else { th.mauve };
    let track_color = with_alpha(th.surface0, if th.dark { 0.90 } else { 0.85 });
    let (streak, best) = app.store.summary.read_streak;
    let goal_text = match (target_mins, target_chars) {
        (m, c) if m > 0 && c > 0 => format!("{m}m & {} ch goal", fmt_int(c)),
        (m, 0) if m > 0 => format!("{:.0}% of {m} min goal", mins_frac * 100.0),
        (0, c) if c > 0 => format!("{:.0}% of {} ch goal", chars_frac * 100.0, fmt_int(c)),
        _ => "No daily goal set".to_owned(),
    };

    card(th)
        .w(th.sz(296.0))
        .flex_none()
        .p(px(22.0))
        .flex()
        .flex_col()
        .justify_between()
        .gap(px(18.0))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(kicker("TODAY", th.subtext1))
                .when(goal_met, |d| {
                    d.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .text_size(gpui::rems(11.5 / 16.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(th.green_ink)
                            .child(icon(Icon::CheckCircle, 13.0, true, th.green_ink))
                            .child("Goal met"),
                    )
                }),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(18.0))
                .child(
                    div()
                        .id("today-ring-click")
                        .cursor(CursorStyle::PointingHand)
                        .tooltip(rich_tip(
                            "Today's reading progress",
                            vec![
                                format!(
                                    "Read {} · {} chars",
                                    fmt_duration(today.read_secs),
                                    fmt_int(today.read_chars)
                                ),
                                if today.listen_secs >= 1.0 {
                                    format!(
                                        "Listened {} · {} chars",
                                        fmt_duration(today.listen_secs),
                                        fmt_int(today.listen_chars)
                                    )
                                } else {
                                    goal_text.clone()
                                },
                            ],
                            Some("Click to edit your daily goal".to_owned()),
                            th.dark,
                        ))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.open_goal_modal(cx);
                        }))
                        .child(progress_ring(
                            ring_frac,
                            (104.0 * th.ui_scale).round(),
                            (9.0 * th.ui_scale).round(),
                            ring_color,
                            track_color,
                            div()
                                .flex()
                                .flex_col()
                                .items_center()
                                .child(
                                    div()
                                        .text_size(gpui::rems(22.0 / 16.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(th.text)
                                        .child(format!("{mins}")),
                                )
                                .child(
                                    div()
                                        .text_size(gpui::rems(11.0 / 16.0))
                                        .text_color(th.muted)
                                        .child("min"),
                                ),
                        )),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(
                            div()
                                .text_size(gpui::rems(14.5 / 16.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(th.text)
                                .child(format!("{} chars", fmt_int(goal_today.read_chars))),
                        )
                        .child(
                            div()
                                .text_size(gpui::rems(12.0 / 16.0))
                                .text_color(th.muted)
                                .child(goal_text),
                        )
                        .child(
                            div().pt(px(2.0)).child(
                                button(
                                    "home-set-goal",
                                    if has_goal {
                                        "Edit goal…"
                                    } else {
                                        "Set a goal…"
                                    },
                                    None,
                                    ButtonVariant::Secondary,
                                    false,
                                    th,
                                )
                                .h(th.sz(28.0))
                                .px(th.sz(10.0))
                                .text_size(gpui::rems(12.0 / 16.0))
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.open_goal_modal(cx);
                                    },
                                )),
                            ),
                        ),
                ),
        )
        .child(
            div()
                .id("home-streak-pill")
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(th.sz(6.0))
                .px(th.sz(12.0))
                .py(th.sz(8.0))
                .rounded(px(9.0))
                .bg(with_alpha(th.peach, if th.dark { 0.10 } else { 0.08 }))
                .border_1()
                .border_color(with_alpha(th.peach, if th.dark { 0.24 } else { 0.22 }))
                .cursor(CursorStyle::PointingHand)
                .tooltip(rich_tip(
                    format!("{streak}-day reading streak (best: {best})"),
                    vec!["Consecutive days with timed reading activity.".to_owned()],
                    Some("Click to open full Reading Activity stats".to_owned()),
                    th.dark,
                ))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.route = Route::Library;
                    this.route_epoch += 1;
                    this.library_tab = LibraryTab::Stats;
                    this.library_stats_sub = LibraryStatsSub::Reading;
                    cx.notify();
                }))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .text_size(gpui::rems(12.5 / 16.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(th.peach_ink)
                        .child(icon(Icon::Fire, 14.5, true, th.peach))
                        .child(format!("{streak}-day streak")),
                )
                .child(
                    div()
                        .text_size(gpui::rems(12.0 / 16.0))
                        .text_color(th.muted)
                        .child(format!("best {best}")),
                ),
        )
        .with_animation(
            ("today-enter", app.route_epoch),
            motion::editorial(reduce),
            move |el, t| {
                let dy = if reduce { 0.0 } else { (1.0 - t) * 14.0 };
                el.opacity(t).mt(px(dy))
            },
        )
}

#[allow(clippy::too_many_arguments)]
fn render_cover_with_menu(
    app: &YeduApp,
    book: &BookRow,
    cover_img: Option<std::sync::Arc<gpui::RenderImage>>,
    accent: gpui::Hsla,
    w: f32,
    h: f32,
    btn_size: f32,
    inset: f32,
    show_overview_pill: bool,
    slot: &str,
    th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> gpui::Stateful<Div> {
    let menu_open = app
        .home_cover_menu
        .as_ref()
        .is_some_and(|m| m.book_id == book.id);
    let hovered = app.home_hovered_cover.as_deref() == Some(book.id.as_str());
    let show_btn = hovered || menu_open;

    let id_hover = book.id.clone();
    let id_read = book.id.clone();
    let id_dots = book.id.clone();
    let id_ov = book.id.clone();
    let slot_wrap = SharedString::from(format!("home-cov-{slot}"));
    let slot_dots = SharedString::from(format!("home-dots-{slot}"));
    let slot_ov = SharedString::from(format!("home-ovpill-{slot}"));

    let btn_bg = if menu_open {
        with_alpha(th.surface1, 0.96)
    } else {
        with_alpha(th.base, 0.90)
    };
    let btn_hover = with_alpha(th.surface1, 0.96);
    let btn_border = if th.dark {
        with_alpha(gpui::hsla(0.0, 0.0, 1.0, 1.0), 0.14)
    } else {
        with_alpha(gpui::hsla(0.0, 0.0, 0.0, 1.0), 0.14)
    };

    div()
        .id(slot_wrap)
        .relative()
        .flex_none()
        .w(px(w))
        .h(px(h))
        .cursor(CursorStyle::PointingHand)
        .on_hover(cx.listener(move |this, is_hov: &bool, _, cx| {
            if *is_hov {
                this.home_hovered_cover = Some(id_hover.clone());
                cx.notify();
            } else if this.home_hovered_cover.as_deref() == Some(id_hover.as_str()) {
                this.home_hovered_cover = None;
                cx.notify();
            }
        }))
        .when(!show_overview_pill, |d| {
            d.on_click(cx.listener(move |this, _, _, cx| {
                this.open_book_in_reader(&id_read, cx);
            }))
        })
        .child(book_cover(&book.title, cover_img, accent, w, h, false, th))
        .when(show_btn, |d| {
            d.child(
                div()
                    .id(slot_dots)
                    .absolute()
                    .top(px(inset))
                    .right(px(inset))
                    .w(px(btn_size))
                    .h(px(btn_size))
                    .rounded_full()
                    .bg(btn_bg)
                    .border_1()
                    .border_color(btn_border)
                    .shadow(th.card_shadow())
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor(CursorStyle::PointingHand)
                    .hover(move |s| s.bg(btn_hover))
                    .tooltip(tip("More options", th.dark))
                    .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, ev: &gpui::ClickEvent, _, cx| {
                        cx.stop_propagation();
                        if this
                            .home_cover_menu
                            .as_ref()
                            .is_some_and(|m| m.book_id == id_dots)
                        {
                            this.home_cover_menu = None;
                        } else {
                            this.home_cover_menu = Some(HomeCoverMenu {
                                book_id: id_dots.clone(),
                                position: ev.position(),
                            });
                        }
                        cx.notify();
                    }))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(2.5))
                            .child(div().w(px(3.0)).h(px(3.0)).rounded_full().bg(th.text))
                            .child(div().w(px(3.0)).h(px(3.0)).rounded_full().bg(th.text))
                            .child(div().w(px(3.0)).h(px(3.0)).rounded_full().bg(th.text)),
                    ),
            )
        })
        .when(show_overview_pill && hovered && !menu_open, |d| {
            let pill_w = (84.0 * th.ui_scale).min((w - 10.0).max(60.0));
            d.child(
                div()
                    .id(slot_ov)
                    .absolute()
                    .bottom(px(14.0))
                    .left(px((w - pill_w) * 0.5))
                    .w(px(pill_w))
                    .h(th.sz(24.0))
                    .rounded_full()
                    .bg(with_alpha(th.base, 0.92))
                    .border_1()
                    .border_color(btn_border)
                    .shadow(th.card_shadow())
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor(CursorStyle::PointingHand)
                    .hover(move |s| s.bg(btn_hover))
                    .text_size(gpui::rems(11.5 / 16.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(th.text)
                    .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.open_book_in_analysis(&id_ov, cx);
                    }))
                    .child("Overview"),
            )
        })
}

fn render_recent_shelf(
    app: &YeduApp,
    recent: &[BookRow],
    th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> Div {
    let mut shelf = div().flex().flex_wrap().gap(px(20.0));
    for (i, book) in recent.iter().enumerate() {
        let cover_img = app.store.cover_for(&book.id).map(|c| c.image.clone());
        let accent = book_fallback_accent(&book.id, th);
        let completed = book.is_completed();
        let pct_label = if completed {
            "Finished".to_owned()
        } else if book.progress <= 0.0 {
            "0%".to_owned()
        } else if book.progress < 0.01 {
            "<1%".to_owned()
        } else {
            format!("{:.0}%", book.progress * 100.0)
        };
        let sub = if let Some(k) = book.known_pct {
            format!("{pct_label} · {k:.0}% known")
        } else {
            pct_label
        };
        let id_click = book.id.clone();

        let unit = if book.korean { "syllables" } else { "chars" };
        let mut shelf_lines = vec![format!("{} {unit} · {sub}", fmt_int(book.han_total))];
        if !completed && book.est_minutes_left > 0.5 {
            shelf_lines.push(format!(
                "Est. {} left",
                fmt_duration(book.est_minutes_left * 60.0)
            ));
        }

        let card_w = (122.0 * th.ui_scale.min(1.25)).round();
        let card_h = (card_w * (174.0 / 122.0)).round();
        shelf = shelf.child(
            div()
                .id(("recent-book", i))
                .w(px(card_w))
                .flex()
                .flex_col()
                .gap(px(8.0))
                .cursor(CursorStyle::PointingHand)
                .hover(|s| s.mt(px(-4.0)))
                .tooltip(rich_tip(
                    book.title.clone(),
                    shelf_lines,
                    Some("Click to resume in Reader".to_owned()),
                    th.dark,
                ))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.open_book_in_reader(&id_click, cx);
                }))
                .child(render_cover_with_menu(
                    app,
                    book,
                    cover_img,
                    accent,
                    card_w,
                    card_h,
                    26.0,
                    6.0,
                    true,
                    &format!("shelf-{i}"),
                    th,
                    cx,
                ))
                .child(progress_bar(book.progress, 3.0, th.mauve, th.lavender, th))
                .child(
                    div()
                        .w(px(card_w))
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(
                            div()
                                .when_some(
                                    (!book.korean)
                                        .then(|| app.chinese_ui_font_family())
                                        .flatten(),
                                    |d, f| d.font_family(f),
                                )
                                .w(px(card_w))
                                .text_size(gpui::rems(13.0 / 16.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(th.text)
                                .truncate()
                                .child(book.title.clone()),
                        )
                        .child(
                            div()
                                .w(px(card_w))
                                .text_size(gpui::rems(11.5 / 16.0))
                                .text_color(th.muted)
                                .truncate()
                                .child(sub),
                        ),
                ),
        );
    }

    div()
        .flex()
        .flex_col()
        .gap(px(16.0))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .flex()
                        .items_baseline()
                        .gap(px(8.0))
                        .child(
                            div()
                                .text_size(gpui::rems(17.0 / 16.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(th.text)
                                .child("Recently read"),
                        )
                        .child(
                            div()
                                .text_size(gpui::rems(13.0 / 16.0))
                                .text_color(th.muted)
                                .child(format!("{}", recent.len())),
                        ),
                )
                .child(
                    div()
                        .id("recent-see-all")
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .px(px(8.0))
                        .py(px(4.0))
                        .rounded(px(6.0))
                        .cursor(CursorStyle::PointingHand)
                        .text_size(gpui::rems(12.5 / 16.0))
                        .text_color(th.subtext1)
                        .hover(move |s| s.bg(th.hover_fill).text_color(th.text))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.navigate(Route::Library, cx);
                        }))
                        .child("See all")
                        .child(icon(Icon::CaretRight, 11.5, false, th.muted)),
                ),
        )
        .child(shelf)
}

fn render_activity_and_totals(app: &YeduApp, th: &YeduTheme, cx: &mut Context<YeduApp>) -> Div {
    let totals = app.store.summary.totals;
    let total_time = fmt_duration(totals.read_secs + totals.listen_secs);
    let total_chars = fmt_int(totals.read_chars + totals.listen_chars);
    let finished = app.store.summary.books_finished;
    let known_n = fmt_int(app.store.known_words_total as u64);

    let kpi = |id: &'static str,
               label: &'static str,
               value: String,
               accent: gpui::Hsla,
               tip_lines: Vec<String>,
               hint: &'static str| {
        let hover_bg = th.hover_fill;
        div()
            .id(id)
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            .p(px(14.0))
            .rounded(px(10.0))
            .bg(with_alpha(th.mantle, if th.dark { 0.85 } else { 0.65 }))
            .border_1()
            .border_color(th.hairline)
            .cursor(CursorStyle::PointingHand)
            .hover(move |s| s.bg(hover_bg))
            .tooltip(rich_tip(label, tip_lines, Some(hint.to_owned()), th.dark))
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(
                div()
                    .text_size(gpui::rems(11.5 / 16.0))
                    .text_color(th.muted)
                    .truncate()
                    .child(label),
            )
            .child(
                div()
                    .text_size(gpui::rems(18.0 / 16.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(accent)
                    .truncate()
                    .child(value),
            )
    };

    div()
        .flex()
        .flex_wrap()
        .gap(px(20.0))
        .child(
            card(th)
                .flex_1()
                .min_w(th.sz(420.0))
                .p(px(20.0))
                .flex()
                .flex_col()
                .gap(px(14.0))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(kicker("READING ACTIVITY (LAST 36 WEEKS)", th.subtext1))
                        .child(
                            div()
                                .id("home-open-stats")
                                .flex()
                                .items_center()
                                .gap(px(4.0))
                                .px(px(8.0))
                                .py(px(3.0))
                                .rounded(px(6.0))
                                .cursor(CursorStyle::PointingHand)
                                .text_size(gpui::rems(12.0 / 16.0))
                                .text_color(th.blue_ink)
                                .hover(move |s| s.bg(th.hover_fill))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.open_library_stats(cx);
                                }))
                                .child("Full stats")
                                .child(icon(Icon::CaretRight, 11.0, false, th.blue_ink)),
                        ),
                )
                .child(activity_heatmap_interactive(
                    "home-hm",
                    &app.store.heatmap_days,
                    12.0,
                    3.5,
                    th,
                    cx,
                )),
        )
        .child(
            card(th)
                .w(th.sz(360.0))
                .flex_none()
                .p(px(20.0))
                .flex()
                .flex_col()
                .justify_between()
                .gap(px(12.0))
                .child(kicker("LIFETIME TOTALS", th.subtext1))
                .child(
                    div()
                        .flex()
                        .gap(px(10.0))
                        .child(
                            kpi(
                                "tot-time",
                                "Time read",
                                total_time,
                                th.text,
                                vec![
                                    format!(
                                        "Reading: {} · Listening: {}",
                                        fmt_duration(totals.read_secs),
                                        fmt_duration(totals.listen_secs)
                                    ),
                                    format!("{} active days recorded", app.store.summary.days_read),
                                ],
                                "Click to open Reading Activity stats",
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.route = Route::Library;
                                this.route_epoch += 1;
                                this.library_tab = LibraryTab::Stats;
                                this.library_stats_sub = LibraryStatsSub::Reading;
                                cx.notify();
                            })),
                        )
                        .child(
                            kpi(
                                "tot-chars",
                                "Characters",
                                total_chars,
                                th.mauve_ink,
                                vec![format!(
                                    "Read: {} · Listened: {}",
                                    fmt_int(totals.read_chars),
                                    fmt_int(totals.listen_chars)
                                )],
                                "Click to open Reading Activity stats",
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.route = Route::Library;
                                this.route_epoch += 1;
                                this.library_tab = LibraryTab::Stats;
                                this.library_stats_sub = LibraryStatsSub::Reading;
                                cx.notify();
                            })),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .gap(px(10.0))
                        .child(
                            kpi(
                                "tot-fin",
                                "Books finished",
                                finished.to_string(),
                                th.green_ink,
                                vec![format!("Out of {} books in your Library", app.store.books.len())],
                                "Click to open Library",
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.navigate(Route::Library, cx);
                            })),
                        )
                        .child(
                            kpi(
                                "tot-known",
                                "Known words",
                                known_n,
                                th.blue_ink,
                                vec!["Combined from Anki, HSK/TOCFL levels, imported lists, manual words & books read.".to_owned()],
                                "Click to open Vocabulary manager",
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.open_vocab(VocabPage::Overview, cx);
                            })),
                        ),
                ),
        )
}

fn render_empty_welcome(_app: &YeduApp, th: &YeduTheme, cx: &mut Context<YeduApp>) -> Div {
    let content = div()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(16.0))
        .py(px(20.0))
        .child(
            div()
                .w(px(64.0))
                .h(px(64.0))
                .rounded(px(16.0))
                .bg(with_alpha(th.mauve, 0.16))
                .border_1()
                .border_color(with_alpha(th.mauve, 0.36))
                .flex()
                .items_center()
                .justify_center()
                .child(icon(Icon::BookOpen, 30.0, true, th.mauve_ink)),
        )
        .child(
            div()
                .text_size(gpui::rems(21.0 / 16.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(th.text)
                .child(SharedString::from("Welcome to 夜读")),
        )
        .child(
            div()
                .max_w(th.sz(460.0))
                .text_center()
                .text_size(gpui::rems(13.5 / 16.0))
                .line_height(th.sz(21.0))
                .text_color(th.subtext1)
                .child("Open a Chinese or Korean EPUB or TXT book to measure vocabulary coverage, plan your reading path, and read with Yomitan dictionary lookups."),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_center()
                .gap(px(10.0))
                .pt(px(6.0))
                .child(
                    button(
                        "welcome-open-files",
                        "Add books from files…",
                        Some(Icon::FolderOpen),
                        ButtonVariant::Primary,
                        false,
                        th,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.pick_and_open_book(cx);
                    })),
                )
                .child(
                    button(
                        "welcome-anki",
                        "Connect Anki…",
                        Some(Icon::Star),
                        ButtonVariant::Secondary,
                        false,
                        th,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.open_vocab(crate::app::VocabPage::Anki, cx);
                    })),
                )
                .child(
                    button(
                        "welcome-levels",
                        "Vocabulary levels…",
                        Some(Icon::ListChecks),
                        ButtonVariant::Secondary,
                        false,
                        th,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.open_vocab(crate::app::VocabPage::Levels, cx);
                    })),
                ),
        )
        .into_any_element();

    dropzone_card(th, content)
}

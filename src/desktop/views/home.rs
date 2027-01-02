//! Editorial Home Dashboard: Greeting + Continue Reading Hero (with ambient
//! cover aura) + Today Ring Card + Recently Read Shelf + Activity & Totals.

use crate::app::{
    HomeCoverMenu, LibraryStatsSub, LibraryTab, Route, SettingsPage, VocabPage, YeduApp,
};
use crate::charts::{activity_heatmap_interactive, progress_ring};
use crate::components::{
    ButtonVariant, CARD_INNER_RADIUS, book_cover, button, card, difficulty_pill, dropzone_card,
    icon_button, kicker, progress_bar, rich_tip, tip,
};
use crate::icons::{Icon, icon};
use crate::motion;
use crate::store::{BookRow, book_fallback_accent, fmt_duration, fmt_int, greeting_and_date};
use crate::theme::{YeduTheme, with_alpha};
use crate::views::edit_book::{Whose, drop_label, takes_cover};
use gpui::{
    AnimationExt, Context, CursorStyle, Div, FontWeight, SharedString, Stateful, div,
    linear_color_stop, linear_gradient, prelude::*, px,
};
use hanstat_comics::home::{From, Going};
use hanstat_reading_core::lang::Lang;

mod seasonal;
pub use seasonal::{Scenery, render_home};

fn dashboard(app: &mut YeduApp, window: &gpui::Window, cx: &mut Context<YeduApp>) -> Stateful<Div> {
    let th = app.theme();
    app.refresh_home_comics(cx);
    if app.store.settings.review && app.review.desk.is_none() {
        app.open_review(cx);
    }
    let reduce = app.reduce_motion;
    let (greeting, date_str) = greeting_and_date();
    let total_books = app.store.books.len();

    let mut page = div()
        .id("home-scroll")
        .flex_1()
        .size_full()
        .overflow_y_scroll()
        .map(|page| match &app.home_scenery {
            Some(scenery) => page.track_scroll(&scenery.scroll),
            None => page.bg(th.mantle),
        })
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
                        .flex()
                        .flex_wrap()
                        .text_size(gpui::rems(13.5 / 16.0))
                        .text_color(th.muted)
                        .child(date_str)
                        .when_some(app.season_greeting(), |d, words| {
                            d.child(div().px(px(6.0)).child("·")).child(
                                div()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(th.mauve_ink)
                                    .child(words),
                            )
                        }),
                ),
        )
        .when(total_books > 0, |row| {
            row.child(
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
                    .child(icon(Icon::Library, 14.5, false, th.mauve_ink))
                    .child(format!(
                        "{total_books} {} in your Library",
                        if total_books == 1 { "book" } else { "books" }
                    ))
                    .child(icon(Icon::Next, 12.0, false, th.muted)),
            )
        });

    col = col.child(header);

    let goals = crate::views::progress::goals::home(app, &th, cx);
    // 2. Empty-Library Welcome vs Hero + Today Split
    if app.store.books.is_empty() {
        col = col
            .child(render_empty_welcome(app, &th, cx))
            .when(app.store.settings.review, |c| {
                c.child(render_review_card(app, &th, reduce, cx))
            })
            .children(goals);
        if !app.comics.home.is_empty() {
            col = col.child(render_recent_shelf(app, &[], &th, window, cx));
        }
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
        col = col
            .child(hero_row)
            .when(app.store.settings.review, |c| {
                c.child(render_review_card(app, &th, reduce, cx))
            })
            .children(goals);

        // 3. Recently Read Shelf
        let recent: Vec<BookRow> = app.store.recent_books().into_iter().cloned().collect();
        if !recent.is_empty() || !app.comics.home.is_empty() {
            col = col.child(render_recent_shelf(app, &recent, &th, window, cx));
        }

        // 4. Activity Heatmap & Lifetime Totals
        col = col.child(render_activity_and_totals(app, &th, cx));
    }

    page = page.child(col);
    page
}

pub fn format_relative_read_age(ts_secs: u64) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let diff_hours = now.saturating_sub(ts_secs) / 3600;
    if diff_hours < 24 {
        "today".to_owned()
    } else if diff_hours < 48 {
        "yesterday".to_owned()
    } else if diff_hours < 24 * 30 {
        format!("{}d ago", diff_hours / 24)
    } else {
        format!("{}mo ago", diff_hours / (24 * 30))
    }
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

    let book_chapter_label = app
        .store
        .open_book
        .as_ref()
        .filter(|ob| ob.id == book.id)
        .and_then(|ob| ob.chapters.get(ob.current_chapter))
        .map(|c| c.label.clone())
        .filter(|s| !s.trim().is_empty());
    let last_read_age = book
        .last_read
        .filter(|&t| t > 0)
        .map(format_relative_read_age);

    let book_id_read = book.id.clone();
    let book_id_cover = book.id.clone();
    let whose = Whose::Book(book.id.clone());
    let book_id_overview = book.id.clone();
    let book_id_more = book.id.clone();
    let hero_menu_open = app
        .home_cover_menu
        .as_ref()
        .is_some_and(|m| m.book_id == book.id);

    card(th)
        .map(|card| seasonal::track(app, card, 0))
        .flex_1()
        .min_w(th.sz(440.0))
        .max_w_full()
        .p(px(24.0))
        // Subtle ambient cover aura wash in upper-left of the Hero card
        .child(
            div()
                .absolute()
                .inset_0()
                .rounded(px(CARD_INNER_RADIUS))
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
                .child(
                    takes_cover(div().id("home-hero-cover"), whose, th, cx)
                        .group("home-hero-cover")
                        .relative()
                        .flex_none()
                        .cursor(CursorStyle::PointingHand)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.open_book_in_reader(&book_id_cover, cx);
                        }))
                        .child(book_cover(
                            &book.title,
                            cover_img,
                            fallback_accent,
                            162.0,
                            230.0,
                            false,
                            th,
                        ))
                        .child(drop_label("home-hero-cover".into(), "Set as cover", th)),
                )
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
                                    (book.lang.is_zh())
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
                        .when_some(book_chapter_label, |col, ch_lbl| {
                            col.child(
                                div()
                                    .text_size(gpui::rems(13.0 / 16.0))
                                    .text_color(th.subtext1)
                                    .truncate()
                                    .child(ch_lbl),
                            )
                        })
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
                                    book.lang.spec().count_unit.plural()
                                ))
                                .child("·")
                                .child(pct_str)
                                .child("·")
                                .child(time_left)
                                .when_some(book.known_pct, |d, k| {
                                    d.child("·").child(format!("{k:.1}% known"))
                                })
                                .when_some(last_read_age, |d, age| {
                                    d.child("·").child(format!("last read {age}"))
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
                                        Some(Icon::BookAnalysis),
                                        ButtonVariant::Secondary,
                                        false,
                                        th,
                                    )
                                    .tooltip(tip("Inspect vocabulary coverage, word frequency list & character breakdown", th.dark))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.open_book_in_analysis(&book_id_overview, cx);
                                    })),
                                )
                                .child(
                                    icon_button(
                                        "hero-more-btn",
                                        Icon::More,
                                        hero_menu_open,
                                        None,
                                        th,
                                    )
                                    .w(th.sz(34.0))
                                    .h(th.sz(34.0))
                                    .tooltip(tip("More options (Mark read, Hide, LastingTales…)", th.dark))
                                    .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation()
                                    })
                                    .on_click(cx.listener(move |this, ev: &gpui::ClickEvent, _, cx| {
                                        cx.stop_propagation();
                                        if this
                                            .home_cover_menu
                                            .as_ref()
                                            .is_some_and(|m| m.book_id == book_id_more)
                                        {
                                            this.home_cover_menu = None;
                                        } else {
                                            this.home_cover_menu = Some(HomeCoverMenu {
                                                book_id: book_id_more.clone(),
                                                position: ev.position(),
                                            });
                                        }
                                        cx.notify();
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

fn render_review_card(
    app: &YeduApp,
    th: &YeduTheme,
    reduce: bool,
    cx: &mut Context<YeduApp>,
) -> impl IntoElement {
    let summary = app.review.summary.as_ref();
    let waiting = summary.map(|s| s.counts.all()).unwrap_or(0);
    let done = summary.map(|s| s.done).unwrap_or(0);
    let total_today = done.saturating_add(waiting);
    let ring_frac = if total_today > 0 {
        (done as f32 / total_today as f32).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let all_done = summary.is_some() && waiting == 0 && done > 0;
    let ring_color = if all_done { th.green } else { th.mauve };
    let track_color = with_alpha(th.surface0, if th.dark { 0.90 } else { 0.85 });
    let streak = summary.map(|s| s.streak).unwrap_or(0);
    let minutes_text = summary
        .filter(|_| waiting > 0)
        .and_then(|s| s.minutes(waiting))
        .map(|m| {
            if m >= 120 {
                format!("about {}h {}m", m / 60, m % 60)
            } else if m == 1 {
                "about 1 minute".to_owned()
            } else {
                format!("about {m} minutes")
            }
        });
    let headline = if summary.is_none() {
        "Opening your cards…".to_owned()
    } else if waiting > 0 {
        if waiting == 1 {
            "1 card waiting".to_owned()
        } else {
            format!("{} cards waiting", fmt_int(u64::from(waiting)))
        }
    } else if done > 0 {
        "All done for today".to_owned()
    } else {
        "No cards waiting".to_owned()
    };
    let subline = if let Some(mins) = minutes_text {
        if done > 0 {
            format!("{mins} · {} done today", fmt_int(u64::from(done)))
        } else {
            mins
        }
    } else if done > 0 {
        format!("{} reviewed today", fmt_int(u64::from(done)))
    } else if summary.is_some_and(|s| s.cards == 0) {
        "Import an Anki deck or start from a book".to_owned()
    } else {
        "You are caught up for now".to_owned()
    };

    card(th)
        .w_full()
        .px(px(24.0))
        .py(px(18.0))
        .flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(px(20.0))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(18.0))
                .child(progress_ring(
                    ring_frac,
                    (66.0 * th.ui_scale).round(),
                    (6.5 * th.ui_scale).round(),
                    ring_color,
                    track_color,
                    div()
                        .text_size(gpui::rems(13.0 / 16.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(th.text)
                        .child(if total_today > 0 {
                            format!("{done}/{total_today}")
                        } else {
                            "0".to_owned()
                        }),
                ))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(3.0))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(10.0))
                                .child(kicker("REVIEW", th.subtext1))
                                .when(streak > 0, |row| {
                                    row.child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(4.0))
                                            .px(px(8.0))
                                            .py(px(1.5))
                                            .rounded_full()
                                            .bg(with_alpha(
                                                th.peach,
                                                if th.dark { 0.16 } else { 0.12 },
                                            ))
                                            .text_size(gpui::rems(11.5 / 16.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(th.peach_ink)
                                            .child(icon(Icon::Streak, 12.0, true, th.peach_ink))
                                            .child(format!(
                                                "{} day streak",
                                                fmt_int(u64::from(streak))
                                            )),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .text_size(gpui::rems(19.0 / 16.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(th.text)
                                .child(headline),
                        )
                        .child(
                            div()
                                .text_size(gpui::rems(13.0 / 16.0))
                                .text_color(th.muted)
                                .child(subline),
                        ),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(10.0))
                .child(
                    button(
                        "home-review-decks",
                        "Decks",
                        Some(Icon::Decks),
                        ButtonVariant::Secondary,
                        false,
                        th,
                    )
                    .h(th.sz(38.0))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.navigate(Route::Review, cx);
                    })),
                )
                .child(
                    button(
                        "home-review-start",
                        if waiting > 0 {
                            "Start review"
                        } else {
                            "Open Review"
                        },
                        Some(Icon::Play),
                        ButtonVariant::Primary,
                        false,
                        th,
                    )
                    .h(th.sz(38.0))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.navigate(Route::Review, cx);
                        if waiting > 0 {
                            this.study(hanstat_review::study::What::All, cx);
                        }
                    })),
                ),
        )
        .with_animation(
            ("home-review-enter", app.route_epoch),
            motion::editorial(reduce),
            move |el, t| {
                let dy = if reduce { 0.0 } else { (1.0 - t) * 8.0 };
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
    let unit_plural = app.library_lang.spec().count_unit.plural();
    let unit_short = match app.library_lang.spec().count_unit {
        hanstat_reading_core::lang::CountUnit::Han
        | hanstat_reading_core::lang::CountUnit::KanaKanji => "ch",
        hanstat_reading_core::lang::CountUnit::Syllables => "syl",
        hanstat_reading_core::lang::CountUnit::Words => "words",
    };
    let goal_text = match (target_mins, target_chars) {
        (m, c) if m > 0 && c > 0 => format!("{m}m & {} {unit_short} goal", fmt_int(c)),
        (m, 0) if m > 0 => format!("{:.0}% of {m} min goal", mins_frac * 100.0),
        (0, c) if c > 0 => format!(
            "{:.0}% of {} {unit_short} goal",
            chars_frac * 100.0,
            fmt_int(c)
        ),
        _ => "No daily goal set".to_owned(),
    };

    card(th)
        .map(|card| seasonal::track(app, card, 1))
        .w(th.sz(296.0))
        .max_w_full()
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
                            .child(icon(Icon::Complete, 13.0, true, th.green_ink))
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
                                    "Read {} · {} {unit_plural}",
                                    fmt_duration(today.read_secs),
                                    fmt_int(today.read_chars)
                                ),
                                if today.listen_secs >= 1.0 {
                                    format!(
                                        "Listened {} · {} {unit_plural}",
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
                                .child(format!("{} {unit_plural}", fmt_int(goal_today.read_chars))),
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
                                    Some(Icon::Goal),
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
                        .child(icon(Icon::Streak, 14.5, true, th.peach))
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
    let id_dots = book.id.clone();
    let slot_wrap = SharedString::from(format!("home-cov-{slot}"));
    let slot_dots = SharedString::from(format!("home-dots-{slot}"));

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

    let whose = Whose::Book(book.id.clone());
    takes_cover(div().id(slot_wrap.clone()), whose, th, cx)
        .group(slot_wrap.clone())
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
        .child(book_cover(&book.title, cover_img, accent, w, h, false, th))
        .child(drop_label(slot_wrap, "Set as cover", th))
        .when(show_btn, |d| {
            d.child(
                div()
                    .id(slot_dots)
                    .absolute()
                    .top(px(inset))
                    .right(px(inset))
                    .w(th.sz(btn_size))
                    .h(th.sz(btn_size))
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
                    .child(icon(Icon::More, 14.0, false, th.text)),
            )
        })
}

fn render_recent_shelf(
    app: &mut YeduApp,
    recent: &[BookRow],
    th: &YeduTheme,
    window: &gpui::Window,
    cx: &mut Context<YeduApp>,
) -> Div {
    let card_w = (122.0 * th.ui_scale.min(1.25)).round();
    let card_h = (card_w * (174.0 / 122.0)).round();
    // With when each was read last: comics stand between the books.
    let mut cards = Vec::new();
    for (i, going) in app.comics.home.clone().into_iter().enumerate() {
        let read = (going.at / 1000).max(0) as u64;
        let card = comic_card(app, i, going, (card_w, card_h), th, window, cx);
        cards.push((read, card));
    }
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
        let age_str = book
            .last_read
            .filter(|&t| t > 0)
            .map(format_relative_read_age);
        let sub = match (book.known_pct, &age_str) {
            (Some(k), Some(age)) => format!("{pct_label} · {k:.0}% · {age}"),
            (Some(k), None) => format!("{pct_label} · {k:.0}% known"),
            (None, Some(age)) => format!("{pct_label} · {age}"),
            (None, None) => pct_label,
        };
        let id_click = book.id.clone();

        let unit = book.lang.spec().count_unit.plural();
        let mut shelf_lines = vec![format!("{} {unit} · {sub}", fmt_int(book.han_total))];
        if !completed && book.est_minutes_left > 0.5 {
            shelf_lines.push(format!(
                "Est. {} left",
                fmt_duration(book.est_minutes_left * 60.0)
            ));
        }

        cards.push((
            book.last_read.unwrap_or(0),
            div()
                .id(("recent-book", i))
                .w(px(card_w))
                .flex()
                .flex_col()
                .gap(px(8.0))
                .cursor(CursorStyle::PointingHand)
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
                                    (book.lang.is_zh())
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
        ));
    }
    cards.sort_by_key(|&(read, _)| std::cmp::Reverse(read));
    cards.truncate(8);
    let count = cards.len();
    let shelf = div()
        .flex()
        .flex_wrap()
        .gap(px(20.0))
        .children(cards.into_iter().map(|(_, card)| card));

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
                                .child(count.to_string()),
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
                        .child(icon(Icon::Next, 11.5, false, th.muted)),
                ),
        )
        .child(shelf)
}

/// A comic among the books; its note says where it comes from.
fn comic_card(
    app: &mut YeduApp,
    i: usize,
    going: Going,
    (w, h): (f32, f32),
    th: &YeduTheme,
    window: &gpui::Window,
    cx: &mut Context<YeduApp>,
) -> Stateful<Div> {
    let pixels = (w * window.scale_factor()).ceil() as u32;
    let (id, lang, picture) = match &going.from {
        From::File(c) => {
            app.comics.next_frame();
            let lang = c.lang.as_deref().and_then(Lang::from_code);
            (c.id.clone(), lang, app.comic_cover(c, pixels, cx))
        }
        From::Bilibili(of) => {
            // Asks the site only once the user has read what this is.
            let noted = app.store.settings.comics_bilibili_noted;
            let cover = of.comic.cover.as_str();
            let picture = noted
                .then(|| app.bili_cover(cover, pixels, h / w, cx))
                .flatten();
            (of.comic.id.clone(), Some(Lang::Zh), picture)
        }
    };
    let radius = px((w * 0.06).clamp(4.0, 10.0));
    let cover = match picture {
        None => book_cover(
            &going.title,
            None,
            book_fallback_accent(&id, th),
            w,
            h,
            false,
            th,
        ),
        // A comic's own cover is a little narrower than a book's.
        Some(image) => {
            let file = matches!(going.from, From::File(_));
            let shown = if file { (h / 1.5).round() } else { w };
            let cover = gpui::img(image)
                .w(px(shown))
                .h(px(h))
                .rounded(radius)
                .object_fit(gpui::ObjectFit::Cover);
            div().w(px(w)).h(px(h)).flex().justify_center().child(
                div()
                    .rounded(radius)
                    .shadow(th.cover_shadow(false))
                    .child(cover),
            )
        }
    };
    let age = format_relative_read_age((going.at / 1000).max(0) as u64);
    let font = lang.filter(|l| l.is_zh());
    let font = font.and_then(|_| app.chinese_ui_font_family());
    let line = |size: f32| div().w(px(w)).text_size(gpui::rems(size / 16.0)).truncate();
    let tile = div().id(("recent-comic", i));
    let tile = match &going.from {
        From::File(c) => takes_cover(tile, Whose::Comic(c.id.clone()), th, cx),
        From::Bilibili(_) => tile,
    };
    tile.w(px(w))
        .flex()
        .flex_col()
        .gap(px(8.0))
        .cursor(CursorStyle::PointingHand)
        .tooltip(rich_tip(
            going.title.clone(),
            vec![going.note.clone(), age],
            Some("Click to read on in Comics".to_owned()),
            th.dark,
        ))
        .child(cover)
        .child(progress_bar(going.progress, 3.0, th.mauve, th.lavender, th))
        .child(
            div()
                .w(px(w))
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(
                    line(13.0)
                        .when_some(font, |d, f| d.font_family(f))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(th.text)
                        .child(going.title.clone()),
                )
                .child(line(11.5).text_color(th.muted).child(going.note.clone())),
        )
        .on_click(cx.listener(move |app, _, window, cx| {
            app.go_on_from_home(&going, window, cx);
        }))
}

fn render_activity_and_totals(app: &YeduApp, th: &YeduTheme, cx: &mut Context<YeduApp>) -> Div {
    let activity = super::library::reading_activity(app);
    let summary = &activity.summary;
    let totals = summary.totals;
    let counted = summary.goal_day(&totals);
    let total_time = fmt_duration(counted.read_secs);
    let total_chars = fmt_int(counted.read_chars);
    let finished = summary.books_finished;
    let heatmap = crate::store::build_heatmap_range(
        summary,
        &activity.day_books,
        summary.today - 251,
        summary.today + 1,
    );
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
            .px(px(10.0))
            .py(px(10.0))
            .rounded(px(8.0))
            .cursor(CursorStyle::PointingHand)
            .hover(move |s| s.bg(hover_bg))
            .tooltip(rich_tip(label, tip_lines, Some(hint.to_owned()), th.dark))
            .flex()
            .flex_col()
            .gap(px(3.0))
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
                .map(|card| seasonal::track(app, card, 2))
                .flex_1()
                .min_w(th.sz(420.0))
                .max_w_full()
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
                                .child(icon(Icon::Next, 11.0, false, th.blue_ink)),
                        ),
                )
                .child(
                    div()
                        .id("home-hm-scroll")
                        .w_full()
                        .overflow_x_scroll()
                        .child(activity_heatmap_interactive(
                            "home-hm",
                            &heatmap,
                            // Several languages' books can share a day.
                            if !app.store.books.is_empty()
                                && app.store.books.iter().all(|b| b.lang.is_latin())
                            {
                                "words"
                            } else {
                                "chars"
                            },
                            activity.settings.week_start_day.min(6),
                            12.0,
                            3.5,
                            th,
                            cx,
                        )),
                ),
        )
        .child(
            card(th)
                .map(|card| seasonal::track(app, card, 3))
                .w(th.sz(360.0))
                .max_w_full()
                .flex_none()
                .p(px(20.0))
                .flex()
                .flex_col()
                .justify_between()
                .gap(px(12.0))
                .child(kicker(format!("LIFETIME TOTALS · {}", app.library_lang.name().to_uppercase()), th.subtext1))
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
                                    format!("{} active days recorded", summary.days_read),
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
                                app.library_lang.spec().count_unit.plural_title(),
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
                                vec![format!("Out of {} books with activity", summary.books.len())],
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
                                vec![format!(
                                    "Combined from Anki, {} levels, imported lists, manual words & books read.",
                                    match app.library_lang {
                                        hanstat_reading_core::lang::Lang::Zh => "HSK/TOCFL",
                                        hanstat_reading_core::lang::Lang::Ja => "JLPT",
                                        hanstat_reading_core::lang::Lang::Ko => "TOPIK/NIKL",
                                        _ => "CEFR",
                                    }
                                )],
                                "Click to open Vocabulary manager",
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.open_vocab(VocabPage::Overview, cx);
                            })),
                        )
                        .child(
                            kpi(
                                "tot-days",
                                "Days",
                                fmt_int(summary.days_read as u64),
                                th.peach_ink,
                                vec![format!(
                                    "{} active reading days in {}",
                                    summary.days_read,
                                    app.library_lang.name()
                                )],
                                "Click to open Reading Activity stats",
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.open_library_stats(cx);
                            })),
                        ),
                ),
        )
}

fn render_empty_welcome(app: &YeduApp, th: &YeduTheme, cx: &mut Context<YeduApp>) -> Div {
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
                .child(icon(Icon::Reader, 30.0, true, th.mauve_ink)),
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
                .child("Open a Chinese, Korean, Japanese, English, German, French, Spanish, or Indonesian EPUB or TXT book to measure vocabulary coverage, plan your reading path, and read with dictionary lookups."),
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
                        Some(Icon::Import),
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
                        Some(Icon::Flashcard),
                        ButtonVariant::Secondary,
                        false,
                        th,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.open_settings(SettingsPage::Anki, cx);
                    })),
                )
                .child(
                    button(
                        "welcome-levels",
                        "Vocabulary levels…",
                        Some(Icon::Vocabulary),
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

    seasonal::track(app, dropzone_card(th, content).relative(), 0)
}

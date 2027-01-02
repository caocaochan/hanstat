//! Progress: a rail of places beside one page. The shared core describes the
//! pages (`board`), and every place has one address in its directory.
mod board;
pub mod goals;
mod history;
mod rows;
pub mod vocabulary;
/// Ask for a file from background work. Windows shows its dialogs only on a
/// thread of their own kind, and the shared background threads are not.
pub fn ask_file<T: Send>(ask: impl FnOnce() -> T + Send) -> Option<T> {
    if cfg!(windows) {
        std::thread::scope(|s| s.spawn(ask).join().ok())
    } else {
        Some(ask())
    }
}
use crate::{
    app::YeduApp,
    components::{card, compact_button, menu_row, popover_surface, tip},
    icons::{Icon, icon},
    text_input::TextInput,
    theme::{YeduTheme, mix},
};
use gpui::{
    Bounds, Context, Div, Entity, FontWeight, MouseButton, PathBuilder, Pixels, SharedString,
    Stateful, Window, canvas, deferred, div, fill, point, prelude::*, px, size,
};
use hanstat_progress::{ProgressScope, directory};
use hanstat_reading_core::lang::Lang;
use hanstat_stats::stats::format_ymd;
use serde_json::json;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

/// What a page was made from.
#[derive(Clone, PartialEq, Eq)]
struct Revision {
    lang: Lang,
    stats: u64,
    books: u64,
    known_rev: u64,
    goal_ver: u64,
    vocab: Option<usize>,
    day: i32,
}
fn revision(app: &YeduApp) -> Revision {
    let lang = app.library_lang;
    Revision {
        lang,
        stats: hanstat::reading_stats::revision(),
        books: app.store.books_rev,
        known_rev: app.known_rev,
        goal_ver: hanstat::progress_history::GOAL_VERSION.load(Ordering::Relaxed),
        vocab: app
            .lib_vocab_stats
            .as_ref()
            .filter(|v| v.lang == lang && !app.lib_stats_loading)
            .map(|v| v.knowledge_summary.total_words),
        day: today(),
    }
}
fn today() -> i32 {
    hanstat::reading_stats::local_day(
        hanstat::reading_stats::now(),
        hanstat::reading_stats::with(|s| s.settings.day_start_hour),
    )
}
pub struct ProgressState {
    history: history::Panel,
    vocab: vocabulary::Panel,
    goals: goals::Panel,
    shelf: Option<(vocabulary::ShelfKey, vocabulary::SharedShelf)>,
    lang: Lang,
}
/// The dates and book chosen before pages kept their own filters.
fn earlier_filters(lang: Lang) -> serde_json::Value {
    let mut q = json!({"tab":"Overview","restore":true});
    let path = hanstat::models::app_dir().join("progress-filters.json");
    let Some((_, scope, rolling, weekly)) = hanstat::saver::read(&path)
        .ok()
        .and_then(|b| serde_json::from_slice::<(Lang, ProgressScope, Option<i32>, bool)>(&b).ok())
        .filter(|f| f.0 == lang)
    else {
        return q;
    };
    match (rolling, scope.range) {
        (Some(30), _) => q["ov_range"] = json!("30"),
        (Some(365), _) => q["ov_range"] = json!("year"),
        (None, Some((a, b))) => {
            q["ov_range"] = json!("custom");
            q["ov_from"] = json!(a);
            q["ov_to"] = json!(b)
        }
        _ => {}
    }
    if weekly {
        q["ov_weekly"] = json!(true)
    }
    if let Some(b) = scope.book {
        q["ov_book"] = json!(b)
    }
    // They are remembered with the page from now on.
    let _ = std::fs::rename(&path, path.with_extension("json.old"));
    q
}
impl ProgressState {
    pub fn new(lang: Lang, _: &mut Context<YeduApp>) -> Self {
        Self {
            vocab: vocabulary::Panel::at(earlier_filters(lang)),
            history: Default::default(),
            goals: goals::Panel::new(),
            shelf: None,
            lang,
        }
    }
    /// The Overview of one day.
    pub fn set_day(&mut self, lang: Lang, day: i32) {
        if self.lang != lang {
            self.history = Default::default();
        }
        self.lang = lang;
        self.vocab = vocabulary::Panel::at(
            json!({"tab":"Overview","ov_range":"custom","ov_from":day,"ov_to":day}),
        );
    }
    fn today(&self) -> i32 {
        today()
    }
}
fn set_language(app: &mut YeduApp, lang: Lang, cx: &mut Context<YeduApp>) {
    if app.library_lang != lang {
        app.library_lang = lang;
        app.library_all_langs = false;
        app.lib_selected_ids.clear();
        app.store.settings.set_library_lang(lang);
        let _ = app.store.settings.save();
        app.trigger_library_recompute(cx);
    }
    cx.notify()
}
fn go(app: &mut YeduApp, tab: &str, cx: &mut Context<YeduApp>) {
    vocabulary::activate(
        app,
        &json!({"patch":{"tab":tab,"page":0,"day":null,"open":null,"at":null,"card":null}}),
        cx,
    )
}

fn summary(p: &ProgressState) {
    let detail = if p.vocab.data["board"].is_object() {
        board::say(&p.vocab.data["board"])
            + "\n\nLeft and right select. Enter opens. Page Up and Page Down move the period. T shows the table, W groups by week, B changes the book, L the language. D edits dates and R resets them. G opens goals and H the history. Slash finds a report."
    } else {
        "Loading reading history".into()
    };
    std::thread::spawn(move || {
        rfd::MessageDialog::new()
            .set_title("Reading progress")
            .set_description(detail)
            .show();
    });
}

pub fn key(app: &mut YeduApp, key: &str, window: &mut Window, cx: &mut Context<YeduApp>) -> bool {
    use vocabulary::activate;
    if goals::key(app, key, cx) {
        return true;
    }
    if key == "escape" && !app.progress.vocab.menu.is_empty() {
        app.progress.vocab.menu.clear();
        cx.notify();
        return true;
    }
    let tab = vocabulary::tab(&app.progress).to_owned();
    let b = app.progress.vocab.data["board"].clone();
    // A page that has its own turns keeps them in its first block.
    let own = b["main"][0].get("prev").is_some();
    let turn = if b["turn"].is_object() {
        "turn"
    } else {
        "period"
    };
    let period = |k: &str| {
        if own {
            b["main"][0][k].clone()
        } else {
            b[turn][k].clone()
        }
    };
    let q = |k: &str| app.progress.vocab.query[k].clone();
    let overview = matches!(tab.as_str(), "Overview" | "Dates" | "Activity");
    let send = match key {
        "f6" => {
            summary(&app.progress);
            return true;
        }
        "/" => json!({"patch":{"tab":"Explore","find":null}}),
        "h" => json!({"patch":{"tab":"Privacy"}}),
        "l" => {
            let vis = app.visible_languages(&[app.progress.lang]);
            if vis.len() > 1 {
                let at = vis
                    .iter()
                    .position(|&l| l == app.progress.lang)
                    .unwrap_or(0);
                set_language(app, vis[(at + 1) % vis.len()], cx);
            }
            return true;
        }
        "v" if overview => json!({"patch":{"tab":"Vocabulary"}}),
        "pageup" if own || b[turn].is_object() => period("prev"),
        "pagedown" if own || b[turn].is_object() => period("next"),
        "b" if overview => {
            let ids = app
                .store
                .books
                .iter()
                .filter(|b| b.lang == app.progress.lang && b.last_read.is_some())
                .map(|b| b.id.clone())
                .collect::<Vec<_>>();
            let now = q("ov_book");
            let next = ids.iter().position(|id| now == *id).map_or(0, |i| i + 1);
            json!({"patch":{"ov_book":ids.get(next),"ov_at":null}})
        }
        "w" if overview => json!({"patch":{"ov_weekly":q("ov_weekly")!=true,"ov_at":null}}),
        "t" if overview => {
            let table = if tab == "Dates" {
                q("ov_table") != false
            } else {
                q("ov_table") == true
            };
            json!({"patch":{"ov_table":!table}})
        }
        "d" if overview => json!({"patch":{"tab":"Filters","draft_range":"custom"}}),
        "r" if overview => {
            json!({"patch":{"ov_range":null,"ov_back":null,"ov_from":null,"ov_to":null,"ov_book":null,"ov_weekly":null,"ov_listening":null,"ov_at":null,"ov_active":null,"ov_table":null}})
        }
        _ => {
            if b.is_object() && vocabulary::board_key(app, key, window, cx) {
                return true;
            }
            return vocabulary::key(app, key, window, cx);
        }
    };
    if send["patch"].is_object() {
        activate(app, &send, cx)
    }
    if key == "/" {
        app.progress.vocab.type_in = Some("find")
    }
    cx.notify();
    true
}
fn row() -> Div {
    div().flex().flex_wrap().items_center().gap(px(8.))
}
fn btn(
    id: impl Into<gpui::ElementId>,
    label: impl Into<SharedString>,
    active: bool,
    th: &YeduTheme,
) -> Stateful<Div> {
    compact_button(id, label, None, None, active, false, th)
}

/// The places of Progress. The section being read is open.
fn rail(p: &ProgressState, th: &YeduTheme, cx: &mut Context<YeduApp>) -> Stateful<Div> {
    let here = directory::resolve(vocabulary::tab(p), p.lang);
    let line = |id: String, i: Icon, label: &'static str, on: bool, th: &YeduTheme| {
        div()
            .id(SharedString::from(id))
            .h(th.sz(39.))
            .px(px(14.))
            .rounded(px(8.))
            .flex()
            .flex_none()
            .items_center()
            .gap(px(12.))
            .cursor_pointer()
            .text_size(th.sz(15.))
            .font_weight(FontWeight::MEDIUM)
            .when(on, |d| {
                d.bg(mix(th.mauve, th.mantle, 0.18))
                    .text_color(th.mauve_ink)
            })
            .when(!on, |d| d.hover(|s| s.bg(th.hover_fill)))
            .child(icon(
                i,
                18.,
                false,
                if on { th.mauve_ink } else { th.subtext1 },
            ))
            .child(div().flex_1().child(label))
    };
    let mut list = div()
        .id("pr-rail-list")
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .gap(px(5.));
    for s in directory::SECTIONS.iter().filter(|s| s.id != "data") {
        let places = directory::PLACES
            .iter()
            .filter(|q| q.section() == s && q.listed && q.applies(p.lang))
            .collect::<Vec<_>>();
        let on = here.section() == s;
        let many = places.len() > 1;
        let first = places[0].tab;
        list = list.child(
            line(
                format!("pr-rail-{}", s.id),
                Icon::named(s.icon),
                s.label,
                on,
                th,
            )
            .when(many, |d| {
                d.child(icon(
                    if on { Icon::Expand } else { Icon::Next },
                    13.,
                    false,
                    if on { th.mauve_ink } else { th.subtext1 },
                ))
            })
            .on_click(cx.listener(move |a, _, _, cx| go(a, first, cx))),
        );
        if !(on && many) {
            continue;
        }
        let mut inner = div().relative().flex().flex_col().child(
            div()
                .absolute()
                .left(th.sz(22.))
                .top_0()
                .bottom_0()
                .w(px(1.))
                .bg(th.surface1),
        );
        for q in places {
            let tab = q.tab;
            let on = q.tab == here.tab;
            inner = inner.child(
                div()
                    .id(SharedString::from(format!("pr-rail-{}", q.route)))
                    .relative()
                    .h(th.sz(32.))
                    .pl(th.sz(41.))
                    .flex()
                    .items_center()
                    .rounded(px(7.))
                    .cursor_pointer()
                    .text_size(th.sz(13.5))
                    .text_color(if on { th.mauve_ink } else { th.muted })
                    .when(on, |d| {
                        d.font_weight(FontWeight::MEDIUM).child(
                            div()
                                .absolute()
                                .left(th.sz(19.5))
                                .size(px(6.))
                                .rounded_full()
                                .bg(th.mauve),
                        )
                    })
                    .hover(|s| s.text_color(th.text))
                    .child(q.label(p.lang))
                    .on_click(cx.listener(move |a, _, _, cx| go(a, tab, cx))),
            )
        }
        list = list.child(inner)
    }
    let data = here.section().id == "data";
    div()
        .id("pr-rail")
        .w(th.sz(214.))
        .h_full()
        .flex_none()
        .bg(th.mantle)
        .px(px(13.))
        .pt(px(26.))
        .pb(px(16.))
        .flex()
        .flex_col()
        .child(
            div()
                .px(px(11.))
                .pb(px(17.))
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(th.sz(22.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("Progress"),
                )
                .child(
                    div()
                        .id("pr-find")
                        .p(px(5.))
                        .rounded(px(7.))
                        .cursor_pointer()
                        .hover(|s| s.bg(th.hover_fill))
                        .tooltip(tip("Find a report ( / )", th.dark))
                        .child(icon(Icon::Find, 17., false, th.subtext1))
                        .on_click(cx.listener(|a, _, _, cx| {
                            go(a, "Explore", cx);
                            a.progress.vocab.type_in = Some("find")
                        })),
                ),
        )
        .child(list)
        .child(div().h(px(1.)).mx(px(7.)).my(px(12.)).bg(th.surface0))
        .child(
            line(
                "pr-rail-data".into(),
                Icon::Private,
                "Data & privacy",
                data,
                th,
            )
            .on_click(cx.listener(|a, _, _, cx| go(a, "Privacy", cx))),
        )
}
/// The rail as a list of choices, where there is no room beside the page.
fn compact(p: &ProgressState, th: &YeduTheme, window: &Window, cx: &mut Context<YeduApp>) -> Div {
    let here = directory::resolve(vocabulary::tab(p), p.lang);
    let mut bar = div()
        .flex()
        .flex_none()
        .items_center()
        .justify_between()
        .px(px(16.))
        .py(px(8.))
        .bg(th.mantle)
        .border_b_1()
        .border_color(th.surface0);
    let open = p.vocab.menu == "places";
    let mut holder = div().relative().child(
        div()
            .id("pr-places")
            .flex()
            .items_center()
            .gap(px(9.))
            .px(px(10.))
            .py(px(6.))
            .rounded(px(8.))
            .cursor_pointer()
            .hover(|s| s.bg(th.hover_fill))
            .text_size(th.sz(15.))
            .font_weight(FontWeight::MEDIUM)
            .child(icon(Icon::List, 18., false, th.subtext1))
            .child(if here.section().label == here.label(p.lang) {
                here.label(p.lang).to_owned()
            } else {
                format!("{} · {}", here.section().label, here.label(p.lang))
            })
            .child(icon(Icon::Expand, 13., false, th.subtext1))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(|a, _, _, cx| {
                let m = &mut a.progress.vocab.menu;
                *m = if m == "places" {
                    String::new()
                } else {
                    "places".into()
                };
                cx.notify()
            })),
    );
    if open {
        let vp_h = f32::from(window.viewport_size().height);
        let pop_max_h = (400.0 * th.ui_scale).min((vp_h - 150.0 * th.ui_scale).max(160.0));
        let mut list = popover_surface(th)
            .id("pr-places-list")
            .absolute()
            .top(th.sz(38.))
            .left_0()
            .w(th.sz(250.))
            .max_h(px(pop_max_h))
            .overflow_y_scroll()
            .occlude()
            .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
            .on_mouse_down_out(cx.listener(|a, _, _, cx| {
                a.progress.vocab.menu.clear();
                cx.notify()
            }));
        for s in &directory::SECTIONS {
            let places = directory::PLACES
                .iter()
                .filter(|q| q.section() == s && q.listed && q.applies(p.lang));
            if !matches!(s.id, "overview" | "data") {
                list = list.child(
                    div()
                        .px(px(10.))
                        .pt(px(9.))
                        .pb(px(3.))
                        .text_size(th.sz(12.))
                        .text_color(th.muted)
                        .child(s.label),
                )
            }
            for q in places {
                let tab = q.tab;
                list = list.child(
                    menu_row(
                        SharedString::from(format!("pr-place-{}", q.route)),
                        q.label(p.lang),
                        Some(if q.tab == here.tab {
                            Icon::Confirm
                        } else {
                            Icon::named(q.icon)
                        }),
                        None,
                        th,
                    )
                    .on_click(cx.listener(move |a, _, _, cx| {
                        a.progress.vocab.menu.clear();
                        go(a, tab, cx)
                    })),
                )
            }
        }
        holder = holder.child(deferred(list).with_priority(4))
    }
    bar = bar.child(holder).child(
        div()
            .id("pr-find-small")
            .p(px(7.))
            .rounded(px(7.))
            .cursor_pointer()
            .hover(|s| s.bg(th.hover_fill))
            .tooltip(tip("Find a report ( / )", th.dark))
            .child(icon(Icon::Find, 17., false, th.subtext1))
            .on_click(cx.listener(|a, _, _, cx| {
                a.progress.vocab.type_in = Some("find");
                go(a, "Explore", cx);
            })),
    );
    bar
}

pub fn render(app: &mut YeduApp, window: &mut Window, cx: &mut Context<YeduApp>) -> Stateful<Div> {
    goals::refresh(app, cx);
    vocabulary::keep_fresh(app, cx);
    if let Some(f) = app
        .progress
        .vocab
        .type_in
        .and_then(|k| app.progress.vocab.inputs.get(k))
    {
        f.read(cx).focus(window);
        app.progress.vocab.type_in = None
    }
    let th = &app.theme();
    let p = &app.progress;
    let full = f32::from(window.viewport_size().width);
    let beside = full >= 900. * th.ui_scale;
    let room = if beside {
        full - f32::from(th.sz(214.))
    } else {
        full
    };
    let page = vocabulary::panel(app, room, th, window, cx);
    let content = div().flex_1().min_w_0().min_h_0().h_full().child(page);
    div()
        .id("progress")
        .size_full()
        .flex_1()
        .min_h_0()
        .flex()
        .bg(th.base)
        .text_color(th.text)
        .map(|d| {
            if beside {
                d.child(rail(p, th, cx)).child(content)
            } else {
                d.flex_col()
                    .child(compact(p, th, window, cx))
                    .child(content)
            }
        })
}

//! The window that brings cards here, step by step.

use super::edit::app_theme;
use super::parts::{
    EDGE, behind_modal, body, dialog, foot, head, info, kicker, list, named, option, row, rows,
    small, switch, tick, wrong,
};
use crate::components::{
    ButtonVariant, button, icon_button, pill_badge, progress_bar, segmented_item, segmented_track,
};
use crate::icons::{Icon, icon};
use crate::review_import::{ImportEvent, ImportWindow, Page};
use crate::theme::YeduTheme;
use gpui::{
    Context, CursorStyle, Div, ExternalPaths, FontWeight, SharedString, Stateful, Window, div,
    prelude::*, px, rems,
};
use hanstat_review::bring::{Finished, Progress, ROLES, Sign, Step, count, many, role_name, size};
use hanstat_review::own::Own;
use hanstat_review::table::{targets, why};
use std::collections::HashSet;

const WIDE: f32 = 1060.0;
const SOURCE: f32 = 760.0;
const NARROW: f32 = 640.0;

type Cx<'a> = Context<'a, ImportWindow>;

impl Render for ImportWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Cx) -> impl IntoElement {
        self.prepare(window, cx);
        let th = app_theme(window, cx);
        let shown = match self.page.clone() {
            Page::Source => source(self, &th, window, cx),
            Page::Reading(what) => reading(what, &th, window, cx),
            Page::Choose => choose(self, &th, window, cx),
            Page::Fields => fields(self, &th, window, cx),
            Page::Table => table(self, &th, window, cx),
            Page::Running(p) => running(&p, &th, window, cx),
            Page::Report(f) => report(self, &f, &th, window, cx),
            Page::Look(f, at) => look(self, &f, at, &th, window, cx),
        };
        let root = div()
            .id("card-import")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .on_drop(cx.listener(|w, files: &ExternalPaths, _, cx| {
                cx.stop_propagation();
                w.dropped(files.paths(), cx);
            }));
        behind_modal(
            root,
            shown,
            crate::app::ResizableModal::Active(crate::app::ActiveModal::CardImport),
            &th,
            window,
            cx,
            |w, cx| w.close(cx),
        )
    }
}

fn close(w: &mut ImportWindow, cx: &mut Cx) {
    w.close(cx);
}

fn plain(
    id: &'static str,
    label: impl Into<SharedString>,
    glyph: Option<Icon>,
    look: ButtonVariant,
    off: bool,
    th: &YeduTheme,
) -> Stateful<Div> {
    button(id, label, glyph, look, off, th)
        .h(th.sz(36.0))
        .px(th.sz(16.0))
}

fn back(th: &YeduTheme, cx: &mut Cx) -> Stateful<Div> {
    plain(
        "import-back",
        "Back",
        Some(Icon::Back),
        ButtonVariant::Secondary,
        false,
        th,
    )
    .on_click(cx.listener(|w, _, _, cx| w.back(false, cx)))
}

// ---------------------------------------------------------------- source

fn source(w: &ImportWindow, th: &YeduTheme, window: &Window, cx: &mut Cx) -> Div {
    let line = |id: SharedString, first: bool, glyph: Icon, name: &'static str, below: String| {
        row(id, first, th)
            .py(th.sz(11.0))
            .gap(th.sz(16.0))
            .child(icon(glyph, 20.0, false, th.mauve_ink))
            .child(named(name, below, th))
    };
    let go = |id: SharedString, label: &'static str| {
        button(id, label, None, ButtonVariant::Secondary, false, th).h(th.sz(36.0))
    };
    let mut from = rows(th);
    for (i, p) in w.profiles.iter().enumerate() {
        let id = SharedString::from(format!("import-profile-{i}"));
        from = from.child(
            line(
                format!("import-from-{i}").into(),
                i == 0,
                Icon::Decks,
                "Anki on this computer",
                p.about.clone(),
            )
            .child(go(id, "Choose").on_click(cx.listener(move |w, _, _, cx| {
                w.open_profile(i, cx);
            }))),
        );
    }
    let first = w.profiles.is_empty();
    from = from
        .child(
            line(
                "import-from-file".into(),
                first,
                Icon::Import,
                "A file from Anki",
                ".apkg or .colpkg, or drop it here".into(),
            )
            .child(
                go("import-file".into(), "Open…")
                    .on_click(cx.listener(|w, _, _, cx| w.choose_file(false, cx))),
            ),
        )
        .child(
            line(
                "import-from-table".into(),
                false,
                Icon::Table,
                "A table",
                ".csv, .tsv or .txt from any other app".into(),
            )
            .child(
                go("import-table".into(), "Open…")
                    .on_click(cx.listener(|w, _, _, cx| w.choose_file(true, cx))),
            ),
        );
    let said = w.said.clone();
    dialog(SOURCE, th)
        .child(head(
            "Import cards",
            "Nothing is changed until you have chosen what to import.",
            Some(0),
            th,
            window,
            cx,
            close,
        ))
        .child(
            body("import-source", th).pb(th.sz(24.0)).child(
                div()
                    .flex()
                    .flex_col()
                    .gap(th.sz(16.0))
                    .child(from)
                    .children(said.map(|s| wrong(s, th).text_size(rems(13.0 / 16.0))))
                    .child(info(
                        Icon::Info,
                        "夜读 reads a copy. Anki may stay open, and nothing in Anki is changed.",
                        th,
                    )),
            ),
        )
}

fn reading(what: String, th: &YeduTheme, window: &Window, cx: &mut Cx) -> Div {
    dialog(SOURCE, th)
        .child(head(
            "Import cards",
            "Nothing is changed until you have chosen what to import.",
            Some(0),
            th,
            window,
            cx,
            close,
        ))
        .child(
            div()
                .h(th.sz(150.0))
                .flex()
                .items_center()
                .justify_center()
                .gap(th.sz(10.0))
                .text_color(th.subtext1)
                .child(icon(Icon::InProgress, 18.0, false, th.mauve_ink))
                .child(what),
        )
        .child(foot("", th).child(back(th, cx)))
}

// ---------------------------------------------------------------- choose

/// Two columns, or one below the other.
fn columns(left: Div, right: Div, th: &YeduTheme, window: &Window) -> Div {
    let wide = window.viewport_size().width > th.sz(860.0);
    let out = div().w_full().flex().gap(th.sz(32.0));
    if wide {
        out.items_start()
            .child(left.flex_1().min_w_0())
            .child(right.flex_1().min_w_0())
    } else {
        out.flex_col().child(left).child(right)
    }
}

fn choose(w: &ImportWindow, th: &YeduTheme, window: &Window, cx: &mut Cx) -> Div {
    let Some(opened) = w.opened.clone() else {
        return div();
    };
    let totals = w.totals();
    let mut decks = rows(th);
    for (i, (d, (name, depth))) in opened
        .found
        .decks
        .iter()
        .zip(opened.deck_names())
        .enumerate()
    {
        let (id, on) = (d.id, w.choice.decks.contains(&d.id));
        decks = decks.child(
            row(("import-deck", i), i == 0, th)
                .pl(th.sz(14.0 + 20.0 * depth.min(6) as f32))
                .cursor(CursorStyle::PointingHand)
                .hover(|s| s.bg(th.hover_fill))
                .on_click(cx.listener(move |w, _, _, cx| w.toggle_deck(id, cx)))
                .child(tick(on, th))
                .child(named(name, "", th))
                .child(small(count(d.cards, "card"), th).flex_none()),
        );
    }
    let schedule = option(
        "Keep schedule and history",
        format!(
            "{}. Off: all cards start as new.",
            count(totals.reviews, "review")
        ),
        switch("import-schedule", w.choice.schedule, th, cx, |w, cx| {
            w.choice.schedule = !w.choice.schedule;
            cx.notify();
        }),
        th,
    );
    let media = (opened.found.media > 0).then(|| {
        option(
            "Pictures and audio",
            format!(
                "{}, {}",
                count(totals.media, "file"),
                size(totals.media_size)
            ),
            switch("import-media", w.choice.media, th, cx, |w, cx| {
                w.choice.media = !w.choice.media;
                cx.notify();
            }),
            th,
        )
    });
    let left = div()
        .flex()
        .flex_col()
        .gap(th.sz(9.0))
        .child(kicker("DECKS", th))
        .child(decks)
        .child(schedule.pt(th.sz(14.0)))
        .children(media);
    let mut styles = rows(th);
    for (i, k) in opened.kinds.iter().enumerate() {
        let known = k.known || w.choice.roles.contains_key(&k.kind);
        let pill = if known {
            pill_badge("Recognised", th.green, th.green_ink, th.dark)
        } else {
            pill_badge("Check fields", th.yellow, th.yellow_ink, th.dark)
        };
        styles = styles.child(
            row(("import-kind", i), i == 0, th)
                .cursor(CursorStyle::PointingHand)
                .hover(|s| s.bg(th.hover_fill))
                .on_click(cx.listener(move |w, _, _, cx| w.check_fields(i, cx)))
                .child(named(k.name.clone(), count(k.notes, "note"), th))
                .child(pill)
                .child(icon(Icon::Next, 13.0, false, th.subtext1)),
        );
    }
    let right = div()
        .flex()
        .flex_col()
        .gap(th.sz(9.0))
        .child(kicker("CARD STYLES", th))
        .child(styles)
        .child(
            div().pt(th.sz(8.0)).child(info(
                Icon::Theme,
                "Cards are shown in your 夜读 theme. The original styling is kept only for exporting back to Anki.",
                th,
            )),
        );
    let said = match &w.said {
        Some(s) => wrong(s.clone(), th),
        None => div().child("A backup of your 夜读 cards is made first."),
    };
    let label = format!("Import {}", count(totals.cards, "card"));
    let none = totals.cards == 0;
    let go = plain("import-go", label, None, ButtonVariant::Primary, none, th);
    dialog(WIDE, th)
        .child(head(
            "Import from Anki",
            format!("{} · nothing in Anki is changed", opened.from),
            Some(1),
            th,
            window,
            cx,
            close,
        ))
        .child(body("import-choose", th).child(columns(left, right, th, window)))
        .child(
            foot(said, th)
                .child(back(th, cx))
                .child(go.when(!none, |b| {
                    b.on_click(cx.listener(|w, _, _, cx| w.begin(cx)))
                })),
        )
}

// ---------------------------------------------------------------- fields

/// A field or column, and what it is.
fn role_row(
    i: usize,
    name: String,
    example: String,
    list: Option<Div>,
    th: &YeduTheme,
) -> Stateful<Div> {
    let example = if example.is_empty() {
        "—".into()
    } else {
        example
    };
    let shut = list.is_none();
    div()
        .id(("import-field", i))
        .w_full()
        .flex()
        .items_center()
        .gap(th.sz(12.0))
        .child(named(name, example, th))
        .when(!shut, |d| {
            d.child(icon(Icon::Next, 12.0, false, th.subtext1))
        })
        .children(list.map(|l| div().w(th.sz(250.0)).flex_none().child(l)))
}

fn preview(w: &ImportWindow, th: &YeduTheme, window: &Window, cx: &mut Cx) -> Div {
    let p = &w.preview;
    let side = |id: &'static str, label: &'static str, answered: bool| {
        segmented_item(id, label, p.answered == answered, th)
    };
    let question = side("import-question", "Question", false)
        .on_click(cx.listener(|w, _, _, cx| w.show_side(false, cx)));
    let answer = side("import-answer", "Answer", true)
        .on_click(cx.listener(|w, _, _, cx| w.show_side(true, cx)));
    let bar = div()
        .w_full()
        .flex()
        .items_center()
        .gap(th.sz(6.0))
        .child(div().flex_1().child(kicker("PREVIEW", th)))
        .child(segmented_track(th).child(question).child(answer))
        .child(
            icon_button("import-previous", Icon::Previous, false, None, th)
                .on_click(cx.listener(|w, _, _, cx| w.turn_card(-1, cx))),
        )
        .child(small(
            format!(
                "{} / {}",
                many(u64::from(p.at) + 1),
                many(u64::from(p.of.max(1)))
            ),
            th,
        ))
        .child(
            icon_button("import-next", Icon::Next, false, None, th)
                .on_click(cx.listener(|w, _, _, cx| w.turn_card(1, cx))),
        );
    // As wide as its column.
    let room = f32::from(window.viewport_size().width) - 48.0 * th.ui_scale;
    let room = room.min(WIDE * th.ui_scale) - 2.0 * EDGE * th.ui_scale;
    let two = window.viewport_size().width > th.sz(860.0);
    let column = if two {
        (room - 32.0 * th.ui_scale) / 2.0
    } else {
        room
    };
    let width = column - 2.0 * 14.0 * th.ui_scale - 2.0;
    p.card.update(cx, |v, cx| v.set_width(width, cx));
    let shown = match &p.problem {
        Some(e) => wrong(e.clone(), th),
        None => div().w_full().child(p.card.clone()),
    };
    div()
        .w_full()
        .p(th.sz(14.0))
        .rounded(px(12.0))
        .bg(th.crust)
        .border_1()
        .border_color(th.card_border)
        .flex()
        .flex_col()
        .gap(th.sz(12.0))
        .child(bar)
        .child(
            div()
                .id("import-card")
                .w_full()
                .min_h(th.sz(180.0))
                .max_h(th.sz(470.0))
                .overflow_y_scroll()
                .child(shown),
        )
}

fn fields(w: &mut ImportWindow, th: &YeduTheme, window: &Window, cx: &mut Cx) -> Div {
    let Some(check) = &w.check else { return div() };
    let f = &check.fields;
    let mut left = div().flex().flex_col().gap(th.sz(8.0));
    if f.cloze {
        left = left.child(info(
            Icon::Info,
            "These cards have a cloze. They ask as they do in Anki, so there is nothing to choose.",
            th,
        ));
    }
    for (i, field) in f.fields.iter().enumerate() {
        let key = SharedString::from(format!("import-role-{i}"));
        let role = check.roles[i];
        let chooser = (!f.cloze).then(|| {
            let options = ROLES.iter().map(|r| (r.1.into(), r.0 == role)).collect();
            let open = w.list.as_ref() == Some(&key);
            list(
                key,
                open,
                role_name(role),
                options,
                th,
                cx,
                move |w, n, cx| {
                    w.set_role(i, ROLES[n].0, cx);
                },
            )
        });
        left = left.child(role_row(
            i,
            field.name.clone(),
            field.example.clone(),
            chooser,
            th,
        ));
    }
    let title = format!("Check fields: {}", f.name);
    let about = format!(
        "夜读 guessed these from {}. Change any that are wrong; the preview follows.",
        count(f.notes, "note")
    );
    let (cloze, guessed) = (f.cloze, check.roles == f.guess);
    let report_text = {
        let names: Vec<&str> = f.fields.iter().map(|fld| fld.name.as_str()).collect();
        format!(
            "Note type: {}\nCloze: {}\nFields ({}): {}",
            f.name,
            f.cloze,
            names.len(),
            names.join(", ")
        )
    };
    let again = div()
        .flex()
        .items_center()
        .gap(px(6.0))
        .when(!cloze, |d| {
            d.child(
                plain(
                    "import-guess",
                    "Use the guess again",
                    Some(Icon::Refresh),
                    ButtonVariant::Ghost,
                    guessed,
                    th,
                )
                .on_click(cx.listener(|w, _, _, cx| w.guess_again(cx))),
            )
        })
        .child(
            plain(
                "import-report-fields",
                "Report",
                Some(Icon::Copy),
                ButtonVariant::Ghost,
                false,
                th,
            )
            .tooltip(crate::components::tip(
                "Copy field names only (never card content)",
                th.dark,
            ))
            .on_click(cx.listener(move |w, _, _, cx| {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(report_text.clone()));
                w.said = Some("Copied field names (no card content) to clipboard.".into());
                cx.notify();
            })),
        );
    let right = div().child(preview(w, th, window, cx));
    dialog(WIDE, th)
        .child(head(title, about, None, th, window, cx, close))
        .child(body("import-fields", th).child(columns(left, right, th, window)))
        .child(
            foot(again, th)
                .child(
                    plain(
                        "import-cancel",
                        "Cancel",
                        None,
                        ButtonVariant::Secondary,
                        false,
                        th,
                    )
                    .on_click(cx.listener(|w, _, _, cx| w.back(false, cx))),
                )
                .when(!cloze, |d| {
                    d.child(
                        plain(
                            "import-use",
                            "Use these fields",
                            None,
                            ButtonVariant::Primary,
                            false,
                            th,
                        )
                        .on_click(cx.listener(|w, _, _, cx| w.use_fields(cx))),
                    )
                }),
        )
}

// ----------------------------------------------------------------- table

fn table(w: &mut ImportWindow, th: &YeduTheme, window: &Window, cx: &mut Cx) -> Div {
    let Some(table) = w.table.clone() else {
        return div();
    };
    let shape = w.shape.clone();
    let mut kinds = segmented_track(th);
    for (own, label) in [
        (Own::Word, "Word"),
        (Own::Write, "Writing"),
        (Own::Sides, "Front and back"),
        (Own::Gaps, "Cloze"),
    ] {
        kinds = kinds.child(
            segmented_item(label, label, shape.own == own, th)
                .on_click(cx.listener(move |w, _, _, cx| w.set_own(own, cx))),
        );
    }
    let key = SharedString::from("import-table-deck");
    let new = format!("New deck “{}”", shape.deck_name);
    let here = |id: i64| w.decks.iter().find(|d| d.id == id).map(|d| d.path.clone());
    let chosen = shape.deck.and_then(here).unwrap_or(shape.deck_name.clone());
    let ids: Vec<i64> = w.decks.iter().map(|d| d.id).collect();
    let mut options = vec![(SharedString::from(new), shape.deck.is_none())];
    let decks = w.decks.iter();
    options.extend(decks.map(|d| (d.path.clone().into(), shape.deck == Some(d.id))));
    let open = w.list.as_ref() == Some(&key);
    let deck = list(key, open, chosen, options, th, cx, move |w, n, cx| {
        w.set_deck(n.checked_sub(1).map(|n| ids[n]), cx);
    });
    let mut left = div()
        .flex()
        .flex_col()
        .child(option("Kind of card", "", kinds, th).pt(px(0.0)))
        .child(option("Deck", "", deck.w(th.sz(220.0)), th))
        .child(option(
            "First row is a heading",
            "",
            switch("import-head", shape.head, th, cx, |w, cx| w.flip_head(cx)),
            th,
        ))
        .child(
            div()
                .pt(th.sz(14.0))
                .pb(th.sz(8.0))
                .child(kicker("COLUMNS", th)),
        );
    let places = targets(shape.own);
    let mut list_of = div().flex().flex_col().gap(th.sz(8.0));
    for (i, to) in shape.columns.iter().enumerate() {
        let (name, example) = table.column(i, shape.head);
        let key = SharedString::from(format!("import-column-{i}"));
        let open = w.list.as_ref() == Some(&key);
        let label = places
            .iter()
            .find(|p| p.0 == *to)
            .map_or("Not used", |p| p.1);
        let options = places.iter().map(|p| (p.1.into(), p.0 == *to)).collect();
        let places = places.clone();
        let chooser = list(key, open, label, options, th, cx, move |w, n, cx| {
            w.set_column(i, places[n].0, cx);
        });
        list_of = list_of.child(role_row(i, name, example, Some(chooser), th));
    }
    left = left.child(list_of);
    let (good, bad) = w.counts;
    let said = match (&w.said, bad) {
        (Some(s), _) => wrong(s.clone(), th),
        (_, 0) => div().child("A backup of your 夜读 cards is made first."),
        (_, n) => div().child(format!(
            "{} left out: {}.",
            match n {
                1 => "1 row is".into(),
                n => format!("{} rows are", many(n.into())),
            },
            why(shape.own)
        )),
    };
    let label = format!("Import {}", count(good, "card"));
    let go = plain(
        "import-go",
        label,
        None,
        ButtonVariant::Primary,
        good == 0,
        th,
    );
    let about = format!(
        "{} · {} · {}",
        table.name,
        count(table.len(shape.head) as u32, "row"),
        count(table.columns as u32, "column")
    );
    let right = div().child(preview(w, th, window, cx));
    dialog(WIDE, th)
        .child(head(
            "Import a table",
            about,
            Some(1),
            th,
            window,
            cx,
            close,
        ))
        .child(body("import-table", th).child(columns(left, right, th, window)))
        .child(
            foot(said, th)
                .child(back(th, cx))
                .child(go.when(good > 0, |b| {
                    b.on_click(cx.listener(|w, _, _, cx| w.begin(cx)))
                })),
        )
}

// ------------------------------------------------------------------- run

fn running(p: &Progress, th: &YeduTheme, window: &Window, cx: &mut Cx) -> Div {
    let mut steps = div().flex().flex_col().gap(th.sz(9.0)).pt(th.sz(8.0));
    for (step, text) in &p.steps {
        let (glyph, color) = match step {
            Step::Done => (Icon::Complete, th.green_ink),
            Step::Now => (Icon::InProgress, th.mauve_ink),
            Step::Later => (Icon::Pending, th.overlay0),
        };
        steps = steps.child(
            div()
                .flex()
                .items_center()
                .gap(th.sz(10.0))
                .text_size(rems(14.0 / 16.0))
                .when(*step == Step::Later, |d| d.text_color(th.muted))
                .child(icon(glyph, 17.0, false, color))
                .child(text.clone()),
        );
    }
    dialog(NARROW, th)
        .child(head(
            p.title.clone(),
            p.text.clone(),
            Some(2),
            th,
            window,
            cx,
            close,
        ))
        .child(
            body("import-running", th).child(
                div()
                    .flex()
                    .flex_col()
                    .gap(th.sz(9.0))
                    .child(progress_bar(p.part, 6.0, th.mauve, th.mauve, th))
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .min_h(th.sz(20.0))
                            .child(small(p.counted.clone(), th))
                            .child(small(p.left.clone(), th)),
                    )
                    .child(steps)
                    .child(div().pt(th.sz(8.0)).child(info(
                        Icon::Info,
                        "You can close this window and read on. It goes on in the background.",
                        th,
                    ))),
            ),
        )
        .child(
            foot("", th)
                .child(
                    plain(
                        "import-stop",
                        p.stop.clone(),
                        None,
                        ButtonVariant::Secondary,
                        false,
                        th,
                    )
                    .on_click(cx.listener(|w, _, _, _| w.stop())),
                )
                .child(
                    plain(
                        "import-hide",
                        "Close",
                        None,
                        ButtonVariant::Primary,
                        false,
                        th,
                    )
                    .on_click(cx.listener(|w, _, _, cx| w.close(cx))),
                ),
        )
}

fn sign(s: Sign, th: &YeduTheme) -> gpui::AnyElement {
    let (glyph, color) = match s {
        Sign::Added => (Icon::Complete, th.green_ink),
        Sign::Updated => (Icon::Refresh, th.subtext1),
        Sign::Kept => (Icon::Edit, th.subtext1),
        Sign::LeftOut => (Icon::Warning, th.subtext1),
        Sign::Missing => (Icon::Picture, th.subtext1),
    };
    icon(glyph, 18.0, false, color).into_any_element()
}

fn report(
    w: &ImportWindow,
    f: &std::sync::Arc<Finished>,
    th: &YeduTheme,
    window: &Window,
    cx: &mut Cx,
) -> Div {
    let mut list = rows(th);
    for (i, r) in f.rows.iter().enumerate() {
        let more = !r.items.is_empty();
        let to = f.clone();
        list = list.child(
            row(("import-row", i), i == 0, th)
                .gap(th.sz(14.0))
                .child(sign(r.sign, th))
                .child(named(r.title.clone(), r.detail.clone(), th))
                .when(more, |d| {
                    d.cursor(CursorStyle::PointingHand)
                        .hover(|s| s.bg(th.hover_fill))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(th.sz(8.0))
                                .text_size(rems(13.0 / 16.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(th.mauve_ink)
                                .child("Look")
                                .child(icon(Icon::Next, 12.0, false, th.mauve_ink)),
                        )
                        .on_click(cx.listener(move |w, _, _, cx| {
                            w.page = Page::Look(to.clone(), i);
                            cx.notify();
                        }))
                }),
        );
    }
    let export = w.is_export();
    let undo = match (&w.said, w.can_undo()) {
        (Some(s), _) => wrong(s.clone(), th),
        (_, true) => div().flex().child(
            plain(
                "import-undo",
                "Undo import",
                Some(Icon::Undo),
                ButtonVariant::Ghost,
                false,
                th,
            )
            .on_click(cx.listener(|w, _, _, cx| w.undo(cx))),
        ),
        _ if w.busy => div().child("One moment…"),
        _ => div(),
    };
    let shut = plain(
        "import-close",
        "Close",
        None,
        ButtonVariant::Secondary,
        false,
        th,
    )
    .on_click(cx.listener(|w, _, _, cx| w.close(cx)));
    let mut end = foot(undo, th).child(shut);
    if export {
        end = end.child(
            plain(
                "import-folder",
                "Show in folder",
                Some(Icon::Folder),
                ButtonVariant::Primary,
                false,
                th,
            )
            .on_click(cx.listener(|w, _, _, cx| w.show_file(cx))),
        );
    } else if f.waiting > 0 && !f.undone {
        end = end.child(
            plain(
                "import-study",
                "Start review",
                Some(Icon::Play),
                ButtonVariant::Primary,
                w.busy,
                th,
            )
            .on_click(cx.listener(|_, _, _, cx| cx.emit(ImportEvent::Study))),
        );
    }
    let some = !f.rows.is_empty();
    dialog(NARROW, th)
        .child(head(
            f.title.clone(),
            f.detail.clone(),
            None,
            th,
            window,
            cx,
            close,
        ))
        .when(some, |d| d.child(body("import-report", th).child(list)))
        .child(end)
}

/// The items behind a row.
fn look(
    w: &ImportWindow,
    f: &Finished,
    at: usize,
    th: &YeduTheme,
    window: &Window,
    cx: &mut Cx,
) -> Div {
    let Some(r) = f.rows.get(at) else {
        return div();
    };
    let mut list = rows(th);
    for (i, item) in r.items.iter().enumerate() {
        let theirs = item.guid.clone().map(|guid| {
            button(
                ("import-theirs", i),
                "Use Anki’s",
                None,
                ButtonVariant::Secondary,
                w.busy,
                th,
            )
            .on_click(cx.listener(move |w, _, _, cx| {
                w.use_theirs(HashSet::from([guid.clone()]), cx);
            }))
        });
        list = list.child(
            row(("import-item", i), i == 0, th)
                .child(named(item.title.clone(), item.detail.clone(), th))
                .children(theirs),
        );
    }
    let more = (r.more > 0).then(|| small(format!("and {} more", many(r.more.into())), th));
    let all: HashSet<String> = r.items.iter().filter_map(|i| i.guid.clone()).collect();
    let said = match &w.said {
        Some(s) => wrong(s.clone(), th),
        None => div(),
    };
    let mut end = foot(said, th).child(back(th, cx));
    if all.len() > 1 {
        end = end.child(
            plain(
                "import-all-theirs",
                "Use Anki’s for all",
                None,
                ButtonVariant::Secondary,
                w.busy,
                th,
            )
            .on_click(cx.listener(move |w, _, _, cx| w.use_theirs(all.clone(), cx))),
        );
    }
    dialog(NARROW, th)
        .child(head(
            r.title.clone(),
            r.detail.clone(),
            None,
            th,
            window,
            cx,
            close,
        ))
        .child(
            body("import-look", th)
                .child(list)
                .children(more.map(|m| m.pt(th.sz(8.0)))),
        )
        .child(end)
}

//! Native Goals controls. Only the worker touches history or evaluates a goal.
use super::*;
use crate::components::progress_bar;
use hanstat::{progress_history as db, reading_stats as rs};
use serde_json::{Value, json};
mod plot;

fn text<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or_default()
}
fn list<'a>(v: &'a Value, k: &str) -> &'a [Value] {
    v[k].as_array().map(Vec::as_slice).unwrap_or_default()
}
fn preferences() -> std::path::PathBuf {
    hanstat::models::app_dir().join("goal-display.json")
}

#[derive(Default)]
pub(super) struct Panel {
    data: Value,
    requested: Option<(Revision, u64)>,
    job: bool,
    epoch: u64,
    pending_ack: Option<Value>,
    hidden: u16,
    expanded: bool,
    dismissed: bool,
    announced: String,
}
impl Panel {
    pub fn new() -> Self {
        let (expanded, dismissed) = hanstat::saver::read(&preferences())
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        Self {
            expanded,
            dismissed,
            ..Default::default()
        }
    }
    /// What the Overview shows: the pinned goal, or the next one due.
    pub fn card(&self) -> Option<&Value> {
        let id = &self.data["selected"];
        list(&self.data, "rows")
            .iter()
            .find(|r| r["id"] == *id)
            .map(|r| &r["card"])
            .filter(|c| c.is_object())
    }
    pub fn lead(&self, board: &mut Value) {
        hanstat_progress::history::lead(board, &self.data);
    }
    pub fn loading(&self) -> bool {
        self.job && self.data.is_null()
    }
    fn persist(&self) {
        let _ = hanstat::saver::write(
            &preferences(),
            serde_json::to_vec(&(self.expanded, self.dismissed)).unwrap(),
        );
    }
}

pub(super) fn key_for(app: &YeduApp) -> (Revision, u64) {
    let rev = super::revision(app);
    let ver = rev.goal_ver;
    (rev, ver)
}
pub(super) fn refresh(app: &mut YeduApp, cx: &mut Context<YeduApp>) {
    let next = key_for(app);
    let g = &mut app.progress.goals;
    if g.job || g.requested.as_ref() == Some(&next) {
        return;
    }
    if g.requested
        .as_ref()
        .is_some_and(|r| r.0.lang != next.0.lang)
    {
        g.data = Value::Null;
    }
    start(app, json!({}), cx);
}
/// What a goal is worked out from besides the recorded history.
pub(super) struct Frame {
    lang: Lang,
    day: i32,
    known: Option<usize>,
    books: Vec<(String, String, String, f32)>,
    marks: Vec<(String, Option<i32>, u64)>,
}
pub(super) fn frame(app: &YeduApp) -> Frame {
    let key = key_for(app).0;
    let lang = key.lang;
    Frame {
        lang,
        day: key.day,
        known: key.vocab,
        books: app
            .store
            .books
            .iter()
            .filter(|b| b.lang == lang)
            .map(|b| {
                let series = app
                    .store
                    .settings
                    .book_series
                    .get(&b.id)
                    .and_then(|b| b.series.clone())
                    .unwrap_or_default();
                (b.id.clone(), b.title.clone(), series, b.progress)
            })
            .collect(),
        marks: app
            .store
            .known
            .read
            .iter()
            .filter(|m| m.lang() == lang)
            .map(|m| (m.id.clone(), m.finished, m.read))
            .collect(),
    }
}
impl Frame {
    /// Ask a goal page, on the worker.
    pub fn ask(
        self,
        page: Value,
        source: vocabulary::Source,
        shelf: &mut Option<vocabulary::SharedShelf>,
    ) -> hanstat_progress::history::Result<Value> {
        self.send(json!({"page":page}), source, shelf)
    }
    fn send(
        self,
        mut cmd: Value,
        source: vocabulary::Source,
        shelf: &mut Option<vocabulary::SharedShelf>,
    ) -> hanstat_progress::history::Result<Value> {
        db::flush();
        let Self {
            lang,
            day,
            known,
            books,
            marks,
        } = self;
        let mut finished = rs::with(|s| {
            let mut out = BTreeMap::new();
            for (id, b) in &s.books {
                if b.lang == lang
                    && let Some(t) = b.finished
                {
                    out.insert(id.clone(), rs::day_of(t, &s.settings));
                }
            }
            for (id, end, stamp) in marks {
                if let Some(day) =
                    end.or_else(|| (stamp > 0).then(|| rs::day_of(stamp, &s.settings)))
                {
                    out.entry(id)
                        .and_modify(|d| *d = (*d).min(day))
                        .or_insert(day);
                }
            }
            out
        });
        let mut catalog = books.into_iter().map(|(id, title, series, read)| {
            json!({"id":id,"title":title,"series":series,"read":read,"finished":finished.remove(&id)})
        }).collect::<Vec<_>>();
        catalog.extend(
            finished
                .into_iter()
                .map(|(id, day)| json!({"id":id,"finished":day})),
        );
        cmd["op"] = json!("goals");
        cmd["lang"] = json!(lang.tag());
        cmd["today"] = json!(day);
        cmd["clock"] = db::stamp();
        cmd["known"] = json!(known);
        cmd["catalog"] = json!(catalog);
        cmd["unavailable"] = json!(rs::problem().is_some() || db::error().is_some());
        vocabulary::request_with(cmd, source, shelf)
    }
}
/// The goals a page worked out are the ones Home and the Overview show.
pub(super) fn took(g: &mut Panel, data: Value, changed: bool, key: (Revision, u64)) {
    g.epoch = g.epoch.wrapping_add(1);
    g.requested = Some(key);
    g.data = data;
    if changed {
        g.dismissed = false;
        g.persist()
    }
}
fn start(app: &mut YeduApp, cmd: Value, cx: &mut Context<YeduApp>) {
    if app.progress.goals.job {
        if cmd["action"] == "ack" {
            app.progress.goals.pending_ack = Some(cmd);
        }
        return;
    }
    let key = key_for(app);
    let lang = key.0.lang;
    let frame = frame(app);
    let g = &mut app.progress.goals;
    g.job = true;
    g.epoch = g.epoch.wrapping_add(1);
    let my_epoch = g.epoch;
    g.requested = Some(key);
    let (shelf_key, source) = vocabulary::shelf_source(app, lang);
    let task = cx.background_executor().spawn(async move {
        let mut shelf = None;
        let result = vocabulary::apart(|| frame.send(cmd, source, &mut shelf));
        (result, shelf)
    });
    cx.spawn(async move |this, cx| {
        let (result, shelf) = task.await;
        let _ = this.update(cx, |app, cx| {
            if let Some(s) = shelf {
                app.progress.shelf = Some((shelf_key, s))
            }
            let g = &mut app.progress.goals;
            g.job = false;
            let next_ack = g.pending_ack.take();
            if app.library_lang == lang && g.epoch == my_epoch {
                match result {
                    Ok(data) => {
                        g.data = data;
                        vocabulary::lead(app)
                    }
                    Err(e) => eprintln!("Goals: {e}"),
                }
            }
            if let Some(ack) = next_ack {
                start(app, ack, cx);
            }
            cx.notify();
        });
    })
    .detach();
    cx.notify();
}

use std::collections::BTreeMap;
/// A goal to finish one book. It is saved from its own page.
pub fn book(app: &mut YeduApp, id: String, lang: Lang, cx: &mut Context<YeduApp>) {
    let title = app
        .store
        .books
        .iter()
        .find(|b| b.id == id)
        .map(|b| b.title.clone());
    let end = hanstat_stats::stats::format_ymd(today() + 29);
    vocabulary::show(
        app,
        lang,
        json!({"tab":"Goal","g_new":true,"g_metric":"Book","g_scope":"book","g_life":true,
            "g_books":[id],"g_label":title,"g_end":end,"g_heading":"Finish a book"}),
        cx,
    )
}
pub(super) fn key(app: &mut YeduApp, key: &str, cx: &mut Context<YeduApp>) -> bool {
    let here = PAGES.contains(&vocabulary::tab(&app.progress));
    match key {
        "g" => super::go(app, if here { "Overview" } else { "Goals" }, cx),
        "n" if here => super::go(app, "New goal", cx),
        _ => return false,
    }
    true
}
/// The places of the goals section.
pub(super) const PAGES: [&str; 8] = [
    "Goals",
    "Goal detail",
    "New goal",
    "Goal",
    "Schedules",
    "Milestones",
    "Combined goals",
    "Try schedule",
];
/// The goal on Home.
fn summary(r: &Value, g: &Panel, th: &YeduTheme, cx: &mut Context<YeduApp>) -> Div {
    let expanded = g.expanded;
    let label = &r["labels"];
    // The same words and share as in Progress.
    let c = &r["card"];
    let mut group = card(th)
        .p(px(18.))
        .flex()
        .flex_col()
        .gap(px(9.))
        .w_full()
        .flex_shrink_0();
    let title = row().justify_between().child(
        div()
            .text_size(th.sz(17.))
            .font_weight(FontWeight::SEMIBOLD)
            .child(format!(
                "{}{}",
                if r["pinned"] == true {
                    "Pinned · "
                } else {
                    ""
                },
                text(c, "title")
            )),
    );
    group = group
        .child(title)
        .child(
            div()
                .text_size(th.sz(23.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(match text(c, "percent") {
                    "" => text(c, "value").to_owned(),
                    p => format!("{} · {p}", text(c, "value")),
                }),
        )
        .child(progress_bar(
            c["n"].as_f64().unwrap_or(0.) as f32,
            6.,
            th.peach,
            th.mauve,
            th,
        ))
        .child(
            row()
                .justify_between()
                .child(
                    div().text_color(th.teal_ink).child(
                        [text(c, "left"), text(c, "advice")]
                            .into_iter()
                            .filter(|s| !s.is_empty())
                            .collect::<Vec<_>>()
                            .join(" · "),
                    ),
                )
                .child(
                    div()
                        .text_color(th.muted)
                        .child(text(label, "detail").to_owned()),
                ),
        );
    let objective = !list(r, "children").is_empty();
    if objective && expanded {
        for child in list(r, "children") {
            group = group
                .child(
                    row()
                        .justify_between()
                        .child(format!(
                            "{} · weight {}",
                            text(child, "title"),
                            child["weight"]
                        ))
                        .child(format!(
                            "{} · {}",
                            text(child, "headline"),
                            text(child, "status")
                        )),
                )
                .child(progress_bar(
                    child["fraction"].as_f64().unwrap_or_default() as f32,
                    4.,
                    th.peach,
                    th.mauve,
                    th,
                ));
        }
    } else if !objective {
        group = group.child(plot::chart(r, g.hidden, expanded, th, cx));
    }
    if expanded {
        if !objective {
            for note in list(r, "notes").iter().filter_map(Value::as_str) {
                group = group.child(note.to_owned());
            }
            group = group.child(
                div()
                    .text_color(th.muted)
                    .child(text(label, "forecast").to_owned()),
            );
        }
        for version in list(r, "versions") {
            let day = version["effective"].as_i64().unwrap_or(0) as i32;
            let d = &version["definition"];
            let cycle = text(&d["plan"], "cycle");
            if d["metric"] == "Combined" {
                let members = list(&d["plan"], "members").len();
                let schedule = if cycle == "Year" { " · annual" } else { "" };
                group = group.child(div().text_color(th.muted).child(format!(
                    "From {} · {members} required goals{schedule}",
                    format_ymd(day)
                )));
                continue;
            }
            if !matches!(cycle, "Once" | "") {
                group = group.child(div().text_color(th.muted).child(format!(
                    "From {} · {} per {} · before carry",
                    format_ymd(day),
                    d["target"],
                    cycle.to_lowercase()
                )));
                continue;
            }
            let due = d["deadline"]
                .as_i64()
                .map(|n| format_ymd(n as i32))
                .unwrap_or_else(|| "open".into());
            group = group.child(div().text_color(th.muted).child(format!(
                "From {} · target {} · deadline {due}",
                format_ymd(day),
                d["target"]
            )));
        }
    }
    group.child(
        row()
            .child(
                btn(
                    "goal-expand",
                    if expanded {
                        "Hide details"
                    } else {
                        "Show details"
                    },
                    false,
                    th,
                )
                .on_click(cx.listener(|app, _, _, cx| {
                    let g = &mut app.progress.goals;
                    g.expanded = !g.expanded;
                    g.persist();
                    cx.notify();
                })),
            )
            .child(open_button(th, cx)),
    )
}
fn open_button(th: &YeduTheme, cx: &mut Context<YeduApp>) -> Stateful<Div> {
    btn("goals-open", "Your goals", false, th).on_click(cx.listener(|app, _, _, cx| {
        super::vocabulary::show(app, app.library_lang, json!({"tab":"Goals"}), cx);
    }))
}
pub fn home(app: &mut YeduApp, th: &YeduTheme, cx: &mut Context<YeduApp>) -> Option<Div> {
    refresh(app, cx);
    let g = &mut app.progress.goals;
    let rows = list(&g.data, "rows");
    let current = rows.iter().find(|r| r["id"] == g.data["selected"]);
    let banner = rows.iter().find(|r| r["banner"] == true);
    if g.data.is_null() || (g.dismissed && current.is_none() && banner.is_none()) {
        return None;
    }
    let mut col = div().flex().flex_col().gap(px(8.));
    if let Some(reached) = banner {
        let id = reached["id"].clone();
        let receipts = reached["receipts"].to_string();
        if g.announced != receipts {
            g.announced = receipts;
            db::send(json!({"op":"goal_seen", "receipts":reached["receipts"]}));
        }
        col = col.child(
            row()
                .p(px(10.))
                .bg(th.surface0)
                .rounded_lg()
                .child(
                    div()
                        .text_color(th.green)
                        .child(text(reached, "celebration").to_owned()),
                )
                .child(
                    btn("goal-ack", "Dismiss achievement", false, th).on_click(cx.listener(
                        move |app, _, _, cx| start(app, json!({"action":"ack","id":id}), cx),
                    )),
                ),
        );
    }
    if let Some(r) = current {
        col = col.child(summary(r, g, th, cx));
    } else if !g.dismissed {
        col =
            col.child(
                row()
                    .justify_between()
                    .p(px(14.))
                    .bg(th.base)
                    .rounded_lg()
                    .child("Set a reading or vocabulary goal")
                    .child(
                        row()
                            .child(open_button(th, cx))
                            .child(btn("new-home-goal", "New goal", true, th).on_click(
                                cx.listener(|app, _, _, cx| {
                                    super::vocabulary::show(
                                        app,
                                        app.library_lang,
                                        json!({"tab":"New goal"}),
                                        cx,
                                    );
                                }),
                            ))
                            .child(btn("dismiss-goal", "Dismiss", false, th).on_click(
                                cx.listener(|app, _, _, cx| {
                                    app.progress.goals.dismissed = true;
                                    app.progress.goals.persist();
                                    cx.notify();
                                }),
                            )),
                    ),
            );
    }
    Some(col)
}

use super::*;
mod plan;
pub(super) use plan::special;

pub(super) struct Editor {
    draft: Value,
    mode: String,
    inputs: BTreeMap<String, Entity<TextInput>>,
    pub(super) preview: Value,
    snapshot: Value,
    advanced: bool,
    chain: bool,
    id: String,
    pub(super) fields: [Entity<TextInput>; 4],
}
pub(super) fn begin(
    app: &mut YeduApp,
    id: Option<&str>,
    book: Option<String>,
    cx: &mut Context<YeduApp>,
) {
    let g = &mut app.progress.goals;
    let Some(day) = g.data["today"].as_i64() else {
        return;
    };
    let today = format_ymd(day as i32);
    let mut draft =
        json!({"metric":"Volume","scope":"language","books":[],"label":"","lifetime":false});
    let mut values = [
        String::new(),
        today.clone(),
        format_ymd(day as i32 + 29),
        today.clone(),
    ];
    if let Some(id) = id
        && let Some(r) = list(&g.data, "rows").iter().find(|r| r["id"] == id)
    {
        draft = r["definition"].clone();
        draft["options"] = r["options"].clone();
        values[0] = draft["target"].to_string();
        values[1] = format_ymd(draft["start"].as_i64().unwrap() as i32);
        values[2] = draft["deadline"]
            .as_i64()
            .map(|n| format_ymd(n as i32))
            .unwrap_or_default();
        values[3] = today.max(values[1].clone());
    } else if let Some(id) = book
        && let Some(b) = list(&g.data, "catalog").iter().find(|b| b["id"] == id)
    {
        draft =
            json!({"metric":"Book","scope":"book","books":[id],"label":b["title"],"lifetime":true});
    }
    let mode = if draft["metric"] == "Combined" {
        "combine"
    } else {
        ""
    }
    .to_owned();
    let snapshot = g.data["snapshot"].clone();
    let rows = list(&g.data, "rows").to_vec();
    let editing = id.is_some();
    let fields = std::array::from_fn(|i| {
        let parent = cx.weak_entity();
        let other = parent.clone();
        let initial = values[i].clone();
        let changed = parent.clone();
        cx.new(|cx| {
            let mut field =
                TextInput::new(if i == 0 { "Whole number" } else { "YYYY-MM-DD" }, None, cx)
                    .on_change(move |_, w, cx| {
                        let entity = changed.clone();
                        w.defer(cx, move |_, cx| {
                            let _ = entity.update(cx, plan::invalidate);
                        });
                    })
                    .on_submit(move |_, w, cx| {
                        let parent = parent.clone();
                        w.defer(cx, move |w, cx| {
                            let _ = parent.update(cx, |app, cx| {
                                if i < if editing { 3 } else { 2 } {
                                    if let Some(edit) = &app.progress.goals.editor {
                                        edit.fields[i + 1].read(cx).focus(w);
                                    }
                                } else {
                                    app.focus_handle.focus(w);
                                    submit(app, false, cx);
                                }
                            });
                        });
                    })
                    .on_cancel(move |w, cx| {
                        let parent = other.clone();
                        w.defer(cx, move |w, cx| {
                            let _ = parent.update(cx, |app, cx| {
                                app.progress.goals.editor = None;
                                app.progress.goals.note.clear();
                                app.focus_handle.focus(w);
                                cx.notify();
                            });
                        });
                    });
            field.set_value(initial);
            field
        })
    });
    let inputs = plan::inputs(&draft["options"], &rows, day as i32, cx);
    let g = &mut app.progress.goals;
    g.generation += 1;
    g.note.clear();
    g.menu.clear();
    g.confirm = None;
    g.editor = Some(Editor {
        inputs,
        mode,
        snapshot,
        preview: Value::Null,
        advanced: false,
        chain: !text(&draft["options"], "steps").is_empty(),
        draft,
        id: id.unwrap_or("").to_string(),
        fields,
    });
    cx.notify();
}
pub(super) fn submit(app: &mut YeduApp, preview: bool, cx: &mut Context<YeduApp>) {
    let Some(edit) = &app.progress.goals.editor else {
        return;
    };
    if edit.mode == "simulate" {
        let cmd = if preview {
            json!({"action":"simulate","snapshot":edit.snapshot,"scenario":plan::scenario(edit,cx)})
        } else if edit.preview["draft"].is_object() {
            json!({"action":"create","draft":edit.preview["draft"]})
        } else {
            return;
        };
        start(app, cmd, cx);
        return;
    }
    let mut draft = edit.draft.clone();
    draft["options"] = plan::options(edit, cx);
    let val = |i: usize| edit.fields[i].read(cx).value.trim().to_owned();
    draft["target"] = json!(val(0).replace(',', "").parse::<i64>().unwrap_or_default());
    draft["start"] = json!(val(1));
    draft["deadline"] = if draft["options"]["cycle"] == "Once" {
        json!(val(2))
    } else {
        Value::Null
    };
    let action = if preview {
        "preview"
    } else if edit.id.is_empty() {
        "create"
    } else {
        "edit"
    };
    start(
        app,
        json!({"action":action,"draft":draft,"id":edit.id,"effective":val(3)}),
        cx,
    );
}
fn choice(
    id: String,
    label: String,
    active: bool,
    patch: Value,
    th: &YeduTheme,
    cx: &mut Context<YeduApp>,
) -> Stateful<Div> {
    btn(SharedString::from(id), label, active, th).on_click(cx.listener(move |app, _, _, cx| {
        let g = &mut app.progress.goals;
        if let Some(edit) = &mut g.editor {
            for (k, v) in patch.as_object().unwrap() {
                edit.draft[k] = v.clone();
            }
            plan::invalidate(app, cx);
        }
    }))
}
pub(super) fn modal(
    app: &YeduApp,
    window: &mut Window,
    cx: &mut Context<YeduApp>,
) -> Stateful<Div> {
    let th = &app.theme();
    let g = &app.progress.goals;
    let edit = g.editor.as_ref().unwrap();
    let draft = &edit.draft;
    let lang = app.library_lang;
    let mut form = card(th)
        .flex()
        .flex_col()
        .p(px(24.))
        .gap(px(14.))
        .w_full()
        .max_w(px(780.))
        .mx_auto();
    form = form.child(
        row()
            .justify_between()
            .child(
                div()
                    .text_size(th.sz(22.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(if edit.mode == "simulate" {
                        "What if"
                    } else if edit.mode == "combine" {
                        "Combine goals"
                    } else if edit.id.is_empty() {
                        "New goal"
                    } else {
                        "Edit goal"
                    }),
            )
            .child(format!(
                "{} · {}",
                lang.name(),
                if g.job { "Updating…" } else { "Progress" }
            )),
    );
    if edit.mode == "simulate" {
        form = plan::simulator(form, edit, th, window, g.hidden, cx);
    } else if edit.mode == "combine" {
        form = plan::objective(form, edit, g, th, window, cx);
    } else {
        let mut metrics = row();
        let mut scopes = row();
        let mut source = String::new();
        let mut stock = false;
        let mut rules = row();
        for m in list(&g.data, "metrics") {
            let active = m["id"] == draft["metric"];
            let patch = json!({"metric":m["id"],"scope":m["scopes"][0],"books":[],"label":"","lifetime":false,"options":{},"rule":m["rules"][0][0].as_str().unwrap_or_default()});
            metrics = metrics.child(choice(
                format!("gm-{}", m["id"]),
                text(m, "name").into(),
                active,
                patch,
                th,
                cx,
            ));
            if active {
                stock = m["stock"] == true;
                let known = list(m, "rules").iter().any(|r| r[0] == draft["rule"]);
                if !known && !text(draft, "rule").is_empty() {
                    rules = rules.child(choice(
                        "gr-own".into(),
                        if text(draft, "label").is_empty() {
                            "Custom rule".into()
                        } else {
                            text(draft, "label").into()
                        },
                        true,
                        json!({}),
                        th,
                        cx,
                    ))
                }
                for r in list(m, "rules") {
                    let name = r[1].as_str().unwrap_or_default();
                    rules = rules.child(choice(
                        format!("gr-{}", r[0]),
                        name.into(),
                        r[0] == draft["rule"],
                        json!({"rule":r[0],"label":name}),
                        th,
                        cx,
                    ))
                }
                source = format!("Source · {}  /  {}", text(m, "evidence"), text(m, "unit"));
                for s in list(m, "scopes") {
                    let label = match s.as_str() {
                        Some("language") => "All books",
                        Some("book") => "Book",
                        _ => "Series",
                    };
                    scopes = scopes.child(choice(
                        format!("gs-{s}"),
                        label.into(),
                        s == &draft["scope"],
                        json!({"scope":s,"books":[],"label":""}),
                        th,
                        cx,
                    ));
                }
            }
        }
        form = form
            .child(metrics)
            .child(div().text_color(th.muted).child(source))
            .child(scopes)
            .child(rules);
        if draft["scope"] != "language" {
            let mut choices = BTreeMap::<(String, String), Vec<String>>::new();
            for b in list(&g.data, "catalog") {
                if !b["title"].is_string() {
                    continue;
                }
                let name = if draft["scope"] == "series" {
                    text(b, "series")
                } else {
                    text(b, "title")
                };
                if name.is_empty() {
                    continue;
                }
                let id = text(b, "id").to_owned();
                let by = if draft["scope"] == "series" {
                    String::new()
                } else {
                    id.clone()
                };
                choices.entry((name.into(), by)).or_default().push(id);
            }
            let mut books = row();
            if choices.is_empty() {
                books = books.child("No books or series in this language.")
            }
            for (i, ((name, _), ids)) in choices.into_iter().enumerate() {
                let patch = json!({"label":name,"books":ids});
                books = books.child(choice(
                    format!("gb-{i}"),
                    name,
                    patch["books"] == draft["books"],
                    patch,
                    th,
                    cx,
                ));
            }
            form = form.child(
                div()
                    .id("goal-scope-list")
                    .max_h(px(150.))
                    .overflow_y_scroll()
                    .child(books),
            );
        }
        let metric = text(draft, "metric");
        let finish = matches!(metric, "Book" | "Series");
        if finish || metric == "Finished" {
            form = form.child("Each book counts once. Rereads do not add another finish.");
        }
        if !finish && !stock && plan::cycle(edit) == "Once" {
            form = form.child(
                row()
                    .child(choice(
                        "gp-period".into(),
                        "From start".into(),
                        draft["lifetime"] != true,
                        json!({"lifetime":false}),
                        th,
                        cx,
                    ))
                    .child(choice(
                        "gp-life".into(),
                        "Lifetime".into(),
                        draft["lifetime"] == true,
                        json!({"lifetime":true}),
                        th,
                        cx,
                    )),
            );
        }
        let mut inputs = row();
        for (i, title) in ["Target", "Start", "Deadline (optional)", "Change from"]
            .iter()
            .enumerate()
        {
            if (finish && i == 0)
                || (i == 3 && edit.id.is_empty())
                || (i == 2 && plan::cycle(edit) != "Once")
            {
                continue;
            }
            let input = edit.fields[i].update(cx, |field, cx| {
                field.render_with_theme(th, window, cx).into_any_element()
            });
            inputs = inputs.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(5.))
                    .w(px(170.))
                    .child(*title)
                    .child(input),
            );
        }
        form = form.child(inputs);
        form = plan::schedule(form, edit, th, window, cx);
    }
    if !g.note.is_empty() {
        form = form.child(div().text_color(th.peach).child(g.note.clone()));
    }
    let sim = edit.mode == "simulate";
    let save = if sim {
        "Use as goal"
    } else if edit.mode == "combine" {
        "Save objective"
    } else {
        "Save goal"
    };
    let mut actions = row();
    if !sim || edit.preview["draft"].is_object() {
        actions = actions.child(
            btn("save-target", save, true, th)
                .on_click(cx.listener(|app, _, _, cx| submit(app, false, cx))),
        );
    }
    if edit.mode != "combine" {
        actions = actions.child(
            btn(
                "preview-target",
                if sim { "Reset" } else { "Preview plan" },
                false,
                th,
            )
            .on_click(cx.listener(move |app, _, _, cx| {
                if sim {
                    special(app, "simulate", cx)
                } else {
                    submit(app, true, cx)
                }
            })),
        );
    }
    if sim {
        actions = actions.child(
            btn("vocabulary-scenario", "Words and books", false, th).on_click(cx.listener(
                |app, _, _, cx| {
                    let lang = app.progress.lang;
                    app.progress.goals.editor = None;
                    vocabulary::show(app, lang, json!({"tab":"What if"}), cx)
                },
            )),
        );
    }
    form =
        form.child(actions.child(
            btn("cancel-target", "Cancel", false, th).on_click(cx.listener(|app, _, w, cx| {
                app.progress.goals.editor = None;
                app.progress.goals.note.clear();
                app.focus_handle.focus(w);
                cx.notify();
            })),
        ));
    div()
        .id("goal-editor")
        .flex_1()
        .size_full()
        .overflow_y_scroll()
        .bg(th.mantle)
        .p(px(36.))
        .child(form)
}

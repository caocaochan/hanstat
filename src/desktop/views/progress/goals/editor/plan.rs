//! Planning controls only collect edits. Scheduling and projections run in reading-core.
use super::*;

pub(in crate::views::progress::goals) fn special(
    app: &mut YeduApp,
    mode: &str,
    cx: &mut Context<YeduApp>,
) {
    begin(app, None, None, cx);
    if let Some(e) = &mut app.progress.goals.editor {
        e.mode = mode.into();
        if mode == "combine" {
            e.draft["metric"] = json!("Combined");
        }
    }
    invalidate(app, cx);
}

pub(super) fn invalidate(app: &mut YeduApp, cx: &mut Context<YeduApp>) {
    let g = &mut app.progress.goals;
    let Some(e) = &mut g.editor else { return };
    e.preview = Value::Null;
    g.note.clear();
    g.generation += 1;
    let generation = g.generation;
    cx.notify();
    if e.mode != "simulate" {
        return;
    }
    cx.spawn(async move |entity, cx| {
        loop {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(220))
                .await;
            let retry = entity
                .update(cx, |app, cx| {
                    let g = &app.progress.goals;
                    if generation != g.generation || g.editor.is_none() {
                        return false;
                    }
                    if g.job {
                        return true;
                    }
                    submit(app, true, cx);
                    false
                })
                .unwrap_or(false);
            if !retry {
                break;
            }
        }
    })
    .detach();
}

pub(super) fn inputs(
    o: &Value,
    rows: &[Value],
    day: i32,
    cx: &mut Context<YeduApp>,
) -> BTreeMap<String, Entity<TextInput>> {
    let mut defaults = BTreeMap::<String, String>::new();
    for (key, value) in [
        ("length", "7"),
        ("week", "1"),
        ("weights", "1,1,1,1,1,1,1"),
        ("rest", ""),
        ("minimum", ""),
        ("stretch", ""),
        ("carry", ""),
        ("steps", ""),
        ("count", ""),
        ("stride", ""),
        ("name", ""),
        ("minutes", "30"),
        ("days", "5"),
        ("target", "70000"),
        ("speed", ""),
    ] {
        defaults.insert(key.into(), o[key].as_str().unwrap_or(value).to_string());
    }
    defaults.insert("deadline".into(), format_ymd(day + 13));
    for r in rows {
        let id = text(r, "id");
        let weight = list(o, "members")
            .iter()
            .find(|m| m["id"] == id)
            .map(|m| text(m, "weight"))
            .unwrap_or("1");
        defaults.insert(id.into(), weight.to_owned());
    }
    defaults
        .into_iter()
        .map(|(key, value)| {
            let parent = cx.weak_entity();
            let input = cx.new(|cx| {
                let mut input = TextInput::new("Optional", None, cx).on_change(move |_, w, cx| {
                    let entity = parent.clone();
                    w.defer(cx, move |_, cx| {
                        let _ = entity.update(cx, invalidate);
                    });
                });
                input.set_value(value);
                input
            });
            (key, input)
        })
        .collect()
}
fn get(e: &Editor, key: &str, cx: &Context<YeduApp>) -> String {
    e.inputs
        .get(key)
        .map(|v| v.read(cx).value.trim().to_owned())
        .unwrap_or_default()
}
fn set(e: &Editor, key: &str, value: String, cx: &mut Context<YeduApp>) {
    e.inputs[key].update(cx, |i, cx| {
        i.set_value(value);
        cx.notify()
    })
}
pub(super) fn cycle(e: &Editor) -> &str {
    if e.draft["lifetime"] == true {
        return "Once";
    }
    e.draft["options"]["cycle"].as_str().unwrap_or("Once")
}
pub(super) fn scenario(e: &Editor, cx: &Context<YeduApp>) -> Value {
    let mut o = json!({});
    for k in ["minutes", "days", "target", "deadline", "speed", "rest"] {
        o[k] = json!(get(e, k, cx));
    }
    o
}
pub(super) fn options(e: &Editor, cx: &Context<YeduApp>) -> Value {
    let mut o = json!({"cycle":cycle(e)});
    if e.mode == "combine" {
        o["name"] = json!(get(e, "name", cx));
        o["members"] = json!(
            list(&e.draft["options"], "members")
                .iter()
                .map(|m| json!({"id":m["id"],"weight":get(e,text(m,"id"),cx)}))
                .collect::<Vec<_>>()
        );
        return o;
    }
    for k in ["weights", "rest", "minimum", "stretch"] {
        o[k] = json!(get(e, k, cx));
    }
    if e.draft["metric"] == "Volume" {
        o["speed"] = json!(get(e, "speed", cx));
    }
    if cycle(e) == "Week" {
        o["week"] = json!(get(e, "week", cx));
    }
    if matches!(cycle(e), "Fixed" | "Rolling") {
        o["length"] = json!(get(e, "length", cx));
    }
    if cycle(e) == "Once" && !matches!(text(&e.draft, "metric"), "Book" | "Series") {
        for k in ["steps", "count", "stride"] {
            o[k] = json!(get(e, k, cx));
        }
    } else if cycle(e) != "Rolling"
        && matches!(text(&e.draft, "metric"), "Reading" | "Listening" | "Volume")
    {
        o["carry"] = json!(get(e, "carry", cx));
    }
    o
}
fn field(
    e: &Editor,
    k: &str,
    label: &str,
    width: f32,
    th: &YeduTheme,
    w: &mut Window,
    cx: &mut Context<YeduApp>,
) -> Div {
    let input = e.inputs[k].update(cx, |input, cx| {
        input.render_with_theme(th, w, cx).into_any_element()
    });
    div()
        .flex()
        .flex_col()
        .gap(px(4.))
        .w(px(width))
        .child(label.to_owned())
        .child(input)
}
fn notes(mut form: Div, preview: &Value, th: &YeduTheme) -> Div {
    if let Some(desc) = preview["description"].as_str() {
        form = form.child(div().text_color(th.teal_ink).child(desc.to_owned()));
    }
    for note in list(preview, "notes").iter().filter_map(Value::as_str) {
        form = form.child(note.to_owned());
    }
    form
}
pub(super) fn objective(
    mut form: Div,
    e: &Editor,
    g: &Panel,
    th: &YeduTheme,
    w: &mut Window,
    cx: &mut Context<YeduApp>,
) -> Div {
    form = form
        .child(field(e, "name", "Objective name", 460., th, w, cx))
        .child("Select at least two goals. Weights affect progress. Every member is required.");
    let available = |id: &str| {
        list(&g.data, "rows")
            .iter()
            .any(|r| r["id"] == id && r["status"] != "Archived")
    };
    let members = list(&e.draft["options"], "members");
    for member in members.iter().filter(|m| !available(text(m, "id"))) {
        let mut options = e.draft["options"].clone();
        options["members"] = json!(members.iter().filter(|m| *m != member).collect::<Vec<_>>());
        let id = text(member, "id");
        form = form.child(choice(
            format!("omit-{id}"),
            format!(
                "Remove unavailable member · {}",
                id.chars().take(6).collect::<String>()
            ),
            false,
            json!({"options":options}),
            th,
            cx,
        ));
    }
    for r in list(&g.data, "rows") {
        let id = text(r, "id").to_owned();
        if r["definition"]["metric"] == "Combined"
            || r["status"] == "Archived"
            || !e.inputs.contains_key(&id)
        {
            continue;
        }
        let mut members = list(&e.draft["options"], "members").to_vec();
        let selected = members.iter().any(|m| m["id"] == id);
        members.retain(|m| m["id"] != id);
        if !selected {
            members.push(json!({"id":id}));
        }
        let mut o = e.draft["options"].clone();
        o["members"] = json!(members);
        let mut line = row().child(choice(
            format!("member-{id}"),
            format!("{} · {}", text(r, "title"), text(&r["labels"], "headline")),
            selected,
            json!({"options":o}),
            th,
            cx,
        ));
        if selected {
            line = line.child(field(e, &id, "Weight", 90., th, w, cx));
        }
        form = form.child(line);
    }
    form
}
pub(super) fn schedule(
    mut form: Div,
    e: &Editor,
    th: &YeduTheme,
    w: &mut Window,
    cx: &mut Context<YeduApp>,
) -> Div {
    let metric = text(&e.draft, "metric");
    let single = cycle(e) == "Once";
    let stock = serde_json::from_value::<hanstat_reading_core::progress::MetricId>(
        e.draft["metric"].clone(),
    )
    .is_ok_and(|m| m.stock());
    if e.draft["lifetime"] != true && !stock && !matches!(metric, "Book" | "Series") {
        let mut choices = row();
        for kind in [
            "Once", "Day", "Week", "Month", "Quarter", "Year", "Fixed", "Rolling",
        ] {
            choices = choices.child(choice(
                format!("cycle-{kind}"),
                kind.into(),
                cycle(e) == kind,
                json!({"options":{"cycle":kind}}),
                th,
                cx,
            ));
        }
        form = form.child("Schedule").child(choices);
        match cycle(e) {
            "Week" => {
                form = form.child(field(
                    e,
                    "week",
                    "Week begins · 1 Mon – 7 Sun",
                    260.,
                    th,
                    w,
                    cx,
                ))
            }
            "Fixed" | "Rolling" => {
                form = form.child(field(e, "length", "Window in days", 250., th, w, cx))
            }
            _ => {}
        }
    }
    let mut buttons = row().child(
        btn("pacing", "Rest dates, weights & thresholds", e.advanced, th).on_click(cx.listener(
            |app, _, _, cx| {
                if let Some(e) = &mut app.progress.goals.editor {
                    e.advanced = !e.advanced;
                    cx.notify()
                }
            },
        )),
    );
    if single && !matches!(metric, "Series" | "Book") {
        buttons = buttons.child(btn("milestones", "Milestones", e.chain, th).on_click(
            cx.listener(|app, _, _, cx| {
                if let Some(e) = &mut app.progress.goals.editor {
                    e.chain = !e.chain;
                    cx.notify()
                }
            }),
        ));
    }
    form = form.child(buttons);
    if e.advanced {
        if metric == "Volume" {
            form = form.child(field(
                e,
                "speed",
                "Units/min · blank uses measured pace",
                350.,
                th,
                w,
                cx,
            ));
        }
        let mut thresholds = row()
            .child(field(e, "minimum", "Minimum", 155., th, w, cx))
            .child(field(e, "stretch", "Stretch", 155., th, w, cx));
        if !single && cycle(e) != "Rolling" && matches!(metric, "Reading" | "Listening" | "Volume")
        {
            thresholds = thresholds.child(field(
                e,
                "carry",
                "Carry once up to (default 0)",
                240.,
                th,
                w,
                cx,
            ));
        }
        form = form
            .child(
                row()
                    .child(field(
                        e,
                        "weights",
                        "Mon – Sun weights · 0 rests",
                        245.,
                        th,
                        w,
                        cx,
                    ))
                    .child(field(
                        e,
                        "rest",
                        "Rest · YYYY-MM-DD or start..end, comma separated",
                        425.,
                        th,
                        w,
                        cx,
                    )),
            )
            .child("Rest removes planned effort. Reading still counts.")
            .child(thresholds);
    }
    if single && e.chain && !matches!(metric, "Series" | "Book") {
        form = form
            .child(field(
                e,
                "steps",
                "Steps · 5000@2028-04-01, 5500@2028-05-01",
                650.,
                th,
                w,
                cx,
            ))
            .child("Or generate future steps by count or interval. Reached steps stay fixed.")
            .child(
                row()
                    .child(field(e, "count", "Steps including final", 210., th, w, cx))
                    .child(field(e, "stride", "Or units per step", 200., th, w, cx)),
            );
        let steps = get(e, "steps", cx)
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect::<Vec<_>>();
        for (i, s) in steps.iter().enumerate() {
            let mut line = row().child(s.clone());
            for (shift, name) in [(-1isize, "↑"), (1, "↓")] {
                if let Some(j) = i.checked_add_signed(shift).filter(|j| *j < steps.len()) {
                    let mut reordered = steps.clone();
                    reordered.swap(i, j);
                    line = line.child(
                        btn(SharedString::from(format!("step-{i}-{j}")), name, false, th).on_click(
                            cx.listener(move |app, _, _, cx| {
                                if let Some(e) = &app.progress.goals.editor {
                                    set(e, "steps", reordered.join(", "), cx);
                                    invalidate(app, cx)
                                }
                            }),
                        ),
                    );
                }
            }
            form = form.child(line);
        }
        let generated = text(&e.preview["options"], "steps").to_owned();
        if !generated.is_empty() {
            form = form.child(
                btn("take-steps", "Use generated steps", false, th).on_click(cx.listener(
                    move |app, _, _, cx| {
                        if let Some(e) = &app.progress.goals.editor {
                            set(e, "steps", generated.clone(), cx);
                            set(e, "count", String::new(), cx);
                            set(e, "stride", String::new(), cx);
                            invalidate(app, cx)
                        }
                    },
                )),
            );
        }
    }
    let mut days = row();
    for day in list(&e.preview, "calendar") {
        let date = text(day, "date").to_owned();
        days = days.child(
            btn(
                SharedString::from(format!("rest-{date}")),
                format!("{} · {}", &date[5..], text(day, "label")),
                day["rest"] != true,
                th,
            )
            .on_click(cx.listener(move |app, _, _, cx| {
                if let Some(e) = &app.progress.goals.editor {
                    let mut dates = get(e, "rest", cx)
                        .split(',')
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string)
                        .collect::<Vec<_>>();
                    if dates.contains(&date) {
                        dates.retain(|s| s != &date)
                    } else {
                        dates.push(date.clone())
                    }
                    set(e, "rest", dates.join(", "), cx);
                    invalidate(app, cx);
                    submit(app, true, cx);
                }
            })),
        );
    }
    notes(form.child(days), &e.preview, th)
}

fn slide(app: &mut YeduApp, k: &str, value: &str, cx: &mut Context<YeduApp>) {
    if let Some(e) = &app.progress.goals.editor
        && get(e, k, cx) != value
    {
        set(e, k, value.to_owned(), cx);
        invalidate(app, cx);
    }
}
pub(super) fn simulator(
    mut form: Div,
    e: &Editor,
    th: &YeduTheme,
    w: &mut Window,
    hidden: u16,
    cx: &mut Context<YeduApp>,
) -> Div {
    let today = e.snapshot["today"].as_i64().unwrap_or_default() as i32;
    form = form.child(format!(
        "Reading volume · {} · based on the last 28 days",
        text(&e.snapshot, "unit")
    ));
    for (k, name, limit) in [
        ("minutes", "Minutes per day", 180),
        ("days", "Days per week", 7),
        ("target", "Volume target", 200000),
        ("deadline", "Deadline", 365),
    ] {
        let raw = get(e, k, cx);
        let n = if k == "deadline" {
            parse_ymd(&raw).map_or(1, |day| day - today + 1)
        } else {
            raw.parse().unwrap_or(1)
        };
        let mut track = div().flex().items_center();
        let steps = if k == "days" { 7 } else { 50 };
        for i in 0..steps {
            let v = 1 + i * (limit - 1) / (steps - 1);
            let value = if k == "deadline" {
                format_ymd(today + v - 1)
            } else {
                v.to_string()
            };
            let drag = value.clone();
            track = track.child(
                div()
                    .id(SharedString::from(format!("slider-{k}-{i}")))
                    .w(px(400. / steps as f32))
                    .h(px(24.))
                    .flex()
                    .items_center()
                    .cursor_pointer()
                    .child(
                        div()
                            .w_full()
                            .h(px(
                                if n >= v
                                    && (i == steps - 1
                                        || n < 1 + (i + 1) * (limit - 1) / (steps - 1))
                                {
                                    14.
                                } else {
                                    5.
                                },
                            ))
                            .bg(if n >= v { th.mauve } else { th.surface1 }),
                    )
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(move |app, _, _, cx| slide(app, k, &value, cx)),
                    )
                    .on_mouse_move(
                        cx.listener(move |app, event: &gpui::MouseMoveEvent, _, cx| {
                            if event.pressed_button == Some(gpui::MouseButton::Left) {
                                slide(app, k, &drag, cx)
                            }
                        }),
                    ),
            );
        }
        form = form.child(row().child(field(e, k, name, 180., th, w, cx)).child(track));
    }
    form = form.child(
        row()
            .child(field(
                e,
                "speed",
                "Units/min · blank uses measured pace",
                310.,
                th,
                w,
                cx,
            ))
            .child(field(e, "rest", "Rest dates or ranges", 310., th, w, cx)),
    );
    if e.preview["plot"].is_object() {
        form = form.child(plot::chart(&e.preview, hidden, true, th, cx));
        for note in list(&e.preview, "notes").iter().filter_map(Value::as_str) {
            form = form.child(note.to_owned());
        }
    }
    form
}

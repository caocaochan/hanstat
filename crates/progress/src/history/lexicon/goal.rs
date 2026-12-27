//! A short goal form for values shown on these pages. It writes the same journal
//! as the full editor, which can edit, repeat, pin and archive the result.
use super::{ui::*, *};
use crate::MetricId;

/// A button that opens the form. `draft` holds metric, scope, books, label and rule.
pub(super) fn offer(label: &str, draft: Value, target: impl ToString, from: &str) -> Value {
    // Clear every prior goal-editor draft key so stale values never leak into a new offer.
    let mut p = json!({"tab":"Goal","draft":draft,"goal_target":target.to_string(),"goal_by":draft["by"],"goal_from":from,"made":"","page":0,
        "g_new":true,"g_target":target.to_string(),"g_heading":label});
    for k in [
        "g_metric",
        "g_scope",
        "g_books",
        "g_label",
        "g_rule",
        "g_life",
        "g_start",
        "g_end",
        "g_from",
        "g_cycle",
        "g_week",
        "g_length",
        "g_weights",
        "g_rest",
        "g_min",
        "g_stretch",
        "g_carry",
        "g_speed",
        "g_steps",
        "g_count",
        "g_stride",
        "g_name",
        "g_members",
        "g_break_a",
        "g_break_b",
        "g_step_i",
        "g_step_n",
        "g_step_day",
        "g_open",
        "g_confirm",
        "g_minutes",
        "g_days",
    ] {
        p[k] = Value::Null;
    }
    for (k, to) in [
        ("metric", "g_metric"),
        ("scope", "g_scope"),
        ("books", "g_books"),
        ("label", "g_label"),
        ("rule", "g_rule"),
        ("by", "g_end"),
    ] {
        if !draft[k].is_null() {
            p[to] = draft[k].clone()
        }
    }
    if draft["by"].as_str().is_some_and(|s| !s.is_empty()) {
        p["g_cycle"] = json!("Once");
    }
    button(label, p, false)
}
pub(super) fn form(x: &Ctx, rows: &mut Vec<Value>) -> Result<()> {
    let d = &x.v["draft"];
    let from = x.text("goal_from", "Vocabulary");
    let back = button("Cancel", json!({"tab":from,"draft":null,"page":0}), false);
    let Ok(metric) = serde_json::from_value::<MetricId>(d["metric"].clone()) else {
        rows.push(line("Choose a value to track first."));
        rows.push(buttons(vec![back]));
        return Ok(());
    };
    let m = metric.goal(x.l);
    rows.push(head(format!("New goal · {}", m.name)));
    let label = d["label"].as_str().unwrap_or("");
    rows.push(line(format!(
        "{}{}",
        if label.is_empty() {
            String::new()
        } else {
            format!("{label} · ")
        },
        m.evidence
    )));
    if x.text("made", "") == "yes" {
        rows.push(line("Goal created."));
        rows.push(buttons(vec![
            action("Open goals", "goals"),
            button("Back", json!({"tab":from,"draft":null,"page":0}), false),
        ]));
        return Ok(());
    }
    rows.push(input(
        "goal_target",
        &format!("Target, {}", m.unit),
        x.text("goal_target", ""),
        "number",
    ));
    rows.push(input(
        "goal_by",
        "Deadline (YYYY-MM-DD, optional)",
        x.text("goal_by", ""),
        "date",
    ));
    rows.push(buttons(vec![
        send("Create goal", json!({"do":"goal"})),
        action("Open goals", "goals"),
        back,
    ]));
    Ok(())
}
pub(super) fn command(x: &Ctx, s: Option<&shelf::Shelf>, cmd: &Value) -> Result<Option<Value>> {
    if field(cmd, "do", "") != "goal" {
        return Ok(None);
    }
    let target = x.v["goal_target"]
        .as_str()
        .map(|t| t.replace(',', "").trim().parse::<i64>())
        .and_then(std::result::Result::ok)
        .or(x.v["goal_target"].as_i64())
        .ok_or("Enter a whole number as the target.")?;
    let mut draft = x.v["draft"].clone();
    draft["target"] = json!(target);
    draft["start"] = json!(date(x.today));
    draft["deadline"] = json!(x.text("goal_by", "").trim());
    draft["options"] = json!({});
    super::super::targets::command(
        x.c,
        &json!({"op":"goals","action":"create","lang":x.lang,"today":x.today,"clock":cmd["clock"],"draft":draft}),
        s,
    )?;
    Ok(Some(json!({"made":"yes"})))
}

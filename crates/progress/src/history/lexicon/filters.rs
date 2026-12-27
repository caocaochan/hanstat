//! The list the Filters button of a page opens. It holds the choices among the rows below the
//! page that change the page itself. Those that only change the rows stay beside them.
use super::*;

/// A choice a page reads from its query, and the name of the group where its row has none.
const KEYS: [(&str, &str); 28] = [
    ("unit", "Count"),
    ("basis", "Evidence"),
    ("scope", "Count"),
    ("status", "Word status"),
    ("chars_by", "Known by"),
    ("edition_by", "Known by"),
    ("ranks_by", "Known by"),
    ("chars_rule", "A character counts when met"),
    ("chars_top", ""),
    ("cumulative", "Levels"),
    ("bands", "Ranges"),
    ("mode", "Reading mode"),
    ("how", "Reading mode"),
    ("who", "Author"),
    ("genre", "Genre"),
    ("dict", "Dictionary time"),
    ("max_looks", ""),
    ("set", "Books compared"),
    ("opening", ""),
    ("density", ""),
    ("target", ""),
    ("start_target", ""),
    ("book_least", ""),
    ("again_floor", ""),
    ("follow", ""),
    ("coll_sort", "Order by"),
    // A collection comes with its decks, so it is looked for first.
    ("source", "Collection"),
    ("deck", "Deck"),
];
/// Numbers the rows let you type, with values to pick. Zero is any.
const NUMBERS: [(&str, [i32; 4], &str); 4] = [
    ("opening", [0, 80, 90, 95], "%"),
    ("density", [10, 20, 50, 100], ""),
    ("start_target", [0, 90, 95, 98], "%"),
    ("max_looks", [5, 10, 20, 30], ""),
];
/// Set elsewhere on the page, and undone with the rest.
const OTHERS: [&str; 10] = [
    "chars_state",
    "chars_top",
    "min_pace",
    "by",
    "range",
    "since",
    "mined_by",
    "mined_in",
    "coll",
    "again_floor",
];

fn list(v: &Value) -> Vec<Value> {
    v.as_array().cloned().unwrap_or_default()
}
/// The filter a row of buttons chooses.
fn chosen(group: &[Value]) -> Option<(&'static str, &'static str)> {
    let sets = |k: &str| group.iter().all(|b| !b["patch"][k].is_null());
    let leads = group.iter().any(|b| b["patch"].get("tab").is_some());
    (group.len() > 1 && !leads)
        .then(|| KEYS.into_iter().find(|k| sets(k.0)))
        .flatten()
}
/// Gives the Filters button its list. A page without anything to choose loses the button.
pub(super) fn offer(out: &mut Value) {
    if out["board"]["filters"]["patch"]["more"] != true {
        return;
    }
    let board = &out["board"];
    let beside =
        [&board["period"]["menu"], &board["scope"]["menu"]].map(|m| chosen(&list(m)).map(|k| k.0));
    let mut seen = Set::new();
    let mut menu = vec![];
    let mut add = |key: &'static str, name: &str, group: Vec<Value>| {
        if !beside.contains(&Some(key)) && seen.insert(key) {
            menu.push(json!({"label":name,"off":true}));
            menu.extend(group)
        }
    };
    let mut rows = list(&board["filters"]["groups"]);
    rows.extend(list(&out["rows"]));
    for r in rows {
        let group = list(&r["buttons"]);
        let said = r["label"].as_str().unwrap_or_default();
        if let Some((key, name)) = chosen(&group) {
            add(key, if name.is_empty() { said } else { name }, group)
        } else if let Some((key, some, sign)) = NUMBERS.into_iter().find(|n| r["input"] == n.0) {
            let now = r["value"].as_str().and_then(|n| n.parse::<f64>().ok());
            let now = now.map_or(0, |n| n.round() as i32);
            let all = some.into_iter().chain([now]).collect::<Set<_>>();
            let pick = |n: i32| {
                let label = if n == 0 && some[0] == 0 {
                    "Any".into()
                } else {
                    format!("{n}{sign}")
                };
                button(label, json!({(key):n.to_string(),"page":0}), n == now)
            };
            add(key, said, all.into_iter().map(pick).collect())
        }
    }
    let on = board["filters"]["on"] == true;
    if on {
        let mut patch = json!({"page":0});
        for k in seen.iter().chain(&OTHERS) {
            patch[*k] = Value::Null
        }
        if seen.contains("mode") {
            patch["book"] = Value::Null
        }
        menu.push(button("Clear filters", patch, false))
    }
    let board = &mut out["board"];
    if menu.is_empty() {
        board.as_object_mut().map(|b| b.remove("filters"));
    } else {
        board["filters"] = json!({"label":"Filters","on":on,"menu":menu})
    }
}

//! The goal pages: list, detail, picker, editor, schedule, milestones,
//! combined goals and the reading trial. A draft lives in the page's own query
//! as `g_…`, so Back, resize and a second look keep it. Every figure comes
//! from the evaluation, and nothing is saved before its button is pressed.
use super::{page::short, *};
use crate::schedule::{Cycle, weekday};
use hanstat_stats::stats::format_int_commas as count;
use lexicon::board::{Board, between, dm, dow, fact, hm};
use lexicon::ui::plural;

const DRAFT: [&str; 35] = [
    "g_metric",
    "g_scope",
    "g_books",
    "g_label",
    "g_rule",
    "g_life",
    "g_target",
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
    "g_new",
    "g_break_a",
    "g_break_b",
    "g_step_i",
    "g_step_n",
    "g_step_day",
    "g_open",
    "g_confirm",
    "g_minutes",
    "g_days",
    "g_heading",
];
const TONES: [&str; 3] = ["accent", "blue", "yellow"];

fn button(label: impl ToString, patch: Value, on: bool) -> Value {
    json!({"label":label.to_string(),"patch":patch,"on":on})
}
fn send(label: impl ToString, cmd: Value) -> Value {
    json!({"label":label.to_string(),"send":cmd})
}
fn to(label: &str, tab: &str) -> Value {
    button(label, fresh(json!({"tab":tab})), false)
}
/// A patch that leaves no draft behind.
fn fresh(more: Value) -> Value {
    let mut p = json!({});
    for k in DRAFT {
        p[k] = Value::Null
    }
    for (k, v) in more.as_object().into_iter().flatten() {
        p[k] = v.clone()
    }
    p
}
fn link(icon: &str, label: &str, button: Value) -> Value {
    json!({"icon":icon,"title":label,"button":button})
}
fn list<'a>(v: &'a Value, k: &str) -> &'a [Value] {
    v[k].as_array().map(Vec::as_slice).unwrap_or_default()
}
fn on_date(day: i32, today: i32) -> String {
    between(day, day, today)
}
/// `26 days early`
fn timing(day: i32, due: Option<i32>) -> String {
    match due.map(|d| d - day) {
        None => String::new(),
        Some(0) => " · on time".into(),
        Some(n) => format!(
            " · {} {}",
            plural(n.unsigned_abs() as usize, "day"),
            if n > 0 { "early" } else { "late" }
        ),
    }
}
/// `135 min`, `5,002 words`, `91%`
fn qty(n: i64, unit: &str) -> String {
    let sign = if n < 0 { "−" } else { "" };
    let n = n.unsigned_abs();
    match unit {
        "%" => format!("{sign}{}%", count(n)),
        "book" => format!("{sign}{} book{}", count(n), if n == 1 { "" } else { "s" }),
        u if n == 1 => format!("{sign}1 {}", short(u).trim_end_matches('s')),
        u => format!("{sign}{} {}", count(n), short(u)),
    }
}
/// `30 min/day`, or `1 book every 9 days` where a day is too short a measure.
fn a_day(n: f64, unit: &str) -> String {
    match crate::goals::spaced(n).filter(|_| unit != "%") {
        Some(k) => format!("{} every {k} days", qty(1, unit)),
        None => format!("{}/day", qty(n.ceil() as i64, unit)),
    }
}
/// What reaching a goal is called: `5,000 known words`, `Read 10 h`.
pub(super) fn aim(d: &GoalDefinition, n: i64) -> String {
    match d.metric {
        MetricId::Reading => format!("Read {}", hm(n * 60_000)),
        MetricId::Listening => format!("Listen for {}", hm(n * 60_000)),
        MetricId::Volume => format!("Read {}", qty(n, d.metric.goal(d.lang).unit)),
        MetricId::Vocabulary => format!("{} known words", count(n as u64)),
        MetricId::MatureWords => format!("{} mature words", count(n as u64)),
        MetricId::NetGrowth => format!("Grow by {}", qty(n, "words")),
        MetricId::ActiveDays => format!("Read on {}", qty(n, "days")),
        MetricId::Finished => format!("Finish {}", qty(n, "books")),
        MetricId::Book | MetricId::Series => format!("Finish {}", d.label),
        MetricId::Cards => format!("Make {}", qty(n, "cards")),
        MetricId::Combined => d.label.clone(),
        _ => format!("{} · {}", title(d), qty(n, d.metric.goal(d.lang).unit)),
    }
}
fn cycle_word(c: Cycle) -> &'static str {
    match c {
        Cycle::Day => "day",
        Cycle::Week => "week",
        Cycle::Month => "month",
        Cycle::Quarter => "quarter",
        Cycle::Year => "year",
        _ => "period",
    }
}
/// The work each day of a week gets, and whether it is a rest day.
fn week(d: &GoalDefinition, from: i32, required: Option<f64>) -> Vec<(i32, Option<f64>, bool)> {
    let p = &d.plan;
    (from..from + 7)
        .map(|day| {
            let w = p.weight(day, &[]);
            let rest = w == 0. || day < d.start || d.deadline.is_some_and(|end| day > end);
            let n = match p.cycle {
                _ if rest => Some(0.),
                Cycle::Once => required.map(|r| r * w),
                _ => {
                    let (a, b) = p.bounds(d.start, day);
                    let all = (a..=b).map(|x| p.weight(x, &[])).sum::<f64>();
                    (all > 0.).then_some(d.target as f64 * w / all)
                }
            };
            (day, n, rest)
        })
        .collect()
}

fn up(n: f64) -> i64 {
    (n - 1e-9).ceil() as i64
}
struct Page<'a> {
    c: &'a Connection,
    req: &'a Value,
    /// The page's own query.
    q: &'a Value,
    out: &'a Value,
    shelf: Option<&'a shelf::Shelf>,
    lang: Lang,
    today: i32,
}
/// The draft of the form as the editors' request format, and what it would do.
struct Draft {
    v: Value,
    metric: MetricId,
    cycle: Cycle,
    id: String,
    from: String,
    preview: Value,
    error: String,
    def: Option<GoalDefinition>,
}
impl Page<'_> {
    fn s(&self, k: &str) -> &str {
        self.q[k].as_str().unwrap_or_default().trim()
    }
    fn rows(&self) -> &[Value] {
        list(self.out, "rows")
    }
    fn row(&self, id: &str) -> Option<&Value> {
        self.rows().iter().find(|r| r["id"] == id)
    }
    fn def(&self, r: &Value) -> Option<GoalDefinition> {
        serde_json::from_value(r["definition"].clone()).ok()
    }
    fn unit(&self, m: MetricId) -> &'static str {
        m.goal(self.lang).unit
    }
    fn live(&self) -> impl Iterator<Item = &Value> {
        self.rows().iter().filter(|r| {
            matches!(
                r["status"].as_str(),
                Some("Active" | "Awaiting data" | "Upcoming" | "Paused")
            )
        })
    }
    /// A menu that opens another goal on the same page.
    fn others(
        &self,
        tab: &str,
        now: &str,
        accepts: impl Fn(&GoalDefinition) -> bool,
    ) -> Vec<Value> {
        self.rows()
            .iter()
            .filter(|r| r["status"] != "Archived")
            .filter(|r| self.def(r).is_some_and(|d| accepts(&d)))
            .map(|r| {
                button(
                    r["card"]["title"].as_str().unwrap_or_default(),
                    fresh(json!({"tab":tab,"goal":r["id"]})),
                    r["id"] == now,
                )
            })
            .collect()
    }
    fn draft(&self, base: Option<&Value>) -> Result<Draft> {
        let mut v = match base {
            Some(r) => {
                let d = &r["definition"];
                json!({"metric":d["metric"],"scope":d["scope"],"books":d["books"],"label":d["label"],"rule":d["rule"],
                    "lifetime":d["lifetime"],"target":d["target"],"start":d["start"].as_i64().map(|n| format_ymd(n as i32)),
                    "deadline":d["deadline"].as_i64().map(|n| format_ymd(n as i32)),"options":r["options"]})
            }
            None => {
                json!({"metric":"Reading","scope":"language","books":[],"label":"","rule":"","lifetime":false,
                "target":20,"start":format_ymd(self.today),"deadline":null,"options":{"cycle":"Day"}})
            }
        };
        for (k, to) in [
            ("g_metric", "metric"),
            ("g_scope", "scope"),
            ("g_books", "books"),
            ("g_label", "label"),
            ("g_rule", "rule"),
            ("g_life", "lifetime"),
            ("g_start", "start"),
            ("g_end", "deadline"),
        ] {
            if !self.q[k].is_null() {
                v[to] = self.q[k].clone()
            }
        }
        if !self.q["g_target"].is_null() {
            v["target"] = json!(
                self.s("g_target")
                    .replace([',', ' '], "")
                    .parse::<i64>()
                    .ok()
            )
        }
        for (k, to) in [
            ("g_cycle", "cycle"),
            ("g_week", "week"),
            ("g_length", "length"),
            ("g_weights", "weights"),
            ("g_rest", "rest"),
            ("g_min", "minimum"),
            ("g_stretch", "stretch"),
            ("g_carry", "carry"),
            ("g_speed", "speed"),
            ("g_steps", "steps"),
            ("g_count", "count"),
            ("g_stride", "stride"),
            ("g_name", "name"),
            ("g_members", "members"),
        ] {
            if !self.q[k].is_null() {
                v["options"][to] = self.q[k].clone()
            }
        }
        let metric: MetricId = serde_json::from_value(v["metric"].clone())?;
        let spec = metric.goal(self.lang);
        if !spec
            .scopes
            .contains(&v["scope"].as_str().unwrap_or_default())
        {
            v["scope"] = json!(spec.scopes[0]);
            v["books"] = json!([])
        }
        if v["rule"].as_str().unwrap_or_default().is_empty()
            && let Some((rule, label)) = spec.rules.first()
        {
            v["rule"] = json!(rule);
            v["label"] = json!(label)
        }
        // A quantity that only stands at a level has no repeating budget.
        if spec.stock
            || v["lifetime"] == true
            || matches!(metric, MetricId::Book | MetricId::Series)
        {
            v["options"]["cycle"] = json!("Once")
        }
        let cycle: Cycle =
            serde_json::from_value(v["options"]["cycle"].clone()).unwrap_or_default();
        let o = v["options"].as_object_mut().unwrap();
        // Only what this kind of goal can hold is sent.
        if metric != MetricId::Volume {
            o.remove("speed");
        }
        if cycle != Cycle::Once || matches!(metric, MetricId::Book | MetricId::Series) {
            for k in ["steps", "count", "stride"] {
                o.remove(k);
            }
        }
        if matches!(cycle, Cycle::Once | Cycle::Rolling)
            || !matches!(
                metric,
                MetricId::Reading | MetricId::Listening | MetricId::Volume
            )
        {
            o.remove("carry");
        }
        if cycle != Cycle::Week {
            o.remove("week");
        } else if !o.contains_key("week") {
            let default_week = self.req["tracker"]["week_start"]
                .as_u64()
                .map(|n| (n as usize).min(6) + 1)
                .unwrap_or(1);
            o.insert("week".into(), json!(default_week.to_string()));
        }
        if !matches!(cycle, Cycle::Fixed | Cycle::Rolling) {
            o.remove("length");
        }
        let start = v["start"].as_str().unwrap_or_default().to_owned();
        let from = if self.s("g_from").is_empty() {
            let mut day = start.clone().max(format_ymd(self.today));
            if cycle == Cycle::Once
                && let Some(end) = v["deadline"].as_str().filter(|s| !s.is_empty())
                && day.as_str() > end
            {
                day = end.to_owned().max(start.clone());
            }
            day
        } else {
            self.s("g_from").to_owned()
        };
        let id = base
            .map_or("", |r| r["id"].as_str().unwrap_or_default())
            .to_owned();
        let mut req = self.req.clone();
        req["page"] = Value::Null;
        req["action"] = json!("preview");
        req["draft"] = v.clone();
        req["id"] = json!(id);
        req["effective"] = if id.is_empty() {
            Value::Null
        } else {
            json!(from)
        };
        let (preview, error) = match command(self.c, &req, self.shelf) {
            Ok(mut out) => (out["preview"].take(), String::new()),
            Err(e) => (Value::Null, e.to_string()),
        };
        let def = make(&v, self.lang).ok();
        Ok(Draft {
            v,
            metric,
            cycle,
            id,
            from,
            preview,
            error,
            def,
        })
    }
    fn field(&self, key: &str, label: impl ToString, value: impl ToString, kind: &str) -> Value {
        let label = label.to_string();
        // The unit stands beside the number.
        let (label, unit) = match label.rsplit_once(" · ") {
            Some((l, u)) if kind == "number" => (l.to_owned(), u.to_owned()),
            _ => (label, String::new()),
        };
        json!({"key":key,"label":label,"unit":unit,"value":value.to_string(),"kind":kind})
    }
    fn head(&self, title: &str, back: (&str, &str)) -> Board {
        let mut b = Board::new(title);
        let goal = self.q["goal"].clone();
        let mut back_btn = button(back.0, fresh(json!({"tab":back.1,"goal":goal})), false);
        back_btn["nav"] = json!(true);
        b.set("back", back_btn);
        b
    }

    fn mine(&self) -> Result<Value> {
        let filters = [
            ("Active", "Active goals"),
            ("Upcoming", "Upcoming"),
            ("Completed", "Completed"),
            ("Missed", "Missed"),
            ("Archived", "Archived"),
            ("All", "All goals"),
        ];
        let now = match self.s("g_filter") {
            "" => "Active",
            f => f,
        };
        let shown = self
            .rows()
            .iter()
            .filter(|r| {
                let s = r["status"].as_str().unwrap_or_default();
                now == "All"
                    || s == now
                    || now == "Active" && matches!(s, "Paused" | "Awaiting data")
            })
            .collect::<Vec<_>>();
        let mut b = Board::new("My goals");
        b.set(
            "scope",
            json!({"label":filters.iter().find(|f| f.0==now).map_or("Active goals",|f| f.1),
            "menu":filters.map(|f| button(f.1,json!({"g_filter":f.0}),f.0==now))}),
        );
        let late = shown.iter().filter(|r| troubled(r)).count();
        let ok = shown.len() - late;
        let word = |n: usize| match n {
            1 => "One".to_owned(),
            2 => "Two".into(),
            3 => "Three".into(),
            4 => "Four".into(),
            n => n.to_string(),
        };
        let sub = match (ok, late) {
            _ if now != "Active" || shown.is_empty() => String::new(),
            (n, 0) => format!(
                "{} on track",
                if n == 1 {
                    "It is".into()
                } else {
                    format!("All {n}")
                }
            ),
            (0, n) => format!(
                "{} need{} attention",
                word(n),
                if n == 1 { "s" } else { "" }
            ),
            (a, n) => format!(
                "{} on track · {} need{} attention",
                word(a),
                word(n),
                if n == 1 { "s" } else { "" }
            ),
        };
        let what = if now == "All" {
            "goal".into()
        } else {
            format!("{} goal", now.to_lowercase())
        };
        b.put("top", json!({"value":plural(shown.len(),&what),"sub":sub,"button":to("+ New goal","New goal")}));
        if self.rows().is_empty() {
            b.put("note", json!({"icon":"target","title":"Set your first goal","text":"Choose minutes a day, a book to finish or a number of known words.","button":to("Create a goal","New goal")}));
        } else if shown.is_empty() {
            b.put("note", json!({"text":"No goals in this view.","button":button("Show all goals",json!({"g_filter":"All"}),false)}));
        }
        b.put("meters", json!({"items":shown.iter().enumerate().map(|(i,r)| self.meter(r,TONES[i%3])).collect::<Vec<_>>()}));
        b.put("foot", json!({"narrow":true,"title":"","sub":plural(shown.len(),&what),"button":button("All goal statuses",json!({"g_filter":"All"}),false)}));
        let pinned = self
            .rows()
            .iter()
            .find(|r| r["pinned"] == true && r["status"] != "Archived");
        let pick = self
            .live()
            .map(|r| {
                let on = r["pinned"] == true;
                let mut b = send(
                    r["card"]["title"].as_str().unwrap_or_default(),
                    json!({"action":if on {"unpin"} else {"pin"},"id":r["id"]}),
                );
                b["on"] = json!(on);
                b
            })
            .collect::<Vec<_>>();
        if let Some(r) =
            pinned.or_else(|| self.rows().iter().find(|r| r["id"] == self.out["selected"]))
        {
            let d = self.def(r).ok_or("Goal unavailable")?;
            let e = &r["evaluation"];
            let unit = self.unit(d.metric);
            let goal = match d.plan.cycle {
                Cycle::Once => aim(&d, d.target),
                c => format!("{} / {}", amount(d.target, unit), cycle_word(c)),
            };
            let mut facts = vec![fact("Goal", goal)];
            if let Some(n) = e["value"].as_i64() {
                facts.push(fact(
                    if matches!(d.metric, MetricId::Reading) {
                        "Read so far"
                    } else {
                        "So far"
                    },
                    amount(n, unit),
                ))
            }
            let need = r["card"]["need"].as_str().unwrap_or_default();
            if !need.is_empty() {
                facts.push(fact("Pace needed", need))
            }
            b.side(("bookmark", if r["pinned"] == true { "Pinned to Home" } else { "On Home now" }), r["card"]["title"].as_str().unwrap_or_default(),
                r["card"]["left"].as_str().unwrap_or_default(), facts,
                button("View goal", json!({"tab":"Goal detail","goal":r["id"]}), false),
                json!({"label":if r["pinned"] == true {"Change pinned goal"} else {"Pin a goal"},"menu":pick}));
        }
        let mut done = reached(self.c, self.lang, self.today)?;
        done.reverse();
        b.list("Completed", button("See all", json!({"g_filter":"Completed"}), false), done.iter().take(if self.q["g_filter"]=="Completed" {50} else {3}).map(|r|
            json!({"icon":"trophy","tone":"green","title":r.name,"sub":format!("{}{}",on_date(r.day,self.today),timing(r.day,r.due)),"value":"Reached",
                "button":button("View goal",json!({"tab":"Goal detail","goal":r.id}),false)})).collect());
        b.links(
            "Plan ahead",
            vec![
                link(
                    "calendar",
                    "Schedules and breaks",
                    to("Schedules and breaks", "Schedules"),
                ),
                link(
                    "target",
                    "Combine goals",
                    to("Combine goals", "Combined goals"),
                ),
                link(
                    "chart",
                    "Try a different schedule",
                    to("Try a different schedule", "Try schedule"),
                ),
            ],
        );
        Ok(b.0)
    }
    fn meter(&self, r: &Value, tone: &str) -> Value {
        let c = &r["card"];
        let status = r["status"].as_str().unwrap_or_default();
        json!({"label":c["title"],"value":c["value"],"n":c["n"],"tone":tone,
            "note":if status=="Active" {Value::Null} else {json!(status)},
            "button":button("View goal",json!({"tab":"Goal detail","goal":r["id"]}),false)})
    }

    fn detail(&self) -> Result<Value> {
        let id = self.s("goal");
        let Some(r) = self
            .row(id)
            .or_else(|| self.row(self.out["selected"].as_str().unwrap_or_default()))
        else {
            return self.mine();
        };
        let id = r["id"].as_str().unwrap_or_default().to_owned();
        let d = self.def(r).ok_or("Goal unavailable")?;
        let e = &r["evaluation"];
        let c = &r["card"];
        let unit = self.unit(d.metric);
        let combined = d.metric == MetricId::Combined;
        let deadline = e["deadline_day"].as_i64().map(|n| n as i32).or(d.deadline);
        let mut b = self.head(
            c["title"].as_str().unwrap_or_default(),
            ("My goals", "Goals"),
        );
        b.set("scope", json!({"label":match d.scope.as_str() {"language" if unit=="words" => "All sources".into(),"language"=>"All books".to_owned(),_=>d.label.clone()},
            "menu":self.others("Goal detail",&id,|_| true)}));
        let mut sub = c["left"].as_str().unwrap_or_default().to_owned();
        if let (Some(n), Some(day)) = (e["remaining"].as_i64().filter(|n| *n > 0), deadline)
            && !d.metric.decreasing()
            && !combined
        {
            sub = format!("{} to go · Due {}", qty(n, unit), on_date(day, self.today))
        }
        b.put("top", json!({"value":c["value"].as_str().unwrap_or_default().trim_end_matches(" words"),"sub":sub,"right":c["percent"],"tone":"accent"}));
        b.put("meter", json!({"n":c["n"]}));
        if let Some(what) = self.q["g_confirm"].as_str() {
            let (text, label) = if what == "delete" {
                (
                    "Delete this goal and its history on every synced device? This cannot be undone.",
                    "Delete goal",
                )
            } else {
                (
                    "Work this result out again from today's records and replace the stored outcome?",
                    "Recalculate",
                )
            };
            let mut yes = send(label, json!({"action":what,"id":id,"confirm":true}));
            yes["danger"] = json!(what == "delete");
            yes["primary"] = json!(true);
            b.put("note", json!({"tone":if what=="delete" {"red"} else {"yellow"},"icon":"warning","text":text}));
            b.put(
                "buttons",
                json!({"buttons":[button("Cancel",json!({"g_confirm":null}),false),yes]}),
            );
        }
        if combined {
            let members = list(r, "children");
            b.put("meters", json!({"items":members.iter().enumerate().map(|(i,m)| member(m,i)).collect::<Vec<_>>()}));
        } else {
            if d.metric == MetricId::Book
                && let Some(book) = d.books.iter().next()
            {
                b.put("foot", json!({"title":"","sub":"Finished when its last page is read or it is marked read","button":{"label":"Continue reading","action":"book","book":book}}));
            } else if d.metric != MetricId::Series {
                b.put("lines", self.course(r, &d));
            }
        }
        let eta = e["eta"].as_i64().map(|n| n as i32);
        let crossed = e["outcome"]["crossed"].as_i64().map(|n| n as i32);
        let early = |day: i32| {
            deadline.map_or(String::new(), |end| match end - day {
                0 => "on the last day".into(),
                n => format!(
                    "{} {}",
                    plural(n.unsigned_abs() as usize, "day"),
                    if n > 0 { "early" } else { "late" }
                ),
            })
        };
        let mut facts = vec![];
        if let Some(day) = deadline {
            facts.push(fact("Target date", on_date(day, self.today)))
        } else if d.plan.cycle != Cycle::Once {
            facts.push(fact(
                "Repeats",
                format!("Every {}", cycle_word(d.plan.cycle)),
            ))
        }
        let per = |n: f64| a_day(n, unit);
        if let Some(n) = e["today_work"]
            .as_f64()
            .filter(|n| *n > 0.)
            .or_else(|| e["required"].as_f64().filter(|n| *n > 0.))
            .filter(|_| !matches!(d.metric, MetricId::Book))
        {
            facts.push(fact("Required pace", per(n)))
        }
        if let Some(n) = e["rate"].as_f64() {
            let mut f = fact("Recent pace", per(n));
            let cal_need = deadline
                .zip(e["remaining"].as_f64())
                .filter(|(_, rem)| *rem > 0.)
                .map(|(end, rem)| rem / (end - self.today.max(d.start) + 1).max(1) as f64)
                .or_else(|| e["required"].as_f64());
            f["tone"] = json!(if cal_need.is_none_or(|need| n >= need) {
                "green"
            } else {
                "yellow"
            });
            facts.push(f)
        }
        let archived = r["status"] == "Archived";
        let (value, about) = match (crossed, eta) {
            (Some(day), _) => (
                on_date(day, self.today),
                format!("Reached{}", timing(day, deadline)),
            ),
            (None, Some(day)) => {
                let w = early(day);
                (
                    on_date(day, self.today),
                    format!(
                        "Expected finish{}{w}",
                        if w.is_empty() { "" } else { " · " }
                    ),
                )
            }
            _ if archived => ("Archived".into(), "Restore it to continue".into()),
            _ => (
                r["status"].as_str().unwrap_or_default().to_owned(),
                if d.metric.ratio() {
                    "A rate has no forecast".into()
                } else if combined {
                    "Finishes with its last member".into()
                } else {
                    "Not enough recent days for an estimate".into()
                },
            ),
        };
        let when = match crossed.or(eta) {
            Some(day) => early(day),
            None if self.today < d.start => {
                format!(
                    "starts in {}",
                    plural((d.start - self.today) as usize, "day")
                )
            }
            None => String::new(),
        };
        b.put("foot", json!({"narrow":true,"title":"","sub":format!("{value} · {when}").trim_end_matches(" · ").to_owned(),
            "button":to("Try another schedule","Try schedule")}));
        let way = if archived {
            send("Restore goal", json!({"action":"restore","id":id}))
        } else if combined {
            button(
                "Edit members",
                fresh(json!({"tab":"Combined goals","goal":id,"g_open":"members"})),
                false,
            )
        } else if d.metric.stock()
            || d.plan.cycle == Cycle::Once && !matches!(d.metric, MetricId::Book | MetricId::Series)
        {
            if matches!(d.metric, MetricId::Vocabulary | MetricId::MatureWords) {
                button(
                    "Try a different schedule",
                    fresh(json!({"tab":"What if"})),
                    false,
                )
            } else {
                button(
                    "Change milestones",
                    fresh(json!({"tab":"Milestones","goal":id})),
                    false,
                )
            }
        } else {
            button(
                "Change the schedule",
                fresh(json!({"tab":"Schedules","goal":id})),
                false,
            )
        };
        b.side(("target", "Pace and deadline"), value, about, facts, way,
            button("Change goal", fresh(json!({"tab":if combined {"Combined goals"} else {"Goal"},"goal":id,"g_open":if combined {json!("members")} else {Value::Null}})), false));
        // Reached parts of this goal, then what is still ahead.
        let steps = self.steps(r, &d);
        if steps.is_empty() {
            let mut past = reached(self.c, self.lang, self.today)?
                .into_iter()
                .filter(|x| x.id == id)
                .collect::<Vec<_>>();
            past.reverse();
            b.list("Reached", Value::Null, past.iter().take(if self.q["g_all"] == true {200} else {4}).map(|x| json!({"icon":"trophy","tone":"green","title":x.name,
                "sub":format!("{}{}",on_date(x.day,self.today),timing(x.day,x.due)),"value":"Done","button":button("View day",json!({"tab":"Calendar","shown":x.day,"day":x.day}),false)})).collect());
        } else {
            b.list(
                "Milestones",
                button(
                    "See all",
                    fresh(json!({"tab":"Milestones","goal":id})),
                    false,
                ),
                steps,
            );
        }
        let mut tools = vec![];
        if let Some(l) = r["link"]["label"].as_str() {
            tools.push(link(
                "chart",
                l,
                button(l, fresh(r["link"]["query"].clone()), false),
            ))
        } else if matches!(d.metric, MetricId::Vocabulary | MetricId::NetGrowth) {
            tools.push(link(
                "chart",
                "Word growth",
                to("Word growth", "Vocabulary"),
            ))
        } else if d.metric == MetricId::Book || d.metric == MetricId::Coverage {
            tools.push(link(
                "target",
                "Prepare to read",
                button(
                    "Prepare to read",
                    fresh(json!({"tab":"Prepare","book":d.books.iter().next()})),
                    false,
                ),
            ))
        } else {
            tools.push(link(
                "hourglass",
                "Time breakdown",
                to("Time breakdown", "Time"),
            ))
        }
        if d.metric.stock()
            || d.plan.cycle == Cycle::Once
                && !combined
                && !matches!(d.metric, MetricId::Book | MetricId::Series)
        {
            tools.push(link(
                "calendar",
                "Edit milestones",
                button(
                    "Edit milestones",
                    fresh(json!({"tab":"Milestones","goal":id})),
                    false,
                ),
            ))
        } else if !combined {
            tools.push(link(
                "calendar",
                "Schedule and breaks",
                button(
                    "Schedule and breaks",
                    fresh(json!({"tab":"Schedules","goal":id})),
                    false,
                ),
            ))
        }
        let mut manage = vec![];
        if archived {
            manage.push(send("Restore", json!({"action":"restore","id":id})))
        } else {
            manage.push(send(
                if r["pinned"] == true {
                    "Unpin from Home"
                } else {
                    "Pin to Home"
                },
                json!({"action":if r["pinned"]==true {"unpin"} else {"pin"},"id":id}),
            ));
            manage.push(send(
                if r["paused"] == true {
                    "Resume"
                } else {
                    "Pause"
                },
                json!({"action":if r["paused"]==true {"resume"} else {"pause"},"id":id}),
            ));
            manage.push(send("Archive", json!({"action":"archive","id":id})));
        }
        manage.push(send("Duplicate", json!({"action":"duplicate","id":id})));
        if !archived {
            manage.push(button(
                "Recalculate…",
                json!({"g_confirm":"correct"}),
                false,
            ))
        }
        let mut gone = button("Delete…", json!({"g_confirm":"delete"}), false);
        gone["danger"] = json!(true);
        manage.push(gone);
        tools.push(json!({"icon":"pencil","title":"Manage this goal","menu":manage}));
        b.links("Goal tools", tools);
        let open = self.q["g_open"] == "notes";
        b.put("fold", json!({"label":"How this is worked out","open":open,"button":button("How this is worked out",json!({"g_open":if open {Value::Null} else {json!("notes")}}),open)}));
        if open {
            let mut lines = list(r, "notes")
                .iter()
                .filter_map(|n| n.as_str().map(str::to_owned))
                .collect::<Vec<_>>();
            for k in ["detail", "forecast"] {
                if let Some(s) = r["labels"][k].as_str().filter(|s| !s.is_empty()) {
                    lines.push(s.to_owned())
                }
            }
            for v in list(r, "versions") {
                let day = on_date(v["effective"].as_i64().unwrap_or(0) as i32, self.today);
                if let Ok(d) = serde_json::from_value::<GoalDefinition>(v["definition"].clone()) {
                    let rule = match (d.metric, d.plan.cycle) {
                        (MetricId::Combined, _) => plural(d.plan.members.len(), "required goal"),
                        (_, Cycle::Once) => format!(
                            "{}{}",
                            qty(d.target, unit),
                            d.deadline.map_or(String::new(), |x| format!(
                                " by {}",
                                on_date(x, self.today)
                            ))
                        ),
                        (_, c) => format!("{} per {}", qty(d.target, unit), cycle_word(c)),
                    };
                    lines.push(format!("From {day} · {rule}"))
                }
            }
            b.put("text", json!({"lines":lines}));
            if !combined {
                b.put("lines", whole(r, self.s("g_hide")));
            }
        }
        Ok(b.0)
    }
    /// Milestones as list items, the reached ones first.
    fn steps(&self, r: &Value, d: &GoalDefinition) -> Vec<Value> {
        let now = r["evaluation"]["value"].as_i64();
        let mut next = true;
        list(r, "steps")
            .iter()
            .map(|s| {
                let (day, n) = (s[0].as_i64().unwrap_or(0) as i32, s[1].as_i64().unwrap_or(0));
                let title = aim(d, n);
                let goto = button("Milestones", fresh(json!({"tab":"Milestones","goal":r["id"]})), false);
                if let Some(at) = s[2].as_i64() {
                    let at = at as i32;
                    return json!({"icon":"trophy","tone":"green","title":title,"sub":format!("Reached {}{}",on_date(at,self.today),timing(at,Some(day))),"value":"Done","button":goto});
                }
                let share = now.map_or(0., |v| v as f64 / n.max(1) as f64).clamp(0., 1.);
                let first = std::mem::take(&mut next);
                json!({"icon":"target","tone":if first {"accent"} else {"lavender"},"title":title,
                    "sub":format!("{} {}",if day < self.today {"Was due"} else if first {"Next deadline ·"} else {"Due"},on_date(day,self.today)),
                    "value":format!("{:.0}%",(share*100.).floor()),"bar":share,"button":goto})
            })
            .collect()
    }
    /// What was recorded, where it is heading and what the deadline asks.
    fn course(&self, r: &Value, d: &GoalDefinition) -> Value {
        let e = &r["evaluation"];
        let pair = |v: &Value| Some((v[0].as_i64()? as i32, v[1].as_f64()?));
        let points = list(e, "points")
            .iter()
            .filter_map(pair)
            .collect::<Vec<_>>();
        let Some(&(last, now)) = points.last() else {
            return json!({"series":[],"empty":"No records yet"});
        };
        let first = points[0].0;
        let end = e["deadline_day"].as_i64().map(|n| n as i32).or(d.deadline);
        let target = e["target"].as_f64().unwrap_or(d.target as f64);
        let eta = e["eta"].as_i64().map(|n| n as i32);
        let to = [
            Some(last),
            end,
            eta.filter(|x| *x < last + 1100),
            Some(self.today),
        ]
        .into_iter()
        .flatten()
        .max()
        .unwrap()
        .max(first + 1);
        let open = e["outcome"]["crossed"].is_null();
        let low = points.iter().map(|p| p.1).fold(target, f64::min);
        let high = points.iter().map(|p| p.1).fold(target, f64::max);
        // A level far above zero shows its own range; negative metrics keep their floor.
        let low = if d.metric.stock() && low > high * 0.4 {
            low - (high - low) * 0.1
        } else if low < 0. {
            low
        } else {
            0.
        };
        let (ticks, low, high) = lexicon::board::scale(low, high, 3);
        let x = |day: i32| (day - first) as f64 / (to - first) as f64;
        let y = |n: f64| ((n - low) / (high - low)).clamp(0., 1.);
        let mut series = vec![
            json!({"label":"Recorded","tone":"accent","dot":"last","points":points.iter().map(|p| [x(p.0),y(p.1)]).collect::<Vec<_>>()}),
        ];
        if open && let Some(day) = eta.filter(|day| *day <= to) {
            let path = list(e, "path")
                .iter()
                .filter_map(pair)
                .filter(|p| p.0 > last && p.0 <= day)
                .map(|p| [x(p.0), y(p.1)])
                .collect::<Vec<_>>();
            let mut line = vec![[x(last), y(now)]];
            line.extend(path);
            line.push([x(day), y(target)]);
            series.push(
                json!({"label":"Expected","tone":"blue","dash":true,"dot":"last","points":line}),
            )
        }
        if open && let Some(day) = end.filter(|day| *day > last) {
            series.push(json!({"label":"Required","tone":"yellow","dash":true,"dot":"last","points":[[x(last),y(now)],[x(day),y(target)]]}))
        }
        let unit = self.unit(d.metric);
        let stops = points.iter().map(|p| json!({"x":x(p.0),"y":y(p.1),"say":format!("{} · {}",on_date(p.0,self.today),qty(p.1 as i64,unit)),
            "patch":{"tab":"Calendar","shown":p.0,"day":p.0}})).collect::<Vec<_>>();
        json!({"series":series,"legend":true,"ticks":ticks,"stops":stops,"xs":lexicon::board::dates_along(first,to,self.today)})
    }

    fn picker(&self) -> Result<Value> {
        let mut b = self.head("New goal", ("My goals", "Goals"));
        b.set("tall", json!(true));
        let all = self.q["g_open"] == "all";
        b.set("scope", json!({"label":if all {"Every measure"} else {"All goals"},"menu":[button("Common goals",json!({"g_open":null}),!all),button("Every measure",json!({"g_open":"all"}),all)]}));
        b.put("head", json!({"title":"What would you like to do?"}));
        let text = self.s("g_find").to_lowercase();
        b.put(
            "find",
            json!({"key":"g_find","value":self.s("g_find"),"label":"Find a goal or measure"}),
        );
        let monday = self.today + (7 - weekday(self.today) as i32) % 7;
        let start = format_ymd(monday);
        let known = self
            .rows()
            .iter()
            .filter(|r| r["definition"]["metric"] == "Vocabulary")
            .find_map(|r| r["evaluation"]["value"].as_i64())
            .or(self.req["known"].as_i64())
            .unwrap_or(0);
        let words = ((known + 250) / 500 + 1) * 500;
        let ahead = self.today + 60;
        let workdays = json!({"tab":"Goal","g_new":true,"g_metric":"Reading","g_cycle":"Day","g_target":"20","g_weights":"1,1,1,1,1,0,0","g_start":start,"g_heading":"Read more"});
        let unit = self.lang.spec().count_unit.plural();
        let common = [
            (
                "hourglass",
                "Read more",
                "Read for 20 minutes on weekdays".to_owned(),
                workdays.clone(),
                "read time minutes daily habit weekday",
            ),
            (
                "book",
                "Finish a book",
                "Choose a book and a finish date".into(),
                json!({"tab":"Goal","g_new":true,"g_metric":"Book","g_scope":"book","g_life":true,"g_end":format_ymd(self.today+29),"g_heading":"Finish a book"}),
                "finish book novel deadline",
            ),
            (
                "cards",
                "Learn words",
                format!(
                    "Know {} words by {}",
                    count(words as u64),
                    lexicon::journal::month_name(ahead)
                        .split(' ')
                        .next()
                        .unwrap_or_default()
                ),
                json!({"tab":"Goal","g_new":true,"g_metric":"Vocabulary","g_target":words.to_string(),"g_end":format_ymd(ahead),"g_heading":"Learn words"}),
                "learn words vocabulary known",
            ),
            (
                "chart",
                "Read more comfortably",
                format!("Fewer lookups per 1,000 {unit}"),
                json!({"tab":"Goal","g_new":true,"g_metric":"Independence","g_target":"20","g_end":format_ymd(ahead),"g_heading":"Read more comfortably"}),
                "comfort lookups fluent independence easier",
            ),
            (
                "calendar",
                "Plan a year",
                "Combine reading and vocabulary goals".into(),
                json!({"tab":"Combined goals","g_open":"annual"}),
                "year annual plan combine",
            ),
        ];
        let measure = |m: &MetricId| {
            let g = m.goal(self.lang);
            let icon = match m {
                MetricId::Reading => "duration",
                MetricId::Fluency => "pace",
                MetricId::Listening => "headphones",
                MetricId::ActiveDays => "calendar",
                MetricId::Book | MetricId::Volume | MetricId::Coverage => "book",
                MetricId::Finished | MetricId::Series | MetricId::Accessible => "books",
                MetricId::Characters => "glyph",
                MetricId::Curriculum => "word-list",
                MetricId::Independence => "dictionary",
                MetricId::Cards => "add-card",
                MetricId::Combined => "combine-goals",
                _ => "vocabulary",
            };
            let stock = g.stock || matches!(m, MetricId::Book | MetricId::Series);
            json!({"glyph":icon,"title":g.name,"sub":g.evidence,"button":button(g.name,fresh(json!({"tab":"Goal","g_new":true,"g_metric":m,"g_heading":g.name,
                "g_cycle":if stock || g.minimum_days==0 {"Once"} else {"Week"},"g_target":match m {MetricId::Reading|MetricId::Listening=>"120".to_owned(),MetricId::Vocabulary|MetricId::MatureWords=>words.to_string(),MetricId::ActiveDays=>"5".into(),
                    MetricId::Coverage|MetricId::Curriculum=>"95".into(),MetricId::Volume=>"20000".into(),MetricId::Fluency=>"200".into(),MetricId::Characters=>"1500".into(),MetricId::NetGrowth=>"50".into(),_=>"10".into()},
                "g_end":if stock {json!(format_ymd(ahead))} else {Value::Null}})),false)})
        };
        let hit = |s: &str| {
            text.split_whitespace()
                .all(|w| s.to_lowercase().contains(w))
        };
        let metrics = MetricId::GOALS.iter().filter(|m| m.applies(self.lang));
        let mut rows = vec![];
        if !all {
            rows.extend(common.iter().filter(|c| text.is_empty() || hit(&format!("{} {} {}", c.1, c.2, c.4))).map(|c| json!({"glyph":c.0,"title":c.1,"sub":c.2,"button":button(c.1,fresh(c.3.clone()),false)})));
        }
        if all || !text.is_empty() {
            rows.extend(
                metrics
                    .filter(|m| {
                        let g = m.goal(self.lang);
                        hit(&format!("{} {} {}", g.name, g.evidence, g.unit))
                    })
                    .map(measure),
            )
        } else {
            rows.push(json!({"glyph":"list","title":"All goals","sub":"Browse every supported measure","button":button("All goals",json!({"g_open":"all"}),false)}))
        }
        if rows.is_empty() {
            b.put("note", json!({"text":"No goal matches this search.","button":button("Clear",json!({"g_find":null}),false)}));
        }
        b.put("rows", json!({"rows":rows}));
        b.side(
            ("target", "Suggested goal"),
            "20 min per day",
            "Read Monday through Friday",
            vec![
                fact("Weekly total", "1 h 40 min"),
                fact("First day", format!("{} {}", dow(monday), dm(monday))),
                fact("Weekends", "Rest"),
            ],
            button("Use this goal", fresh(workdays), false),
            button(
                "Start with a blank goal",
                fresh(json!({"tab":"Goal","g_new":true,"g_target":"","g_cycle":"Week"})),
                false,
            ),
        );
        b.links("Other options", vec![
            link("calendar", "Choose your schedule", button("Choose your schedule", fresh(json!({"tab":"Goal","g_new":true,"g_cycle":"Week","g_target":"120","g_open":"more","g_heading":"Read on your own schedule"})), false)),
            link("books", "Finish a series", button("Finish a series", fresh(json!({"tab":"Goal","g_new":true,"g_metric":"Series","g_scope":"series","g_life":true,"g_end":format_ymd(ahead),"g_heading":"Finish a series"})), false)),
            link("add-card", "Create Anki cards", button("Create Anki cards", fresh(json!({"tab":"Goal","g_new":true,"g_metric":"Cards","g_cycle":"Week","g_target":"20","g_heading":"Create Anki cards"})), false)),
        ]);
        Ok(b.0)
    }

    /// Books or series a goal can be about.
    fn subjects(&self, series: bool, now: &Value) -> Vec<Value> {
        let mut all = BTreeMap::<(String, String), Vec<&str>>::new();
        for r in list(self.req, "catalog") {
            let name = r[if series { "series" } else { "title" }]
                .as_str()
                .unwrap_or_default();
            let id = r["id"].as_str().unwrap_or_default();
            if !name.is_empty() && r["title"].is_string() {
                all.entry((
                    name.to_owned(),
                    if series { String::new() } else { id.to_owned() },
                ))
                .or_default()
                .push(id)
            }
        }
        all.into_iter()
            .map(|((name, _), ids)| {
                let on = json!(ids) == *now;
                button(&name, json!({"g_books":ids,"g_label":name}), on)
            })
            .collect()
    }
    fn weekdays(&self, d: &Draft, label: &str) -> Value {
        let mut w = d.def.as_ref().map_or([1; 7], |d| d.plan.weights);
        if d.def.is_none()
            && let Ok(p) = options::parse(&json!({"weights":d.v["options"]["weights"]}))
        {
            w = p.weights
        }
        let first = d.def.as_ref().map_or(0, |d| d.plan.monday_offset as usize) % 7;
        json!({"label":label,"days":(0..7).map(|i| {
            let i = (i + first) % 7;
            let mut next = w;
            next[i] = u8::from(w[i] == 0);
            json!({"label":(["M","T","W","T","F","S","S"][i]),"say":format!("{} · {}",(["Monday","Tuesday","Wednesday","Thursday","Friday","Saturday","Sunday"][i]),if w[i]>0 {"reading day"} else {"rest day"}),
                "on":w[i]>0,"patch":{"g_weights":next.map(|n| n.to_string()).join(",")}})
        }).collect::<Vec<_>>()})
    }
    fn save(&self, d: &Draft, label: &str) -> Value {
        let mut b = send(
            label,
            json!({"action":if d.id.is_empty() {"create"} else {"edit"},"draft":d.v,"id":d.id,"effective":d.from}),
        );
        if !d.error.is_empty()
            || d.v["target"].is_null()
                && d.metric != MetricId::Combined
                && !matches!(d.metric, MetricId::Book | MetricId::Series)
        {
            b["off"] = json!(true)
        }
        b
    }
    fn trouble(&self, b: &mut Board, d: &Draft) {
        if !d.error.is_empty() {
            let blank = d.error.starts_with("invalid type")
                || d.v["target"].is_null() && d.metric != MetricId::Combined;
            b.put("note", json!({"tone":"red","text":if blank {"Enter a target as a whole number."} else {d.error.as_str()}}));
        }
    }
    fn editor(&self) -> Result<Value> {
        let base = if self.q["g_new"] == true {
            None
        } else {
            self.row(self.s("goal"))
        };
        let d = self.draft(base)?;
        let spec = d.metric.goal(self.lang);
        let finish = matches!(d.metric, MetricId::Book | MetricId::Series);
        let mut b = if base.is_some() {
            self.head("Change goal", ("Goal", "Goal detail"))
        } else {
            self.head("Create a goal", ("New goal", "New goal"))
        };
        b.set("tall", json!(true));
        b.set("scope", json!({"label":spec.name,"menu":MetricId::GOALS.iter().filter(|m| m.applies(self.lang)).map(|m| {
            button(m.goal(self.lang).name,json!({"g_metric":m,"g_scope":null,"g_books":null,"g_label":null,"g_rule":null,"g_life":null,"g_cycle":null,"g_carry":null,"g_steps":null,"g_heading":m.goal(self.lang).name}),*m==d.metric)
        }).collect::<Vec<_>>()}));
        let heading = match self.s("g_heading") {
            "" => base
                .and_then(|r| r["card"]["title"].as_str())
                .unwrap_or(spec.name),
            h => h,
        };
        b.put("head", json!({"title":heading}));
        let unit = short(spec.unit);
        let weights = d.v["options"]["weights"]
            .as_str()
            .unwrap_or("1,1,1,1,1,1,1")
            .to_owned();
        let repeats: [(&str, &str, Option<&str>); 11] = [
            ("Every day", "Day", Some("1,1,1,1,1,1,1")),
            ("Weekdays", "Day", Some("1,1,1,1,1,0,0")),
            ("Weekends", "Day", Some("0,0,0,0,0,1,1")),
            ("Every week", "Week", None),
            ("Every month", "Month", None),
            ("Every quarter", "Quarter", None),
            ("Every year", "Year", None),
            ("Every few days", "Fixed", None),
            ("Any recent days", "Rolling", None),
            ("Once, by a date", "Once", None),
            ("Lifetime total", "Once", None),
        ];
        let life = d.v["lifetime"] == true;
        let cycle = serde_json::to_value(d.cycle)?;
        let current = |r: &(&str, &str, Option<&str>)| match r.0 {
            "Lifetime total" => life,
            _ => !life && cycle == r.1 && r.2.is_none_or(|w| w == weights),
        };
        let word = repeats
            .iter()
            .find(|r| current(r))
            .map_or("Chosen days", |r| r.0);
        let target = if self.q["g_target"].is_null() {
            d.v["target"]
                .as_i64()
                .map(|n| n.to_string())
                .unwrap_or_default()
        } else {
            self.s("g_target").to_owned()
        };
        let mut first = vec![];
        if finish {
            let what = if d.metric == MetricId::Book {
                "Book"
            } else {
                "Series"
            };
            let name = d.v["label"]
                .as_str()
                .filter(|s| !s.is_empty())
                .unwrap_or("Choose…");
            b.put("pick", json!({"label":what,"value":name,"menu":self.subjects(d.metric==MetricId::Series,&d.v["books"])}));
        } else {
            let label = match d.cycle {
                Cycle::Day => "Daily goal".into(),
                Cycle::Week => "Weekly goal".into(),
                Cycle::Month => "Monthly goal".into(),
                Cycle::Year => "Yearly goal".into(),
                _ if d.metric.decreasing() => "At most".to_owned(),
                _ => "Target".into(),
            };
            first.push(self.field("g_target", format!("{label} · {unit}"), target, "number"));
            if !spec.stock {
                first.push(json!({"label":"Repeat","value":word,"menu":repeats.iter().map(|r| {
                    let mut p = json!({"g_cycle":r.1,"g_life":r.0=="Lifetime total"});
                    if let Some(w) = r.2 { p["g_weights"] = json!(w) }
                    if r.1=="Once" && d.v["deadline"].is_null() { p["g_end"] = json!(format_ymd(self.today+29)) }
                    button(r.0,p,current(r))
                }).collect::<Vec<_>>()}))
            }
            b.put("fields", json!({"fields":first}));
        }
        if !spec.stock || d.cycle != Cycle::Once {
            b.put("days", self.weekdays(&d, ""));
        }
        let mut dates = vec![self.field(
            "g_start",
            "Start date",
            d.v["start"].as_str().unwrap_or_default(),
            "date",
        )];
        dates.push(if d.cycle == Cycle::Once {
            self.field("g_end", "End date", d.v["deadline"].as_str().unwrap_or_default(), "date")
        } else {
            json!({"label":"End date","value":"No end date","menu":[button("No end date",json!({}),true),button("On a date…",json!({"g_cycle":"Once","g_end":format_ymd(self.today+29)}),false)]})
        });
        b.put("fields", json!({"fields":dates}));
        if matches!(d.metric, MetricId::Reading | MetricId::Listening) {
            b.put("choice", json!({"label":"What to count","buttons":[button("Silent reading",json!({"g_metric":"Reading"}),d.metric==MetricId::Reading),button("Listening",json!({"g_metric":"Listening"}),d.metric==MetricId::Listening)]}));
        }
        if !spec.rules.is_empty() {
            let rule = &d.v["rule"];
            let known = spec
                .rules
                .iter()
                .find(|r| r.0 == *rule)
                .map(|r| r.1.clone());
            b.put("pick", json!({"label":"Rule","value":known.unwrap_or_else(|| d.v["label"].as_str().filter(|s| !s.is_empty()).unwrap_or("Custom rule").into()),
                "menu":spec.rules.iter().map(|r| button(&r.1,json!({"g_rule":r.0,"g_label":r.1}),r.0==*rule)).collect::<Vec<_>>()}));
        }
        let more = self.q["g_open"] == "more";
        if spec.scopes.len() > 1 && (more || d.v["scope"] != "language") {
            let scope = d.v["scope"].as_str().unwrap_or_default();
            let mut menu = vec![button(
                "All books",
                json!({"g_scope":"language","g_books":[],"g_label":""}),
                scope == "language",
            )];
            for (series, k) in [(false, "book"), (true, "series")] {
                menu.extend(
                    self.subjects(series, &d.v["books"])
                        .into_iter()
                        .map(|mut b| {
                            b["patch"]["g_scope"] = json!(k);
                            b["on"] = json!(b["on"] == true && scope == k);
                            if series {
                                b["label"] = json!(format!(
                                    "Series · {}",
                                    b["label"].as_str().unwrap_or_default()
                                ))
                            }
                            b
                        }),
                )
            }
            b.put("pick", json!({"label":"Books","value":if scope=="language" {"All books"} else {d.v["label"].as_str().unwrap_or("Choose…")},"menu":menu}));
        }
        if base.is_some() {
            b.put(
                "fields",
                json!({"fields":[self.field("g_from","Change from",&d.from,"date")]}),
            );
        }
        b.put("fold", json!({"label":"More options","open":more,"button":button("More options",json!({"g_open":if more {Value::Null} else {json!("more")}}),more)}));
        if more {
            self.options(&mut b, &d)
        }
        self.trouble(&mut b, &d);
        let days = d
            .def
            .as_ref()
            .map(|x| {
                week(
                    x,
                    x.start.max(if d.cycle == Cycle::Once {
                        self.today
                    } else {
                        x.start
                    }),
                    d.preview["required"].as_f64(),
                )
            })
            .unwrap_or_default();
        let sum = days.iter().filter_map(|x| x.1).sum::<f64>().round() as i64;
        let rest = days.iter().filter(|x| x.2).count();
        let sign = days
            .first()
            .map(|x| format!("Starting {}, {}", lexicon::journal::weekday(x.0), dm(x.0)));
        let flow = !spec.stock && !finish && !d.metric.ratio();
        if flow && let Some(s) = sign {
            let each = days
                .iter()
                .filter_map(|x| x.1.filter(|n| *n > 0.))
                .next()
                .map_or(0, up);
            b.put("result", json!({"narrow":true,"title":s,"text":format!("{} each {} · {} a week",qty(each,spec.unit),if word=="Weekdays" {"weekday"} else {"reading day"},amount(sum,spec.unit))}));
        } else if let Some(s) = d.preview["description"].as_str() {
            b.put("result", json!({"narrow":true,"title":heading,"text":s}));
        }
        let leave = if base.is_some() {
            button("Cancel", fresh(json!({"tab":"Goal detail"})), false)
        } else {
            button("Cancel", fresh(json!({"tab":"Goals"})), false)
        };
        b.put("ends", json!({"cancel":leave,"go":self.save(&d,if base.is_some() {"Save changes"} else {"Create goal"})}));
        let plan = button(
            "Preview schedule",
            json!({"g_open":if more {Value::Null} else {json!("more")}}),
            false,
        );
        if flow {
            let facts = days
                .iter()
                .filter(|x| !x.2)
                .take(3)
                .map(|x| {
                    fact(
                        &format!("{} {}", dow(x.0), dm(x.0)),
                        x.1.map_or("–".into(), |n| qty(up(n), spec.unit)),
                    )
                })
                .collect();
            b.side(
                ("calendar", "Your first week"),
                amount(sum, spec.unit),
                if word == "Weekdays" {
                    format!(
                        "{} each weekday",
                        qty(
                            days.iter()
                                .find_map(|x| x.1.filter(|n| *n > 0.))
                                .map_or(0, up),
                            spec.unit
                        )
                    )
                } else {
                    format!("{} a week", plural(7 - rest, "reading day"))
                },
                facts,
                plan,
                button(
                    if word == "Weekdays" {
                        "Weekends are rest days".to_owned()
                    } else {
                        format!("{} off a week", plural(rest, "day"))
                    },
                    json!({"g_open":"more"}),
                    false,
                ),
            );
        } else {
            let e = &d.preview;
            let mut facts = vec![];
            if let Some(n) = e["value"].as_i64() {
                facts.push(fact("Now", qty(n, spec.unit)))
            }
            if let Some(n) = e["remaining"].as_i64() {
                facts.push(fact("To go", qty(n, spec.unit)))
            }
            if let Some(n) = e["today_work"].as_f64().filter(|n| *n > 0.) {
                facts.push(fact("Pace needed", a_day(n, spec.unit)))
            }
            let eta = e["eta"].as_i64().map(|n| n as i32);
            b.side(
                ("calendar", "What it takes"),
                eta.map_or("No estimate yet".into(), |x| on_date(x, self.today)),
                if eta.is_some() {
                    "Expected at your usual pace"
                } else {
                    spec.evidence
                },
                facts,
                plan,
                Value::Null,
            );
        }
        b.links("Customize", vec![
            link("calendar", "Plan breaks", button("Plan breaks", json!({"g_open":"more"}), false)),
            link("pencil", "Set different daily targets", button("Set different daily targets", json!({"g_open":"more"}), false)),
            json!({"icon":"info","title":format!("What counts as {}?",if d.metric==MetricId::Reading {"reading"} else {"progress"}),"menu":[json!({"label":spec.evidence,"off":true})]}),
        ]);
        Ok(b.0)
    }
    /// Thresholds, weights, breaks and milestones of a draft.
    fn options(&self, b: &mut Board, d: &Draft) {
        let o = &d.v["options"];
        let g = |k: &str| o[k].as_str().unwrap_or_default().to_owned();
        let unit = short(self.unit(d.metric));
        match d.cycle {
            Cycle::Week => {
                b.put("fields", json!({"fields":[self.week_starts(o)]}));
            }
            Cycle::Fixed | Cycle::Rolling => {
                b.put("fields", json!({"fields":[self.field("g_length","Days in each period",if g("length").is_empty() {"7".into()} else {g("length")},"number")]}));
            }
            _ => {}
        }
        b.put("fields", json!({"fields":[self.field("g_min",format!("Minimum · {unit}"),g("minimum"),"number"),self.field("g_stretch",format!("Stretch · {unit}"),g("stretch"),"number")]}));
        if d.metric == MetricId::Volume {
            b.put("fields", json!({"fields":[self.field("g_speed",format!("Speed, blank for measured · {unit}/min"),g("speed"),"number")]}));
        }
        self.weights(b, d);
        self.breaks(b, d);
        if d.cycle == Cycle::Once
            && !matches!(d.metric, MetricId::Book | MetricId::Series)
            && !d.metric.ratio()
        {
            b.put("fields", json!({"fields":[self.field("g_count","Split into this many milestones",g("count"),"number"),self.field("g_stride",format!("Or one every · {unit}"),g("stride"),"number")]}));
        }
        let notes = list(&d.preview, "notes");
        if !notes.is_empty() {
            b.put("text", json!({"title":"What this plan asks","lines":notes}));
        }
    }
    fn week_starts(&self, o: &Value) -> Value {
        let names = [
            "Monday",
            "Tuesday",
            "Wednesday",
            "Thursday",
            "Friday",
            "Saturday",
            "Sunday",
        ];
        let default_week = self.req["tracker"]["week_start"]
            .as_u64()
            .map(|n| (n as usize).min(6) + 1)
            .unwrap_or(1);
        let now = o["week"]
            .as_str()
            .and_then(|s| s.parse::<usize>().ok())
            .filter(|n| (1..=7).contains(n))
            .unwrap_or(default_week);
        json!({"label":"Week starts","value":(names[now-1]),"menu":names.iter().enumerate().map(|(i,n)| button(n,json!({"g_week":(i+1).to_string()}),i+1==now)).collect::<Vec<_>>()})
    }
    fn weights(&self, b: &mut Board, d: &Draft) {
        let w = d.v["options"]["weights"]
            .as_str()
            .filter(|s| !s.is_empty())
            .unwrap_or("1,1,1,1,1,1,1")
            .to_owned();
        b.put("fields", json!({"fields":[self.field("g_weights","Share of each day, Monday to Sunday · 0 rests, 2 counts double",w,"text")]}));
    }
    fn breaks(&self, b: &mut Board, d: &Draft) {
        let all = d.v["options"]["rest"]
            .as_str()
            .unwrap_or_default()
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect::<Vec<_>>();
        if !all.is_empty() {
            b.put("rows", json!({"rows":all.iter().map(|s| {
                let (a, z) = s.split_once("..").unwrap_or((s, s));
                let label = parse_ymd(a).zip(parse_ymd(z)).map_or(s.clone(), |(a, z)| between(a, z, self.today));
                let left = all.iter().filter(|x| *x != s).cloned().collect::<Vec<_>>().join(", ");
                json!({"icon":"calendar","tone":"yellow","title":label,"sub":"Planned break","value":"Remove","button":button("Remove",json!({"g_rest":left}),false)})
            }).collect::<Vec<_>>()}));
        }
        let (a, z) = (self.s("g_break_a"), self.s("g_break_b"));
        b.put("fields", json!({"fields":[self.field("g_break_a","Break from",a,"date"),self.field("g_break_b","Through · blank for one day",z,"date")]}));
        let span = parse_ymd(a).map(|x| (x, if z.is_empty() { Some(x) } else { parse_ymd(z) }));
        let mut add = button("Add break", json!({}), false);
        if let Some((x, Some(y))) = span.filter(|s| s.1.is_some_and(|y| y >= s.0)) {
            let mut next = all.clone();
            next.push(if x == y {
                format_ymd(x)
            } else {
                format!("{}..{}", format_ymd(x), format_ymd(y))
            });
            add["patch"] = json!({"g_rest":next.join(", "),"g_break_a":null,"g_break_b":null})
        } else {
            add["off"] = json!(true)
        }
        b.put("buttons", json!({"buttons":[add]}));
    }

    fn schedules(&self) -> Result<Value> {
        let fits = |d: &GoalDefinition| {
            !matches!(
                d.metric,
                MetricId::Combined | MetricId::Book | MetricId::Series
            ) && !d.metric.stock()
        };
        let base = self
            .row(self.s("goal"))
            .filter(|r| self.def(r).is_some_and(|d| fits(&d)))
            .or_else(|| self.live().find(|r| self.def(r).is_some_and(|d| fits(&d))));
        let mut b = self.head(
            "Schedule and breaks",
            (
                "Back",
                if self.s("goal").is_empty() {
                    "Goals"
                } else {
                    "Goal detail"
                },
            ),
        );
        let Some(r) = base else {
            b.put("top", json!({"value":"No goal with a schedule","sub":"A reading goal can have reading days, rest days and breaks."}));
            b.put("buttons", json!({"buttons":[{"label":"Create a goal","primary":true,"patch":fresh(json!({"tab":"New goal"}))}]}));
            return Ok(b.0);
        };
        let d = self.draft(Some(r))?;
        let id = r["id"].as_str().unwrap_or_default();
        let unit = self.unit(d.metric);
        b.set("tall", json!(true));
        b.set(
            "scope",
            json!({"label":r["card"]["title"],"menu":self.others("Schedules",id,fits)}),
        );
        b.put("head", json!({"title":if d.metric==MetricId::Listening {"Your listening week"} else {"Your reading week"}}));
        b.put("days", self.weekdays(&d, "Reading days"));
        let o = &d.v["options"];
        let g = |k: &str| o[k].as_str().unwrap_or_default().to_owned();
        let target = if self.q["g_target"].is_null() {
            d.v["target"]
                .as_i64()
                .map(|n| n.to_string())
                .unwrap_or_default()
        } else {
            self.s("g_target").to_owned()
        };
        let u = short(unit);
        b.put("fields", json!({"fields":[self.field("g_min",format!("Minimum · {u}"),g("minimum"),"number"),self.field("g_target",format!("Usual target · {u}"),target,"number")]}));
        let mut last = vec![self.field(
            "g_stretch",
            format!("Stretch target · {u}"),
            g("stretch"),
            "number",
        )];
        let repeats = if d.cycle == Cycle::Once {
            "One-time".to_owned()
        } else {
            format!("Every {}", cycle_word(d.cycle))
        };
        last.push(json!({"label":"Repeats","value":repeats,"menu":([("Every day","Day"),("Every week","Week"),("Every month","Month"),("Every quarter","Quarter"),("Every year","Year")].map(|(l,c)| button(l,json!({"g_cycle":c}),json!(d.cycle)==c)))}));
        b.put("fields", json!({"fields":last}));
        if d.cycle == Cycle::Week {
            b.put("fields", json!({"fields":[self.week_starts(o)]}));
        }
        let carries = !matches!(d.cycle, Cycle::Once | Cycle::Rolling)
            && matches!(
                d.metric,
                MetricId::Reading | MetricId::Listening | MetricId::Volume
            );
        let carry = g("carry").parse::<i64>().unwrap_or(0);
        if carries {
            let full = d.v["target"].as_i64().unwrap_or(0).to_string();
            b.put("switch", json!({"label":format!("Carry missed {} forward",if unit=="minutes" {"minutes"} else {unit}),
                "button":button("Carry forward",json!({"g_carry":if carry>0 {json!("")} else {json!(full)}}),carry>0)}));
            if carry > 0 {
                b.put("fields", json!({"fields":[self.field("g_carry",format!("Carry at most · {u}"),g("carry"),"number")]}));
            }
        }
        let open = self.s("g_open");
        match open {
            "breaks" => self.breaks(&mut b, &d),
            "weights" => self.weights(&mut b, &d),
            "recovery" => {
                b.put("note", json!({"icon":"info","title":"How recovery works","text":"A rest day or break moves its share to the other days of the same period. The target stays the same. Reading on a rest day still counts. Minutes carried forward are added once, to the next period only."}));
            }
            _ => {}
        }
        if open != "breaks" {
            b.put("foot", json!({"title":"","sub":"","button":button("Plan a break",json!({"g_open":"breaks"}),false)}));
        }
        self.trouble(&mut b, &d);
        let mut facts = vec![];
        let monday = self.today + 7 - weekday(self.today) as i32;
        let mut value = "–".to_owned();
        let mut about = String::new();
        if let Some(x) = &d.def {
            let days = week(x, monday, d.preview["required"].as_f64());
            let sum = days.iter().filter_map(|x| x.1).sum::<f64>().round() as i64;
            let off = days.iter().filter(|x| x.2).count();
            let mut plain = x.clone();
            plain.plan.breaks.clear();
            let usual = week(&plain, monday, d.preview["required"].as_f64())
                .iter()
                .filter_map(|x| x.1)
                .sum::<f64>()
                .round() as i64;
            value = qty(sum, unit).replace(" min", " minutes");
            about = format!(
                "{} · {} off",
                plural(7 - off, "reading day"),
                plural(off, "day")
            );
            facts.push(fact("Regular target", qty(usual, unit)));
            let rest = (monday..monday + 7)
                .filter(|day| x.plan.breaks.iter().any(|b| (b.0..=b.1).contains(day)))
                .collect::<Vec<_>>();
            let mut f = match rest.as_slice() {
                [] => fact("Planned breaks", "None"),
                [a] => fact(&format!("{} {}", dow(*a), dm(*a)), "Planned break"),
                many => fact(
                    &between(many[0], many[many.len() - 1], self.today),
                    "Planned break",
                ),
            };
            if !rest.is_empty() {
                f["tone"] = json!("yellow")
            }
            facts.push(f);
            if carries {
                facts.push(fact(
                    "Carryover",
                    if carry > 0 {
                        format!("Up to {}", qty(carry, unit))
                    } else {
                        "Off".into()
                    },
                ))
            }
            let first = days
                .iter()
                .find(|x| x.2 && x.0 < monday + 5)
                .map(|x| format!("{} off · ", lexicon::journal::weekday(x.0)))
                .unwrap_or_default();
            b.put("result", json!({"narrow":true,"title":format!("Next week · {}",between(monday,monday+6,self.today)),"text":format!("{first}{} across {}",qty(sum,unit),plural(7-off,"day"))}));
        }
        b.put("ends", json!({"cancel":button("Cancel",fresh(json!({"tab":"Goal detail","goal":id})),false),"go":self.save(&d,"Save schedule")}));
        b.side(("calendar", "Next week"), value, about, facts, button("Edit planned breaks", json!({"g_open":"breaks"}), false),
            json!({"label":"See all dates","menu":list(&d.preview,"calendar").iter().map(|c| json!({"label":format!("{} · {}",c["date"].as_str().unwrap_or_default(),c["label"].as_str().unwrap_or_default()),"off":true})).collect::<Vec<_>>()}));
        b.links("Exceptions", vec![
            link("calendar", "Set a rest date", button("Set a rest date", json!({"g_open":"breaks"}), false)),
            link("pencil", "Adjust daily weights", button("Adjust daily weights", json!({"g_open":"weights"}), false)),
            link("info", "How recovery works", button("How recovery works", json!({"g_open":if open=="recovery" {Value::Null} else {json!("recovery")}}), false)),
        ]);
        Ok(b.0)
    }

    fn milestones(&self) -> Result<Value> {
        let fits = |d: &GoalDefinition| {
            d.plan.cycle == Cycle::Once
                && !d.metric.ratio()
                && !matches!(
                    d.metric,
                    MetricId::Combined | MetricId::Book | MetricId::Series
                )
        };
        let base = self
            .row(self.s("goal"))
            .filter(|r| self.def(r).is_some_and(|d| fits(&d)))
            .or_else(|| {
                self.live().find(|r| {
                    self.def(r)
                        .is_some_and(|d| fits(&d) && !d.plan.steps.is_empty())
                })
            })
            .or_else(|| self.live().find(|r| self.def(r).is_some_and(|d| fits(&d))));
        let mut b = self.head(
            "Milestones",
            (
                "Back",
                if self.s("goal").is_empty() {
                    "Goals"
                } else {
                    "Goal detail"
                },
            ),
        );
        let Some(r) = base else {
            b.put("top", json!({"value":"No goal with milestones yet","sub":"A goal with an end date can be reached in steps."}));
            b.put("buttons", json!({"buttons":[{"label":"Create a goal","primary":true,"patch":fresh(json!({"tab":"New goal"}))}]}));
            return Ok(b.0);
        };
        let d = self.draft(Some(r))?;
        let id = r["id"].as_str().unwrap_or_default();
        let old = self.def(r).ok_or("Goal unavailable")?;
        let unit = self.unit(d.metric);
        let now = r["evaluation"]["value"].as_i64();
        b.set(
            "scope",
            json!({"label":r["card"]["title"],"menu":self.others("Milestones",id,fits)}),
        );
        // Reached and past steps are locked. The rest can be edited.
        let done = list(r, "steps")
            .iter()
            .filter_map(|s| {
                Some((
                    s[0].as_i64()? as i32,
                    s[1].as_i64()?,
                    s[2].as_i64().map(|n| n as i32),
                ))
            })
            .collect::<Vec<_>>();
        let steps = d.v["options"]["steps"]
            .as_str()
            .unwrap_or_default()
            .split(',')
            .filter_map(|s| {
                let (n, day) = s.trim().split_once('@')?;
                Some((parse_ymd(day.trim())?, n.trim().parse::<i64>().ok()?))
            })
            .collect::<Vec<_>>();
        let steps = if steps.is_empty() {
            old.deadline.map(|x| (x, old.target)).into_iter().collect()
        } else {
            steps
        };
        let write = |s: &[(i32, i64)]| {
            s.iter()
                .map(|(day, n)| format!("{n}@{}", format_ymd(*day)))
                .collect::<Vec<_>>()
                .join(", ")
        };
        let found = |s: &(i32, i64)| {
            done.iter()
                .find(|x| x.0 == s.0 && x.1 == s.1)
                .and_then(|x| x.2)
        };
        let next = steps
            .iter()
            .enumerate()
            .find(|(_, s)| found(s).is_none())
            .map(|(i, s)| (i, *s));
        let value = now.map_or("–".into(), |n| qty(n, unit));
        b.put("top", json!({"value":value,"sub":match (next,now) {(Some((_,s)),Some(n)) if s.1>n=>format!("Next target in {}",qty(s.1-n,unit)),(None,_)=>"Every milestone is reached".into(),_=>String::new()},
            "button":button("+ Add step",json!({"g_open":"step","g_step_i":null,"g_step_n":null,"g_step_day":null}),false)}));
        let mut before = None;
        let mut rows = vec![];
        for (i, s) in steps.iter().enumerate() {
            let hit = found(s);
            let is_next = next.is_some_and(|(ni, _)| ni == i);
            let sub = match hit {
                Some(day) => format!(
                    "Reached {}",
                    timing(day, Some(s.0)).trim_start_matches(" · ")
                ),
                None if is_next => format!(
                    "Next deadline · {:.0}% complete",
                    (100. * now.unwrap_or(0) as f64 / s.1.max(1) as f64).floor()
                ),
                None => before.map_or(String::new(), |p| {
                    format!(
                        "{} after the previous target",
                        plural((s.0 - p) as usize, "day")
                    )
                }),
            };
            before = Some(s.0);
            let free = hit.is_none() && s.0 >= self.today;
            let mut menu = vec![];
            if free {
                menu.push(button(
                    "Change…",
                    json!({"g_open":"step","g_step_i":i,"g_step_n":s.1.to_string(),"g_step_day":format_ymd(s.0)}),
                    false,
                ));
                if steps.len() > 1 {
                    let mut less = steps.clone();
                    less.remove(i);
                    let mut rm = json!({"g_steps":write(&less)});
                    if let Some(&(end_day, end_n)) = less.last() {
                        rm["g_target"] = json!(end_n.to_string());
                        rm["g_end"] = json!(format_ymd(end_day));
                    }
                    menu.push(button("Remove", rm, false))
                }
            }
            rows.push(json!({"icon":if hit.is_some() {"check"} else {"target"},"tone":if hit.is_some() {"green"} else if is_next {"accent"} else {"lavender"},"title":qty(s.1,unit),"sub":sub,
                "value":dm(hit.unwrap_or(s.0)),"menu":if menu.is_empty() {Value::Null} else {json!(menu)}}));
        }
        b.put("rows", json!({"chain":true,"rows":rows}));
        if self.q["g_open"] == "step" {
            let editing = self.q["g_step_i"]
                .as_u64()
                .map(|i| i as usize)
                .filter(|&i| i < steps.len());
            let (n, day) = (
                self.s("g_step_n").replace(',', ""),
                self.s("g_step_day").to_owned(),
            );
            b.put("fields", json!({"fields":[self.field("g_step_n",format!("Milestone · {}",short(unit)),&n,"number"),self.field("g_step_day","By",&day,"date")]}));
            let mut add = button(
                if editing.is_some() {
                    "Update milestone"
                } else {
                    "Add milestone"
                },
                json!({}),
                false,
            );
            if let (Ok(n), Some(day)) = (n.parse::<i64>(), parse_ymd(&day)) {
                let mut all = steps.clone();
                if let Some(idx) = editing {
                    all.remove(idx);
                }
                all.push((day, n));
                all.sort();
                add["patch"] = json!({"g_steps":write(&all),"g_step_i":null,"g_step_n":null,"g_step_day":null,"g_open":null,"g_target":all.last().unwrap().1.to_string(),"g_end":format_ymd(all.last().unwrap().0)})
            } else {
                add["off"] = json!(true)
            }
            b.put("buttons", json!({"buttons":[button("Not now",json!({"g_open":null,"g_step_i":null,"g_step_n":null,"g_step_day":null}),false),add]}));
            if editing.is_none() {
                b.put("fields", json!({"fields":[self.field("g_count","Or split the way into",d.v["options"]["count"].as_str().unwrap_or_default(),"number"),self.field("g_stride",format!("Or one every · {}",short(unit)),d.v["options"]["stride"].as_str().unwrap_or_default(),"number")]}));
            }
        }
        let split = !self.s("g_count").is_empty() || !self.s("g_stride").is_empty();
        if !self.q["g_steps"].is_null() || split {
            self.trouble(&mut b, &d);
            let made = d.preview["options"]["steps"].as_str().unwrap_or_default();
            if split && !made.is_empty() {
                b.put("note", json!({"title":"Milestones this makes","text":made.replace('@'," by "),"button":button("Use these",json!({"g_steps":made,"g_count":null,"g_stride":null}),false)}));
            }
            b.put("ends", json!({"cancel":button("Cancel",fresh(json!({"tab":"Milestones"})),false),"go":self.save(&d,"Save milestones")}));
        }
        if self.q["g_open"] == "pace" {
            b.put(
                "text",
                json!({"title":"Required pace","lines":list(r,"notes")}),
            );
        }
        if self.q["g_open"] == "history" {
            b.put("text", json!({"title":"Changes","lines":list(r,"versions").iter().map(|v| format!("From {} · {} by {}",on_date(v["effective"].as_i64().unwrap_or(0) as i32,self.today),qty(v["definition"]["target"].as_i64().unwrap_or(0),unit),v["definition"]["deadline"].as_i64().map_or("no date".into(),|x| on_date(x as i32,self.today)))).collect::<Vec<_>>()}));
        }
        if let Some((ni, s)) = next {
            let change = json!({"g_open":"step","g_step_i":ni,"g_step_n":s.1.to_string(),"g_step_day":format_ymd(s.0)});
            b.put("foot", json!({"narrow":true,"title":"","sub":qty(s.1,unit),"button":button("Change milestone",change.clone(),false)}));
            let left = (s.0 - self.today + 1).max(1);
            let mut facts = vec![];
            if let Some(n) = now {
                facts.push(fact(
                    if unit == "words" { "Known now" } else { "Now" },
                    count(n.max(0) as u64),
                ));
                let gap = (s.1 - n).max(0);
                facts.push(fact(
                    &format!("{} left", unit[..1].to_uppercase() + &unit[1..]),
                    count(gap as u64),
                ));
                let work = r["evaluation"]["today_work"]
                    .as_f64()
                    .filter(|n| *n > 0.)
                    .or_else(|| r["evaluation"]["required"].as_f64().filter(|n| *n > 0.))
                    .map_or((gap as f64 / left as f64).ceil(), f64::ceil);
                facts.push(fact("Minimum pace", format!("{work:.0} per day")));
            }
            b.side(
                ("target", "Next milestone"),
                qty(s.1, unit),
                format!("Due {}", on_date(s.0, self.today)),
                facts,
                button("Change milestone", change, false),
                button(
                    "Add another milestone",
                    json!({"g_open":"step","g_step_i":null,"g_step_n":null,"g_step_day":null}),
                    false,
                ),
            );
        }
        let mut past = reached(self.c, self.lang, self.today)?
            .into_iter()
            .filter(|x| {
                x.id == id
                    && !done
                        .iter()
                        .any(|s| s.2 == Some(x.day) && aim(&old, s.1) == x.name)
            })
            .collect::<Vec<_>>();
        past.reverse();
        b.list("Earlier milestones", if past.len()>3 && self.q["g_all"]!=true {button("See all",json!({"g_all":true}),false)} else {Value::Null}, past.iter().take(if self.q["g_all"]==true {500} else {3}).map(|x|
            json!({"icon":"trophy","tone":"green","title":x.name,"sub":format!("Reached {}{}",on_date(x.day,self.today),timing(x.day,x.due)),"value":"Done",
                "button":button("View day",json!({"tab":"Calendar","shown":x.day,"day":x.day}),false)})).collect());
        b.links(
            "Actions",
            vec![
                link(
                    "plus",
                    "Add another milestone",
                    button("Add another milestone", json!({"g_open":"step"}), false),
                ),
                link(
                    "chart",
                    "See required pace",
                    button("See required pace", json!({"g_open":"pace"}), false),
                ),
                link(
                    "list",
                    "View change history",
                    button("View change history", json!({"g_open":"history"}), false),
                ),
            ],
        );
        Ok(b.0)
    }

    fn combined(&self) -> Result<Value> {
        let all = self
            .rows()
            .iter()
            .filter(|r| r["definition"]["metric"] == "Combined" && r["status"] != "Archived")
            .collect::<Vec<_>>();
        let new = self.q["g_new"] == true;
        let base = if new {
            None
        } else {
            self.row(self.s("goal"))
                .filter(|r| r["definition"]["metric"] == "Combined")
                .or(all.first().copied())
        };
        let edit =
            new || self.q["g_open"] == "members" || base.is_none() && self.q["g_open"] != "annual";
        let mut b = self.head("Combined goals", ("My goals", "Goals"));
        let id = base.map_or("", |r| r["id"].as_str().unwrap_or_default());
        let mut menu = self.others("Combined goals", id, |d| d.metric == MetricId::Combined);
        menu.push(button(
            "New combined goal",
            fresh(json!({"g_new":true})),
            new,
        ));
        b.set("scope", json!({"label":base.map_or("New combined goal",|r| r["card"]["title"].as_str().unwrap_or_default()),"menu":menu}));
        let year = hanstat_stats::stats::civil_from_days(i64::from(self.today)).0;
        let annual = link(
            "calendar",
            "Annual template",
            button("Annual template", fresh(json!({"g_open":"annual"})), false),
        );
        if self.q["g_open"] == "annual" {
            b.put("head", json!({"title":format!("Plan {year}")}));
            b.put(
                "text",
                json!({"lines":["Read for 100 hours","Read on 200 days","Finish 12 books"]}),
            );
            b.put("note", json!({"icon":"info","text":"Three yearly goals and one combined goal are created. You can change every target afterwards."}));
            b.put("ends", json!({"cancel":button("Cancel",fresh(json!({"tab":"Goals"})),false),"go":send("Create annual plan",json!({"action":"annual"}))}));
            b.links(
                "Tools",
                vec![link(
                    "target",
                    "Choose your own goals",
                    button("Choose your own goals", fresh(json!({"g_new":true})), false),
                )],
            );
            return Ok(b.0);
        }
        if edit {
            let mut q = self.q.clone();
            q["g_metric"] = json!("Combined");
            if new || base.is_none() {
                if q["g_members"].is_null() {
                    q["g_members"] = json!([])
                }
                if q["g_name"].is_null() {
                    q["g_name"] = json!(format!("{year} reading"))
                }
                q["g_cycle"] = json!("Once");
            }
            for m in q["g_members"].as_array_mut().into_iter().flatten() {
                let w = &self.q[format!("g_w:{}", m["id"].as_str().unwrap_or_default())];
                if w.is_string() {
                    m["weight"] = w.clone()
                }
            }
            let me = Page { q: &q, ..*self };
            let d = me.draft(base)?;
            let members = list(&d.v["options"], "members").to_vec();
            b.set("tall", json!(true));
            b.put(
                "head",
                json!({"title":if base.is_some() {"Edit members"} else {"Combine goals"}}),
            );
            b.put("fields", json!({"fields":[self.field("g_name","Name",d.v["options"]["name"].as_str().unwrap_or_default(),"text")]}));
            let mut rows = vec![];
            for r in self
                .rows()
                .iter()
                .filter(|r| r["definition"]["metric"] != "Combined" && r["status"] != "Archived")
            {
                let on = members.iter().any(|m| m["id"] == r["id"]);
                let mut next = members
                    .iter()
                    .filter(|m| m["id"] != r["id"])
                    .cloned()
                    .collect::<Vec<_>>();
                if !on {
                    next.push(json!({"id":r["id"],"weight":"1"}))
                }
                rows.push(json!({"icon":if on {"check"} else {"circle"},"tone":if on {"accent"} else {"muted"},"title":r["card"]["title"],"sub":r["card"]["value"],"value":if on {"Included"} else {""},
                    "button":button("Include",json!({"g_members":next}),on)}));
            }
            for m in members.iter().filter(|m| {
                self.row(m["id"].as_str().unwrap_or_default())
                    .is_none_or(|r| r["status"] == "Archived")
            }) {
                let next = members
                    .iter()
                    .filter(|x| x["id"] != m["id"])
                    .collect::<Vec<_>>();
                rows.push(json!({"icon":"warning","tone":"yellow","title":"Unavailable goal","sub":"Archived or deleted","value":"Remove","button":button("Remove",json!({"g_members":next}),false)}));
            }
            if rows.is_empty() {
                b.put("note", json!({"text":"Create at least two goals first. A combined goal follows them together.","button":to("Create a goal","New goal")}));
            }
            b.put("rows", json!({"rows":rows}));
            let fields = members
                .iter()
                .filter_map(|m| {
                    let id = m["id"].as_str()?;
                    Some(self.field(
                        &format!("g_w:{id}"),
                        format!("Weight of {}", self.row(id)?["card"]["title"].as_str()?),
                        m["weight"].as_str().unwrap_or("1"),
                        "number",
                    ))
                })
                .collect::<Vec<_>>();
            for pair in fields.chunks(2) {
                b.put("fields", json!({"fields":pair}));
            }
            if members.len() > 1 {
                self.trouble(&mut b, &d)
            }
            let mut go = self.save(
                &d,
                if base.is_some() {
                    "Save changes"
                } else {
                    "Create combined goal"
                },
            );
            if members.len() < 2 {
                go["off"] = json!(true)
            }
            b.put("ends", json!({"cancel":button("Cancel",fresh(json!({"tab":if base.is_some() {"Combined goals"} else {"Goals"}})),false),"go":go}));
            b.side(
                ("target", "Completion rule"),
                "All required",
                "Weights change the percentage, not the rule",
                vec![fact("Goals chosen", members.len())],
                Value::Null,
                Value::Null,
            );
            b.links("Tools", vec![annual]);
            return Ok(b.0);
        }
        let r = base.unwrap();
        let members = list(r, "children");
        let n = r["evaluation"]["value"].as_i64().unwrap_or(0);
        b.put("top", json!({"value":format!("{n}% complete"),"sub":format!("{} · {}",plural(members.len(),"required goal"),r["status"].as_str().unwrap_or_default())}));
        b.put("meters", json!({"items":members.iter().enumerate().map(|(i,m)| member(m,i)).collect::<Vec<_>>()}));
        let change = button(
            "Edit members",
            fresh(json!({"g_open":"members","goal":id})),
            false,
        );
        b.put("foot", json!({"narrow":true,"title":"","sub":plural(members.len(),"required goal"),"button":change.clone()}));
        let total = members
            .iter()
            .filter_map(|m| m["weight"].as_f64())
            .sum::<f64>()
            .max(1.);
        b.side(
            ("target", "Completion rule"),
            if members.len() == 2 {
                "Both required".into()
            } else {
                format!("All {} required", members.len())
            },
            "Reach every target below",
            members
                .iter()
                .take(3)
                .map(|m| {
                    fact(
                        m["title"].as_str().unwrap_or_default(),
                        m["left"]
                            .as_str()
                            .unwrap_or(m["status"].as_str().unwrap_or_default()),
                    )
                })
                .collect(),
            change.clone(),
            {
                let mut b = change;
                b["label"] = json!("Change weights");
                b
            },
        );
        b.list("Members", Value::Null, members.iter().enumerate().map(|(i,m)| {
            let f = m["fraction"].as_f64().unwrap_or(0.);
            json!({"icon":"target","tone":(TONES[i%3]),"title":m["aim"],"sub":format!("Required · {:.0}% weight",100.*m["weight"].as_f64().unwrap_or(1.)/total),"value":format!("{:.0}%",(f*100.).floor()),
                "button":button("View goal",fresh(json!({"tab":"Goal detail","goal":m["id"]})),false)})
        }).collect());
        b.links("Tools", vec![annual,
            link("list", "Change history", button("Change history", fresh(json!({"tab":"Goal detail","goal":id,"g_open":"notes"})), false)),
            json!({"icon":"info","title":"How scores work","menu":[{"label":"Each goal adds up to its weight","off":true},{"label":"100% needs every goal on time","off":true}]}),
        ]);
        Ok(b.0)
    }

    /// What reading more, or on other days, would change. Nothing is saved.
    fn trial(&self) -> Result<Value> {
        let snap = &self.out["snapshot"];
        let unit = self.lang.spec().count_unit.plural();
        let g = |k: &str, or: String| {
            if self.q[k].is_null() {
                or
            } else {
                self.s(k).to_owned()
            }
        };
        let (units, ms) = (
            snap["units"].as_f64().unwrap_or(0.),
            snap["ms"].as_f64().unwrap_or(0.),
        );
        let measured = units > 0. && ms > 0.;
        // Hours of reading, or an amount of text at a speed.
        let time = self.q["g_metric"] != "Volume";
        let speed = if time {
            Some(1.)
        } else {
            g("g_speed", String::new())
                .parse::<f64>()
                .ok()
                .filter(|n| *n > 0.)
        }
        .unwrap_or(if measured { units * 60_000. / ms } else { 200. });
        // A usual day of the last four weeks, as minutes on five days a week.
        let usual = (ms / 60_000. / 28. * 7. / 5.).round() as i64;
        let minutes = g("g_minutes", (usual + 8).clamp(10, 180).to_string());
        let days = g("g_days", "5".into());
        let target = g("g_target", if time { "14" } else { "70000" }.into()).replace(',', "");
        let amount = if time {
            target
                .parse::<f64>()
                .map_or(String::new(), |h| (h * 60.).round().to_string())
        } else {
            target.clone()
        };
        let deadline = g("g_end", format_ymd(self.today + 89));
        let o = json!({"minutes":minutes,"days":days,"target":amount,"deadline":deadline,"speed":if time {String::new()} else {g("g_speed",String::new())},"rest":g("g_rest",String::new())});
        let mut req = self.req.clone();
        req["page"] = Value::Null;
        req["snapshot"] = snap.clone();
        if time {
            req["snapshot"]["units"] = json!(ms / 60_000.)
        }
        req["scenario"] = o.clone();
        if time && !measured {
            req["scenario"]["speed"] = json!("1")
        }
        let mut made = scenario::simulate(&req, self.lang);
        if time && let Ok(v) = &mut made {
            v["draft"]["metric"] = json!("Reading");
            v["draft"]["options"]["speed"] = Value::Null;
            v["notes"] = json!([format!(
                "At least {} on each reading day by the deadline",
                hm(v["minutes"].as_f64().unwrap_or(0.) as i64 * 60_000)
            )])
        }
        let (m, n, want) = (
            minutes.parse::<i64>().unwrap_or(0),
            days.parse::<i64>().unwrap_or(0),
            amount.parse::<f64>().unwrap_or(0.),
        );
        let mut b = self.head("Try a schedule", ("My goals", "Goals"));
        b.set("tall", json!(true));
        b.set("scope", json!({"label":if time {"Reading time"} else {"Reading volume"},"menu":[button("Reading time",json!({"g_metric":null,"g_target":null}),time),button("Reading volume",json!({"g_metric":"Volume","g_target":null}),!time),button("Words and reviews",fresh(json!({"tab":"What if"})),false)]}));
        b.put("head", json!({"title":"What if I read more?"}));
        let rest = options::parse(&json!({"rest":o["rest"]}))
            .map(|p| p.breaks)
            .unwrap_or_default();
        let finish = |per: f64, days: i64| {
            let mut left = want;
            (0..3660)
                .find(|i| {
                    let day = self.today + *i as i32;
                    if (i % 7) < days && !rest.iter().any(|b| (b.0..=b.1).contains(&day)) {
                        left -= per
                    }
                    left <= 0.
                })
                .map(|i| self.today + i as i32)
        };
        let now = (measured && want > 0.)
            .then(|| finish(if time { ms / 60_000. } else { units } / 28., 7))
            .flatten();
        let then = (m > 0 && n > 0 && want > 0.)
            .then(|| finish(m as f64 * speed, n))
            .flatten();
        let say = |d: Option<i32>| d.map_or("–".into(), |d| on_date(d, self.today));
        b.put("pair", json!({"items":[{"label":"Current finish","value":say(now)},{"label":"New finish","value":say(then),"tone":"green"}]}));
        b.put("slider", json!({"label":"Minutes per reading day","value":format!("{m} min"),"key":"g_minutes","at":m,"min":1,"max":180}));
        b.put("slider", json!({"label":"Reading days a week","value":plural(n.max(0) as usize,"day"),"key":"g_days","at":n,"min":1,"max":7}));
        b.put("fields", json!({"fields":[self.field("g_target",if time {"Remaining time · hours".into()} else {format!("Remaining {unit}")},&target,"number")]}));
        let more = self.q["g_open"] == "more";
        b.put("fold", json!({"label":"More options","open":more,"button":button("More options",json!({"g_open":if more {Value::Null} else {json!("more")}}),more)}));
        if more {
            b.put("fields", json!({"fields":if time {vec![self.field("g_end","Deadline",&deadline,"date")]} else {vec![self.field("g_end","Deadline",&deadline,"date"),self.field("g_speed","Speed per minute, blank for measured",o["speed"].as_str().unwrap_or_default(),"number")]}}));
            b.put("fields", json!({"fields":[self.field("g_rest","Rest dates, like 2026-12-24..2026-12-26",o["rest"].as_str().unwrap_or_default(),"text")]}));
        }
        let mut go = send("Use as new goal", json!({}));
        match &made {
            Ok(v) => {
                go["send"] = json!({"action":"create","draft":v["draft"]});
                if more {
                    b.put("text", json!({"title":"What this asks","lines":v["notes"]}));
                }
            }
            Err(e) => {
                b.put("note", json!({"tone":"red","text":e.to_string()}));
                go["off"] = json!(true)
            }
        }
        b.put("text", json!({"lines":[if measured || time {"Preview only · Your goals stay unchanged."} else {"Preview only · 200 a minute is assumed until your speed is measured."}]}));
        let gain = now.zip(then).map(|(a, b)| a - b);
        let word = match gain {
            Some(0) => "Same day".into(),
            Some(n) => format!(
                "{} {}",
                plural(n.unsigned_abs() as usize, "day"),
                if n > 0 { "sooner" } else { "later" }
            ),
            None => then.map_or("–".into(), |d| on_date(d, self.today)),
        };
        b.put("result", json!({"narrow":true,"title":word,"text":format!("{} per week, starting {}",hm(m*n*60_000),dm(self.today))}));
        b.put(
            "ends",
            json!({"cancel":button("Cancel",fresh(json!({"tab":"Goals"})),false),"go":go}),
        );
        let was = (ms / 60_000. / 28. * 7.).round() as i64;
        let mut facts = vec![];
        if measured {
            facts.push(fact("Last 28 days", format!("{} a week", hm(was * 60_000))))
        }
        facts.push(fact("Proposed", format!("{} a week", hm(m * n * 60_000))));
        if measured {
            facts.push(fact(
                "Weekly change",
                format!(
                    "{}{}",
                    if m * n >= was { "+" } else { "−" },
                    hm((m * n - was).abs() * 60_000)
                ),
            ))
        }
        let kept: Vec<Value> =
            serde_json::from_str(&meta(self.c, &format!("trials:{}", self.lang.tag()))?)
                .unwrap_or_default();
        let keep = json!({"g_minutes":minutes,"g_days":days,"g_target":target,"g_end":self.q["g_end"],"g_metric":self.q["g_metric"],"g_speed":self.q["g_speed"],"g_rest":self.q["g_rest"]});
        b.side(
            ("chart", "Compare plans"),
            word,
            format!(
                "At {m} minutes on {} a week",
                plural(n.max(0) as usize, "day")
            ),
            facts,
            send("Save scenario", json!({"action":"keep_trial","trial":keep})),
            button(
                "Reset to current habits",
                fresh(json!({"g_minutes":usual.max(1).to_string(),"g_days":"5"})),
                false,
            ),
        );
        let mut saved = kept
            .iter()
            .map(|k| {
                let t = |x: &str| k[x].as_str().unwrap_or_default().to_owned();
                button(
                    format!(
                        "{} min · {} days · {}{}",
                        t("g_minutes"),
                        t("g_days"),
                        t("g_target"),
                        if k["g_metric"] == "Volume" { "" } else { " h" }
                    ),
                    fresh(k.clone()),
                    *k == keep,
                )
            })
            .collect::<Vec<_>>();
        if saved.is_empty() {
            saved.push(json!({"label":"Nothing saved yet","off":true}))
        } else {
            saved.push(send(
                "Forget saved scenarios",
                json!({"action":"drop_trials"}),
            ))
        }
        b.links(
            "Other actions",
            vec![
                link(
                    "pencil",
                    "Change existing goal",
                    to("Change existing goal", "Goals"),
                ),
                json!({"icon":"star","title":"Saved scenarios","menu":saved}),
                link(
                    "cards",
                    "Try an Anki plan",
                    button("Try an Anki plan", fresh(json!({"tab":"What if"})), false),
                ),
            ],
        );
        Ok(b.0)
    }
}
/// The plan, its milestones, breaks and every other line of a goal. Its names
/// show and hide them.
fn whole(r: &Value, hidden: &str) -> Value {
    const TONES: [&str; 9] = [
        "accent", "muted", "teal", "peach", "muted", "muted", "red", "green", "peach",
    ];
    let p = &r["plot"];
    let hidden = hidden
        .split(',')
        .filter_map(|s| s.parse::<usize>().ok())
        .collect::<Vec<_>>();
    let at = |v: &Value| {
        [
            v[0].as_f64().unwrap_or(0.),
            1. - v[1].as_f64().unwrap_or(0.),
        ]
    };
    let mut series: Vec<Value> = vec![];
    for (k, name) in list(p, "labels").iter().enumerate() {
        if p["series"].as_u64().unwrap_or(0) & (1 << k) == 0 {
            continue;
        }
        let shown = !hidden.contains(&k);
        let mut next = hidden
            .iter()
            .copied()
            .filter(|x| *x != k)
            .collect::<Vec<_>>();
        if shown {
            next.push(k)
        }
        let next = next
            .iter()
            .map(usize::to_string)
            .collect::<Vec<_>>()
            .join(",");
        let mut parts: Vec<Vec<[f64; 2]>> = vec![];
        for l in list(p, "lines").iter().filter(|l| l[0] == k) {
            let (a, b) = (at(&l[1]), at(&l[2]));
            match parts.last_mut().filter(|p| p.last() == Some(&a)) {
                Some(p) => p.push(b),
                None => parts.push(vec![a, b]),
            }
        }
        let dots = list(p, "dots")
            .iter()
            .filter(|d| d[0] == k)
            .map(|d| at(&d[1]))
            .collect::<Vec<_>>();
        series.push(json!({"label":name,"tone":(TONES[k]),"dash":!matches!(k,0|3),"parts":if shown {parts} else {vec![]},"dots":if shown {dots} else {vec![]},
            "button":button(name.as_str().unwrap_or_default(),json!({"g_hide":next}),shown)}))
    }
    json!({"title":"Every line of the plan","series":series,"legend":true,"high":150,"ticks":[],"stops":[],
        "xs":[{"at":0.,"label":p["start"]},{"at":0.5,"label":p["range"]},{"at":1.,"label":p["end"]}]})
}
fn member(m: &Value, i: usize) -> Value {
    // A book adds nothing to the total before it is finished.
    let read = m["value"].as_str().unwrap_or_default();
    let value = if read.ends_with("% read") && m["fraction"] == 0. {
        json!(format!("Counts when finished · {read}"))
    } else {
        m["value"].clone()
    };
    json!({"label":format!("{} · weight {}",m["title"].as_str().unwrap_or_default(),m["weight"]),"value":value,"n":m["fraction"],"tone":(TONES[i%3]),
        "button":button("View goal",fresh(json!({"tab":"Goal detail","goal":m["id"]})),false)})
}
fn amount(n: i64, unit: &str) -> String {
    if unit == "minutes" {
        hm(n * 60_000)
    } else {
        qty(n, unit)
    }
}
/// Behind its plan, late by its forecast, or without data to judge.
fn troubled(r: &Value) -> bool {
    let e = &r["evaluation"];
    match r["status"].as_str() {
        Some("Missed" | "Awaiting data") => true,
        Some("Active") => {
            let end = e["deadline_day"].as_i64();
            let late = e["eta"].as_i64().zip(end).is_some_and(|(a, b)| a > b);
            let behind = e["value"]
                .as_f64()
                .zip(e["planned"].as_f64())
                .is_some_and(|(v, p)| v + 0.5 < p);
            late || behind && !(e["eta"].is_i64() && !late)
        }
        _ => false,
    }
}

/// Answer one page. A command runs first, once, and says where to go next.
/// What a pinned number of words puts in the large panel of the Overview, with
/// the weekly reading goal for the card beside it. Null for every other pin.
pub(super) fn hero(
    c: &Connection,
    req: &Value,
    out: &Value,
    lang: Lang,
    today: i32,
) -> Result<Value> {
    let q = Value::Null;
    let p = Page {
        c,
        req,
        q: &q,
        out,
        shelf: None,
        lang,
        today,
    };
    let Some(r) = p.rows().iter().find(|r| {
        r["pinned"] == true && matches!(r["status"].as_str(), Some("Active" | "Completed"))
    }) else {
        return Ok(Value::Null);
    };
    let Some(d) = p
        .def(r)
        .filter(|d| matches!(d.metric, MetricId::Vocabulary | MetricId::MatureWords))
    else {
        return Ok(Value::Null);
    };
    let (e, card) = (&r["evaluation"], &r["card"]);
    let view = button(
        "View goal",
        fresh(json!({"tab":"Goal detail","goal":r["id"]})),
        false,
    );
    let name = if d.metric == MetricId::Vocabulary {
        "Known words"
    } else {
        "Mature words"
    };
    let deadline = e["deadline_day"].as_i64().map(|n| n as i32).or(d.deadline);
    let far = |day: i32| {
        let s = on_date(day, today);
        if s.ends_with(char::is_alphabetic) {
            format!("{s} {}", &format_ymd(day)[..4])
        } else {
            s
        }
    };
    let mut sub = name.to_owned();
    if let Some(day) = deadline {
        sub += &format!(" · Due {}", far(day))
    }
    let mut lines = p.course(r, &d);
    lines["t"] = json!("lines");
    let left = e["remaining"].as_i64().unwrap_or(0).max(0);
    let mut rows = vec![];
    let row = |icon: &str,
               tone: &str,
               title: String,
               sub: String,
               value: String,
               button: &Value| json!({"icon":icon,"tone":tone,"title":title,"sub":sub,"value":value,"button":button});
    if let Some(day) = e["outcome"]["crossed"].as_i64() {
        rows.push(row(
            "trophy",
            "yellow",
            aim(&d, d.target),
            format!("Reached {}", on_date(day as i32, today)),
            "Done".into(),
            &view,
        ))
    } else if let Some(day) = e["eta"].as_i64().map(|n| n as i32) {
        let (tone, when) = match deadline.map(|end| end - day) {
            None => ("accent", String::new()),
            Some(0) => ("green", "On the last day".to_owned()),
            Some(n) => (
                if n > 0 { "green" } else { "yellow" },
                format!(
                    "{} {} the deadline",
                    plural(n.unsigned_abs() as usize, "day"),
                    if n > 0 { "ahead of" } else { "after" }
                ),
            ),
        };
        rows.push(row(
            "target",
            tone,
            format!("Expected {}", on_date(day, today)),
            when,
            format!("{} left", count(left as u64)),
            &view,
        ))
    } else {
        rows.push(row(
            "target",
            "accent",
            format!("{} to go", count(left as u64)),
            "Not enough recent days for an estimate".into(),
            String::new(),
            &view,
        ))
    }
    if let Some(s) = list(r, "steps").iter().rev().find(|s| s[2].is_i64()) {
        let goto = button(
            "Milestones",
            fresh(json!({"tab":"Milestones","goal":r["id"]})),
            false,
        );
        rows.push(row(
            "trophy",
            "yellow",
            aim(&d, s[1].as_i64().unwrap_or(0)),
            format!(
                "Reached {}",
                on_date(s[2].as_i64().unwrap_or(0) as i32, today)
            ),
            "Done".into(),
            &goto,
        ))
    }
    let monday = today - weekday(today) as i32;
    let points = list(e, "points");
    let before = points
        .iter()
        .rev()
        .find(|x| x[0].as_i64().is_some_and(|n| n < i64::from(monday)))
        .and_then(|x| x[1].as_f64());
    let grown = before
        .zip(points.last().and_then(|x| x[1].as_f64()))
        .map(|(a, b)| (b - a) as i64);
    rows.push(row(
        "chart",
        "lavender",
        "Word growth".into(),
        "See changes by source".into(),
        grown.map_or(String::new(), |n| {
            format!(
                "{}{}",
                if n < 0 { "−" } else { "+" },
                plural(n.unsigned_abs() as usize, "word")
            )
        }),
        &to("Word growth", "Vocabulary"),
    ));
    let mut out = json!({
        "main":[{"t":"top","value":card["value"].as_str().unwrap_or_default().trim_end_matches(" words"),"sub":sub,"right":card["percent"],"tone":"accent"},
            {"t":"meter","n":card["n"]},lines,{"t":"foot","narrow":true,"title":"","sub":card["left"],"button":view}],
        "list":{"title":name,"all":button("See all",view["patch"].clone(),false),"items":rows},
        "links":{"title":"Goal actions","items":[link("target","View vocabulary goal",view.clone()),link("pencil","Change pinned goal",to("Change pinned goal","Goals")),link("plus","New goal",to("New goal","New goal"))]},
        "facts":[]});
    // The week's own goal explains the reading beside it.
    if let Some((w, wd)) = p
        .rows()
        .iter()
        .filter(|r| {
            matches!(
                r["status"].as_str(),
                Some("Active" | "Awaiting data" | "Completed")
            )
        })
        .filter_map(|r| Some((r, p.def(r)?)))
        .find(|(_, d)| {
            d.metric == MetricId::Reading && d.plan.cycle == Cycle::Week && d.scope == "language"
        })
    {
        out["facts"] = json!([
            fact("Weekly goal", amount(wd.target, "minutes")),
            fact(
                "Time remaining",
                match w["evaluation"]["remaining"].as_i64() {
                    Some(n) if n > 0 => amount(n, "minutes"),
                    _ => "Reached".into(),
                }
            )
        ]);
        out["second"] = button(
            "View weekly goal",
            fresh(json!({"tab":"Goal detail","goal":w["id"]})),
            false,
        )
    }
    Ok(out)
}
/// The Overview once its goal leads. A chosen period, book or table keeps the
/// page about reading, and `reading` is then absent from the board.
pub fn lead(board: &mut Value, goals: &Value) -> bool {
    let hero = &goals["hero"];
    if !hero.is_object() {
        return false;
    }
    if !board["reading"].is_object() {
        // The way back to the goal, from a page about reading.
        if let Some(menu) = board["period"]["menu"].as_array_mut() {
            menu.push(button("Pinned goal", json!({"ov_range":null,"ov_back":null,"ov_at":null,"ov_book":null,"ov_weekly":null,"ov_listening":null,"ov_table":null,"ov_active":null}), false))
        }
        return false;
    }
    let mut side = board["reading"].take();
    if let Some(facts) = side["facts"].as_array_mut() {
        facts.splice(0..0, list(hero, "facts").iter().cloned());
    }
    side["secondary"] = hero["second"].clone();
    board["side"] = side;
    for k in ["main", "list", "links"] {
        board[k] = hero[k].clone()
    }
    board["turn"] = board["period"].take();
    board["scope"] = json!({"label":"All sources","menu":[button("All sources",json!({}),true),button("Reading this week",json!({"ov_range":"week"}),false)]});
    for k in ["aside", "milestone"] {
        board[k] = Value::Null
    }
    true
}
pub(in super::super) fn answer(
    c: &Connection,
    v: &Value,
    shelf: Option<&shelf::Shelf>,
) -> Result<Value> {
    let q = &v["page"];
    let lang = Lang::from_code(required(v, "lang")?).ok_or("Unknown goal language")?;
    let today: i32 = v["today"].as_i64().ok_or("Missing study day")?.try_into()?;
    let mut req = v.clone();
    req["page"] = Value::Null;
    let cmd = &q["command"];
    let act = cmd["action"].as_str().unwrap_or("list");
    let trials = format!("trials:{}", lang.tag());
    let mut patch = Value::Null;
    let mut page = q.clone();
    page["command"] = Value::Null;
    let mut out;
    match act {
        "keep_trial" | "drop_trials" => {
            let mut kept: Vec<Value> = serde_json::from_str(&meta(c, &trials)?).unwrap_or_default();
            if act == "keep_trial" {
                kept.retain(|k| *k != cmd["trial"]);
                kept.insert(0, cmd["trial"].clone());
                kept.truncate(12)
            } else {
                kept.clear()
            }
            set(c, &trials, serde_json::to_string(&kept)?)?;
            out = command(c, &req, shelf)?
        }
        _ => {
            for (k, x) in cmd.as_object().into_iter().flatten() {
                req[k] = x.clone()
            }
            out = command(c, &req, shelf)?;
            patch = match act {
                "create" | "duplicate" | "annual" => {
                    fresh(json!({"tab":"Goal detail","goal":out["created"]}))
                }
                "edit" => fresh(json!({"tab":"Goal detail","goal":cmd["id"]})),
                "delete" => fresh(json!({"tab":"Goals","goal":null})),
                "list" => Value::Null,
                _ => json!({"g_confirm":null}),
            };
            for (k, x) in patch.as_object().into_iter().flatten() {
                page[k] = x.clone()
            }
            for k in ["action", "draft", "id", "effective", "confirm"] {
                req[k] = Value::Null
            }
        }
    }
    let p = Page {
        c,
        req: &req,
        q: &page,
        out: &out,
        shelf,
        lang,
        today,
    };
    let board = match p.s("tab") {
        "Goal detail" => p.detail(),
        "New goal" => p.picker(),
        "Goal" => p.editor(),
        "Schedules" => p.schedules(),
        "Milestones" => p.milestones(),
        "Combined goals" => p.combined(),
        "Try schedule" => p.trial(),
        _ => p.mine(),
    }?;
    let need = out["need"].take();
    Ok(json!({"board":board,"rows":[],"patch":patch,"need":need,"goals":out,"changed":act!="list"}))
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    fn ask(db: &mut Store, today: i32, page: Value) -> Value {
        let clock =
            json!({"at":i64::from(today)*86_400_000+36_000_000,"offset":0,"cutoff":0,"zone":"UTC"});
        db.apply(json!({"op":"goals","lang":"zh","today":today,"clock":clock,"catalog":[{"id":"a","title":"雾渡"},{"id":"b","title":"紙上花園","series":"花園"}],"page":page})).unwrap()
    }
    fn press(db: &mut Store, today: i32, page: &Value, b: &Value) -> Value {
        assert_ne!(b["off"], true, "{b}");
        let mut q = page.clone();
        for (k, v) in b["patch"].as_object().into_iter().flatten() {
            q[k] = v.clone()
        }
        if b["send"].is_object() {
            q["command"] = b["send"].clone()
        }
        let v = ask(db, today, q.clone());
        q["command"] = Value::Null;
        for (k, x) in v["patch"].as_object().into_iter().flatten() {
            q[k] = x.clone()
        }
        json!({"q":q,"v":v})
    }
    fn block<'a>(v: &'a Value, t: &str) -> &'a Value {
        list(&v["board"], "main")
            .iter()
            .find(|b| b["t"] == t)
            .unwrap_or(&Value::Null)
    }
    #[test]
    fn progress_goal_pages_create_edit_and_delete() {
        let mut db = Store::open(Path::new(":memory:")).unwrap();
        let today = parse_ymd("2026-12-18").unwrap();
        let q = json!({"tab":"New goal"});
        let v = ask(&mut db, today, q.clone());
        assert_eq!(list(block(&v, "rows"), "rows").len(), 6);
        assert_eq!(v["board"]["side"]["facts"][1]["value"], "Mon 21 Dec");
        // The suggestion is a complete goal.
        let s = press(&mut db, today, &q, &v["board"]["side"]["primary"]);
        assert_eq!(s["v"]["board"]["side"]["value"], "1 h 40 min");
        assert_eq!(
            s["v"]["board"]["side"]["facts"][0],
            json!({"label":"Mon 21 Dec","value":"20 min"})
        );
        assert_eq!(
            list(block(&s["v"], "days"), "days")
                .iter()
                .filter(|d| d["on"] == true)
                .count(),
            5
        );
        let s = press(&mut db, today, &s["q"], &block(&s["v"], "ends")["go"]);
        assert_eq!(s["q"]["tab"], "Goal detail");
        assert!(s["q"]["g_target"].is_null());
        // It starts on Monday, so there is no finish to be early for.
        assert_eq!(
            block(&s["v"], "foot")["sub"].as_str(),
            Some("Upcoming · starts in 3 days")
        );
        let id = s["q"]["goal"].as_str().unwrap().to_owned();
        // Its schedule: one break removes a day's share.
        let q = json!({"tab":"Schedules","goal":id,"g_rest":"2026-12-25"});
        let v = ask(&mut db, today, q.clone());
        assert_eq!(v["board"]["side"]["value"], "80 minutes");
        assert_eq!(v["board"]["side"]["sub"], "4 reading days · 3 days off");
        assert_eq!(v["board"]["side"]["facts"][0]["value"], "100 min");
        assert_eq!(
            v["board"]["side"]["facts"][1],
            json!({"label":"Fri 25 Dec","value":"Planned break","tone":"yellow"})
        );
        let s = press(&mut db, today, &q, &block(&v, "ends")["go"]);
        assert_eq!(s["v"]["goals"]["rows"][0]["options"]["rest"], "2026-12-25");
        // Deleting asks first.
        let q = json!({"tab":"Goal detail","goal":id});
        let v = ask(&mut db, today, q.clone());
        let menu = v["board"]["links"]["items"]
            .as_array()
            .unwrap()
            .last()
            .unwrap()["menu"]
            .as_array()
            .unwrap()
            .clone();
        let s = press(&mut db, today, &q, menu.last().unwrap());
        assert_eq!(s["v"]["goals"]["rows"].as_array().unwrap().len(), 1);
        let s = press(
            &mut db,
            today,
            &s["q"],
            &block(&s["v"], "buttons")["buttons"][1],
        );
        assert_eq!(s["q"]["tab"], "Goals");
        assert!(s["v"]["goals"]["rows"].as_array().unwrap().is_empty());
    }
    #[test]
    fn progress_goal_slow_pace_is_said_in_days() {
        use crate::goals::spaced;
        assert_eq!(spaced(1. / 30.), Some(30));
        // Rounded towards the faster pace.
        assert_eq!(spaced(2. / 25.), Some(12));
        assert_eq!((spaced(0.6), spaced(0.), spaced(3.)), (None, None, None));
        assert_eq!(a_day(1. / 30., "books"), "1 book every 30 days");
        assert_eq!(a_day(2.2, "books"), "3 books/day");
        assert_eq!(qty(0, "book"), "0 books");
        assert_eq!(a_day(0.2, "%"), "1%/day");
    }
    #[test]
    fn progress_goal_pages_keep_a_wrong_draft() {
        let mut db = Store::open(Path::new(":memory:")).unwrap();
        let today = parse_ymd("2026-12-18").unwrap();
        for bad in [
            json!({"g_target":"many"}),
            json!({"g_start":"soon"}),
            json!({"g_rest":"2026-13-40"}),
            json!({"g_weights":"0,0,0,0,0,0,0"}),
        ] {
            let mut q = json!({"tab":"Goal","g_new":true});
            for (k, v) in bad.as_object().unwrap() {
                q[k] = v.clone()
            }
            let v = ask(&mut db, today, q);
            assert_eq!(block(&v, "note")["tone"], "red", "{bad}");
            assert_eq!(block(&v, "ends")["go"]["off"], true, "{bad}");
        }
        assert!(
            ask(&mut db, today, json!({"tab":"Goals"}))["goals"]["rows"]
                .as_array()
                .unwrap()
                .is_empty()
        );
    }
    #[test]
    fn progress_goal_pages_cover_every_measure() {
        let mut db = Store::open(Path::new(":memory:")).unwrap();
        let today = parse_ymd("2026-12-18").unwrap();
        let q = json!({"tab":"New goal","g_open":"all"});
        let v = ask(&mut db, today, q.clone());
        let rows = list(block(&v, "rows"), "rows").to_vec();
        assert_eq!(rows.len(), MetricId::GOALS.len());
        for r in rows {
            let s = press(&mut db, today, &q, &r["button"]);
            assert!(block(&s["v"], "ends").is_object(), "{r}");
        }
        for tab in [
            "Goals",
            "Schedules",
            "Milestones",
            "Combined goals",
            "Try schedule",
            "Goal detail",
        ] {
            assert!(
                ask(&mut db, today, json!({"tab":tab}))["board"]["title"].is_string(),
                "{tab}"
            );
        }
    }
    #[test]
    fn progress_goal_pages_combine_and_step() {
        let mut db = Store::open(Path::new(":memory:")).unwrap();
        let today = parse_ymd("2026-12-18").unwrap();
        let q = json!({"tab":"Combined goals","g_open":"annual"});
        let v = ask(&mut db, today, q.clone());
        let s = press(&mut db, today, &q, &block(&v, "ends")["go"]);
        assert_eq!(s["v"]["goals"]["rows"].as_array().unwrap().len(), 4);
        let v = ask(&mut db, today, json!({"tab":"Combined goals"}));
        assert_eq!(v["board"]["side"]["value"], "All 3 required");
        let q = json!({"tab":"Combined goals","g_open":"members"});
        let v = ask(&mut db, today, q.clone());
        let id = block(&v, "rows")["rows"][0]["button"]["patch"]["g_members"].clone();
        assert_eq!(id.as_array().unwrap().len(), 2);
        // A chain of milestones, split evenly.
        let q = json!({"tab":"Goal","g_new":true,"g_metric":"Cards","g_cycle":"Once","g_target":"100","g_end":"2027-01-17","g_count":"2"});
        let v = ask(&mut db, today, q.clone());
        let s = press(&mut db, today, &q, &block(&v, "ends")["go"]);
        let v = ask(
            &mut db,
            today,
            json!({"tab":"Milestones","goal":s["q"]["goal"]}),
        );
        let steps = list(block(&v, "rows"), "rows").to_vec();
        assert_eq!(steps.len(), 2);
        assert_eq!(steps[0]["title"], "50 cards");
        assert_eq!(v["board"]["side"]["facts"][1]["label"], "Cards left");
    }
    #[test]
    fn progress_goal_trial_saves_nothing_but_itself() {
        let mut db = Store::open(Path::new(":memory:")).unwrap();
        let today = parse_ymd("2026-12-18").unwrap();
        let q = json!({"tab":"Try schedule","g_minutes":"28"});
        let v = ask(&mut db, today, q.clone());
        let s = press(&mut db, today, &q, &v["board"]["side"]["primary"]);
        assert!(s["v"]["goals"]["rows"].as_array().unwrap().is_empty());
        assert_eq!(
            s["v"]["board"]["links"]["items"][1]["menu"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
        assert_eq!(super::super::page::by(today, today), "today");
    }
}

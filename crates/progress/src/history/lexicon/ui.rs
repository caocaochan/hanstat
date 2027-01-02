//! Rows both clients draw. A row can carry a label, a cover, buttons, a chart,
//! a text field or a patch for the query. Every chart has a sentence per point,
//! which is what a screen reader, the keyboard and the tooltip read.
use super::*;

/// One request of the Progress sections.
pub(super) struct Ctx<'a> {
    pub c: &'a Connection,
    pub lang: &'a str,
    pub l: hanstat_reading_core::lang::Lang,
    pub v: &'a Value,
    pub today: i32,
    /// The inspected day, never after today.
    pub end: i32,
}
impl Ctx<'_> {
    pub fn num(&self, key: &str, default: i32) -> i32 {
        num(self.v, key, default)
    }
    pub fn text<'b>(&'b self, key: &str, default: &'b str) -> &'b str {
        field(self.v, key, default)
    }
    /// A saved title from reading history (`meta("title:{id}")`), for comics and deleted books.
    pub fn saved_title(&self, id: &str) -> Option<String> {
        super::meta(self.c, &format!("title:{id}"))
            .ok()
            .map(|t| t.trim().to_owned())
            .filter(|t| !t.is_empty())
    }
    /// A comic's title, which the Library does not have.
    pub fn comic(&self, id: &str) -> Option<String> {
        hanstat_stats::stats::is_comic(id)
            .then(|| self.saved_title(id))
            .flatten()
    }
    /// Display name for a book or comic: live Library title if present, saved title for a
    /// comic, `"{title} (not in Library)"` for a deleted book with a saved name, or `fallback`.
    pub fn book_name(&self, s: Option<&shelf::Shelf>, id: &str, fallback: &str) -> String {
        self.known_book_name(s, id)
            .unwrap_or_else(|| fallback.to_owned())
    }
    /// Same as [`Self::book_name`], returning `None` when no name is known at all.
    pub fn known_book_name(&self, s: Option<&shelf::Shelf>, id: &str) -> Option<String> {
        if let Some(live) = s.and_then(|s| s.live_title(id)) {
            return Some(live.to_owned());
        }
        if hanstat_stats::stats::is_comic(id) {
            return self.saved_title(id);
        }
        self.saved_title(id)
            .map(|t| format!("{t} (not in Library)"))
    }
    /// How many days a report shows until another period is chosen.
    pub fn days(&self) -> i32 {
        let usual = match self.text("tab", "Vocabulary") {
            "Pace" | "Lookups" => 28,
            "Difficult words" | "Learned" => 30,
            "Comfort" => 36600,
            "Coverage" => 183,
            // The week so far.
            "Vocabulary" => crate::schedule::weekday(self.end) as i32 + 1,
            _ => 90,
        };
        self.num("days", usual).clamp(1, 36600)
    }
    /// The inspected range: `days` study days up to `end`.
    pub fn span(&self) -> (i32, i32) {
        (self.end - self.days() + 1, self.end)
    }
    pub fn aliases(&self) -> Result<Map<String, String>> {
        Ok(self
            .c
            .prepare("SELECT old,book FROM aliases")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?)
    }
}
pub(super) fn head(s: impl ToString) -> Value {
    json!({"headline":true,"label":s.to_string()})
}
pub(super) fn send(label: &str, cmd: Value) -> Value {
    json!({"label":label,"send":cmd})
}
/// A text field. Submitting it patches `key`.
pub(super) fn input(key: &str, label: &str, value: impl ToString, kind: &str) -> Value {
    json!({"input":key,"label":label,"value":value.to_string(),"kind":kind})
}
pub(super) fn buttons(items: Vec<Value>) -> Value {
    json!({"buttons":items})
}
pub(super) fn book(id: &str, label: impl ToString, buttons: Vec<Value>) -> Value {
    let mut row = json!({"cover":id,"label":label.to_string()});
    if !buttons.is_empty() {
        row["buttons"] = json!(buttons)
    }
    row
}
pub(super) fn open(id: &str) -> Value {
    json!({"label":"Open book","action":"open","book":id})
}
pub(super) fn read(id: &str) -> Value {
    json!({"label":"Read","action":"book","book":id})
}
pub(in super::super) fn plural(n: usize, unit: &str) -> String {
    format!(
        "{} {unit}{}",
        hanstat_stats::stats::format_int_commas(n as u64),
        if n == 1 { "" } else { "s" }
    )
}
pub(super) fn duration(ms: i64) -> String {
    let min = ms / 60000;
    match min {
        0 => format!("{}s", ms / 1000),
        1..=59 => format!("{min} min"),
        _ => format!("{}h {}m", min / 60, min % 60),
    }
}
/// Period buttons shared by every dated chart.
pub(super) fn periods(x: &Ctx, first: i32, choices: &[i32]) -> Value {
    let days = x.days();
    let mut b = vec![];
    if x.end - days >= first {
        b.push(button("Earlier", json!({"end":x.end-days,"page":0}), false))
    }
    for &d in choices {
        let label = match d {
            183 => "6 months".to_string(),
            365 => "1 year".to_string(),
            36600 => "All time".to_string(),
            _ => format!("{d} days"),
        };
        b.push(button(label, json!({"days":d,"page":0}), d == days))
    }
    if x.end < x.today {
        b.push(button(
            "Later",
            json!({"end":(x.end+days).min(x.today),"page":0}),
            false,
        ));
        b.push(button("Today", json!({"end":x.today,"page":0}), false))
    }
    buttons(b)
}
pub(super) struct Line<'a> {
    pub name: &'a str,
    pub values: Vec<Option<f64>>,
}
/// `at` names each position, `picks` is the patch a chosen position sends.
pub(super) struct Plot<'a> {
    pub at: Vec<String>,
    pub picks: Vec<Value>,
    pub unit: &'a str,
    pub lines: Vec<Line<'a>>,
    pub bars: bool,
    /// A fixed range, else 0 to the largest value.
    pub range: Option<(f64, f64)>,
    /// Where its lines start among the page's series, so one name keeps one
    /// colour and one switch in every chart.
    pub first: usize,
}
fn short(n: f64) -> String {
    let s = if n.abs() >= 1000. {
        let abs = hanstat_stats::stats::format_int_commas(n.abs().round() as u64);
        return if n < 0. { format!("-{abs}") } else { abs };
    } else if n.fract().abs() < 0.05 {
        format!("{n:.0}")
    } else {
        format!("{n:.1}")
    };
    if s == "-0" { "0".into() } else { s }
}
impl Plot<'_> {
    /// The chart, its series switches and, on request, the same values as rows.
    pub fn show(self, v: &Value, rows: &mut Vec<Value>) {
        let n = self.at.len();
        if n == 0
            || self
                .lines
                .iter()
                .all(|l| l.values.iter().all(Option::is_none))
        {
            rows.push(line("No measured points in this period."));
            return;
        }
        // Keep a decade readable and the payload small.
        let step = n.div_ceil(180);
        let keep = (0..n)
            .filter(|i| i % step == (n - 1) % step)
            .collect::<Vec<_>>();
        let hide = num(v, "hide", 0);
        let mut lo = 0f64;
        let mut hi = 0f64;
        if let Some((a, b)) = self.range {
            (lo, hi) = (a, b)
        } else {
            for x in self.lines.iter().flat_map(|l| l.values.iter().flatten()) {
                lo = lo.min(*x);
                hi = hi.max(*x)
            }
            if hi > 0. {
                hi = hanstat_stats::stats::nice_y_ticks(hi).0.max(hi)
            }
        }
        if hi <= lo {
            hi = lo + 1.
        }
        let label = |i: usize| {
            let parts = self
                .lines
                .iter()
                .enumerate()
                .filter(|(k, _)| hide & (1 << (k + self.first)) == 0)
                .map(|(_, l)| {
                    let value = l.values[i]
                        .map(|x| {
                            // Nobody learns half a word.
                            let whole = matches!(self.unit, "words" | "cards");
                            format!("{} {}", short(if whole { x.round() } else { x }), self.unit)
                        })
                        .unwrap_or_else(|| "not measured".into());
                    if self.lines.len() == 1 {
                        value.trim().to_string()
                    } else {
                        format!("{} {}", l.name, value.trim())
                    }
                })
                .collect::<Vec<_>>();
            format!("{} · {}", self.at[i], parts.join(" · "))
        };
        let labels = keep.iter().map(|&i| label(i)).collect::<Vec<_>>();
        let picks = keep
            .iter()
            .map(|&i| self.picks.get(i).cloned().unwrap_or_default())
            .collect::<Vec<_>>();
        let series=self.lines.iter().enumerate().map(|(k,l)|json!({
            "name":l.name,"on":hide&(1<<(k+self.first))==0,
            "values":keep.iter().map(|&i|l.values[i].map(|x|((x-lo)/(hi-lo)).clamp(0.,1.))).collect::<Vec<_>>()})).collect::<Vec<_>>();
        let whole = matches!(self.unit, "words" | "cards");
        let ticks = (0..=4)
            .map(|k| {
                let v = lo + (hi - lo) * (k as f64) / 4.;
                short(if whole { v.round() } else { v })
            })
            .collect::<Vec<_>>();
        rows.push(
            json!({"plot":{"labels":labels,"picks":picks,"series":series,"bars":self.bars,"first":self.first,
            "ticks":ticks,"unit":self.unit,
            "range":format!("{}–{} {}",short(lo),short(if self.unit=="words"{hi.round()}else{hi}),self.unit).trim(),
            "start":self.at[keep[0]],"end":self.at[*keep.last().unwrap()]}}),
        );
        if self.lines.len() > 1 {
            rows.push(
                json!({"legend":true,"lines":!self.bars,"first":self.first,"buttons":self.lines.iter().enumerate().map(|(k,l)|
                button(l.name,json!({"hide":hide^(1<<(k+self.first))}),hide&(1<<(k+self.first))==0)).collect::<Vec<_>>()}),
            )
        }
        let table = v["table"] == true;
        rows.push(buttons(vec![button(
            if table { "Hide table" } else { "Show as table" },
            json!({"table":!table}),
            table,
        )]));
        if table {
            let mut last = String::new();
            for (text, pick) in labels.into_iter().zip(picks).rev() {
                // Unchanged days say nothing new.
                let value = text.split_once(" · ").map_or("", |p| p.1).to_owned();
                if value == last {
                    continue;
                }
                last = value;
                let mut row = line(text);
                if !pick.is_null() {
                    row["patch"] = pick
                }
                rows.push(row)
            }
        }
    }
}
/// Sample days for a chart, always including the last one.
pub(super) fn days(from: i32, to: i32) -> Vec<i32> {
    if from > to {
        return vec![];
    }
    let step = ((to - from) / 180 + 1).max(1) as usize;
    let mut out = (from..=to).rev().step_by(step).collect::<Vec<_>>();
    out.reverse();
    out
}
pub(super) fn median(v: &mut [f64]) -> Option<f64> {
    v.sort_by(f64::total_cmp);
    let n = v.len();
    match n {
        0 => None,
        _ if n % 2 == 1 => Some(v[n / 2]),
        _ => Some((v[n / 2 - 1] + v[n / 2]) / 2.),
    }
}

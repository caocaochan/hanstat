//! How much of a published word list you know.
//!
//! **Not circular.** A level you switched on as a word list says that you know
//! its words. It cannot also be the proof, so levels of the list being measured,
//! in any edition, never count here.
//!
//! **Frozen.** A goal keeps the edition, the levels, the number of entries and a
//! fingerprint of them. When a later version of 夜读 carries another list under
//! the same name, the goal has no value instead of a wrong one.
use super::{
    known::{Basis, Known},
    shelf::Shelf,
    ui::*,
    *,
};
use hanstat_reading_core::lang::Lang;
use hanstat_reading_core::vocab::{self, Curriculum};
use hanstat_stats::stats::format_int_commas as count;
use std::sync::{Arc, Mutex};

/// Code, list, name.
type Edition = (&'static str, Curriculum, &'static str);
fn editions(l: Lang) -> &'static [Edition] {
    match l {
        Lang::Zh => &[
            ("hsk", Curriculum::Hsk2025, "HSK 3.0 (2025)"),
            ("2021", Curriculum::Hsk2021, "HSK 3.0 (2021)"),
            ("hsk2", Curriculum::Hsk2, "HSK 2.0 (2012)"),
            ("tocfl", Curriculum::Tocfl, "TOCFL (2024)"),
        ],
        Lang::Ko => &[("ko", Curriculum::Korean, "NIKL graded words")],
        Lang::Ja => &[("ja", Curriculum::Jlpt, "JLPT (unofficial)")],
        Lang::En => &[("en", Curriculum::CefrEn, "CEFR by word frequency")],
        Lang::De => &[("de", Curriculum::CefrDe, "CEFR by word frequency")],
        Lang::Fr => &[("fr", Curriculum::CefrFr, "CEFR by word frequency")],
        Lang::Es => &[("es", Curriculum::CefrEs, "CEFR by word frequency")],
        Lang::Id => &[("id", Curriculum::CefrId, "CEFR by word frequency")],
    }
}
pub(super) struct Entry {
    pub level: u8,
    pub shown: &'static str,
    pub keys: Vec<String>,
}
static ENTRIES_KEPT: Mutex<Vec<(Curriculum, Arc<Vec<Entry>>)>> = Mutex::new(vec![]);
#[allow(clippy::type_complexity)]
static RULES_KEPT: Mutex<Vec<(Lang, Vec<(String, String)>)>> = Mutex::new(vec![]);
pub(super) fn trim_memory() {
    ENTRIES_KEPT
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clear();
    RULES_KEPT.lock().unwrap_or_else(|e| e.into_inner()).clear();
}
/// The unique entries of a list, each at its lowest level.
pub(super) fn entries(l: Lang, c: Curriculum) -> Arc<Vec<Entry>> {
    let mut kept = ENTRIES_KEPT.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, v)) = kept.iter().find(|x| x.0 == c) {
        return v.clone();
    }
    let mut all = vocab::spellings(c);
    all.sort_by_key(|e| e.0);
    let mut seen = std::collections::HashSet::new();
    let mut out = vec![];
    for (level, words) in all {
        let mut keys = vec![];
        for w in &words {
            let k = known::key(l, w);
            if l == Lang::En {
                keys.extend(hanstat_reading_core::en::us_uk_variants(&k))
            } else if l == Lang::Id {
                keys.extend(hanstat_reading_core::id::credit_equivalents(&k))
            }
            keys.insert(0, k);
        }
        // Its first spelling decides whether the list already had it.
        let first = known::key(l, words[0]);
        if first.is_empty() || !seen.insert(first) {
            continue;
        }
        keys.sort();
        keys.dedup();
        out.push(Entry {
            level,
            shown: words[0],
            keys,
        });
    }
    let out = Arc::new(out);
    kept.push((c, out.clone()));
    out
}
/// What a goal measures, as `list/hsk/1-3/own/2272/0123abcd`.
#[derive(Clone, Debug, PartialEq)]
pub(in super::super) struct Rule {
    code: &'static str,
    list: Curriculum,
    from: u8,
    to: u8,
    by: &'static str,
    entries: usize,
    print: String,
}
const BY: [(&str, &str); 3] = [
    ("own", "Evidence only"),
    ("all", "Estimated"),
    ("mature", "Mature in Anki"),
];
fn basis(by: &str, list: Curriculum) -> Basis {
    match by {
        "all" => Basis::Without(list),
        "mature" => Basis::Mature,
        _ => Basis::Own,
    }
}
impl Rule {
    fn of(l: Lang, e: &Edition, from: u8, to: u8, by: &'static str) -> Self {
        let all = entries(l, e.1);
        let inside = all
            .iter()
            .filter(|w| (from..=to).contains(&w.level))
            .map(|w| format!("{}{}", w.level, w.shown))
            .collect::<Vec<_>>();
        Self {
            code: e.0,
            list: e.1,
            from,
            to,
            by,
            entries: inside.len(),
            print: digest(inside.join("\n"))[..8].to_owned(),
        }
    }
    pub fn text(&self) -> String {
        format!(
            "list/{}/{}-{}/{}/{}/{}",
            self.code, self.from, self.to, self.by, self.entries, self.print
        )
    }
    pub fn parse(l: Lang, s: &str) -> Option<Self> {
        let p = s.split('/').collect::<Vec<_>>();
        let ["list", code, levels, by, n, print] = p[..] else {
            return None;
        };
        let e = editions(l).iter().find(|e| e.0 == code)?;
        let (from, to) = levels.split_once('-')?;
        let (from, to) = (from.parse().ok()?, to.parse().ok()?);
        let last = vocab::curriculum_levels(e.1).last()?.level;
        if from < 1 || from > to || to > last || print.len() != 8 {
            return None;
        }
        Some(Self {
            code: e.0,
            list: e.1,
            from,
            to,
            by: BY.iter().find(|b| b.0 == by)?.0,
            entries: n.parse().ok()?,
            print: print.to_owned(),
        })
    }
    /// The list still says what it said when the goal was made.
    fn intact(&self, l: Lang) -> bool {
        editions(l)
            .iter()
            .find(|e| e.0 == self.code)
            .is_some_and(|e| Self::of(l, e, self.from, self.to, self.by) == *self)
    }
}
fn span(c: Curriculum, from: u8, to: u8) -> String {
    let name = |n| vocab::short_level_label(c, n);
    if from == to {
        name(from)
    } else {
        format!("{} to {}", name(from), name(to))
    }
}
/// The rules the goal editor offers: every level of the first list, up to it,
/// and the others whole.
pub(in super::super) fn rules(l: Lang) -> Vec<(String, String)> {
    let mut kept = RULES_KEPT.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, v)) = kept.iter().find(|x| x.0 == l) {
        return v.clone();
    }
    let mut out = vec![];
    for (i, e) in editions(l).iter().enumerate() {
        let last = vocab::curriculum_levels(e.1).last().map_or(1, |x| x.level);
        for to in if i == 0 { 1..=last } else { last..=last } {
            out.push((
                Rule::of(l, e, 1, to, "own").text(),
                format!("{} · {}", e.2, span(e.1, 1, to)),
            ))
        }
    }
    kept.push((l, out.clone()));
    out
}
/// Hundredths of a percent of a list, by day.
pub(in super::super) fn series(
    c: &Connection,
    l: Lang,
    today: i32,
    rule: &str,
) -> Result<(Map<i32, i64>, Set<i32>)> {
    let r = Rule::parse(l, rule).ok_or("Unknown word list")?;
    if !r.intact(l) {
        return Ok(Default::default());
    }
    let k = Known::by(c, l.tag(), today, basis(r.by, r.list))?;
    let Some((first, _)) = k.first else {
        return Ok(Default::default());
    };
    let all = entries(l, r.list);
    let mut by = std::collections::HashMap::<&str, Vec<usize>>::new();
    for (i, e) in all.iter().enumerate() {
        if (r.from..=r.to).contains(&e.level) {
            for key in &e.keys {
                by.entry(key).or_default().push(i)
            }
        }
    }
    let mut on = std::collections::HashMap::<usize, Set<String>>::new();
    let mut out = Map::from([(first, 0)]);
    let share = |n: usize| n as i64 * 10_000 / r.entries.max(1) as i64;
    for (day, w, best) in k.turns() {
        // Words can be recorded without matching scripts.
        let key = known::key(l, w);
        for &i in by.get(key.as_str()).into_iter().flatten() {
            let v = on.entry(i).or_default();
            if best.is_some() {
                v.insert(w.to_owned());
            } else {
                v.remove(w);
                if v.is_empty() {
                    on.remove(&i);
                }
            }
        }
        out.insert(day, share(on.len()));
    }
    out.insert(today, share(on.len()));
    Ok((out, k.bulk.clone()))
}
/// 0 known, 1 learning, 2 remaining.
pub(super) fn standing<'a>(k: &Known, keys: impl IntoIterator<Item = &'a String>) -> usize {
    let mut out = 2;
    for w in keys {
        if k.now(w).is_some() {
            return 0;
        }
        if k.learning(w) {
            out = 1
        }
    }
    out
}
pub(super) const PARTS: [&str; 3] = ["Known", "Learning", "Remaining"];

/// `Levels 1–4`, or the level's own name.
fn range(c: Curriculum, from: u8, to: u8) -> String {
    let name = |n| vocab::short_level_label(c, n);
    let (a, b) = (name(from), name(to));
    if from == to {
        return a;
    }
    let bare = |s: &str| {
        s.strip_prefix("Level ")
            .or(s.strip_prefix("Band 7–"))
            .map(str::to_owned)
    };
    match (bare(&a), bare(&b)) {
        (Some(a), Some(b)) => format!("Levels {a}–{b}"),
        _ => format!("{a}–{b}"),
    }
}
pub(super) fn show(x: &Ctx, s: &Shelf, rows: &mut Vec<Value>) -> Result<Value> {
    let list = editions(x.l);
    let e = list
        .iter()
        .find(|e| e.0 == x.text("edition", ""))
        .unwrap_or(&list[0]);
    let by = BY
        .iter()
        .find(|b| b.0 == x.text("edition_by", "own"))
        .unwrap_or(&BY[0]);
    let k = Known::by(x.c, x.lang, x.today, basis(by.0, e.1))?;
    let all = entries(x.l, e.1);
    let state = all
        .iter()
        .map(|w| standing(&k, &w.keys))
        .collect::<Vec<_>>();
    let levels = vocab::curriculum_levels(e.1);
    let up = x.v["cumulative"] != false;
    let picked = x
        .text("open", "")
        .strip_prefix("level:")
        .and_then(|n| n.parse::<u8>().ok())
        .filter(|n| levels.iter().any(|l| l.level == *n));
    if picked.is_none() {
        if list.len() > 1 {
            rows.push(buttons(
                list.iter()
                    .map(|a| button(a.2, json!({"edition":a.0}), a.0 == e.0))
                    .collect(),
            ))
        }
        rows.push(buttons(
            BY.map(|b| button(b.1, json!({"edition_by":b.0}), b == *by))
                .to_vec(),
        ));
        rows.push(buttons(vec![
            button("Each level", json!({"cumulative":false}), !up),
            button("Up to each level", json!({"cumulative":true}), up),
        ]));
    }
    let tally = |from: u8, to: u8| {
        let mut n = [0usize; 3];
        for (w, st) in all.iter().zip(&state) {
            if (from..=to).contains(&w.level) {
                n[*st] += 1
            }
        }
        n
    };
    let pct = |n: [usize; 3]| {
        let total = n.iter().sum::<usize>();
        if total == 0 {
            0.0
        } else if n[0] == total {
            100.0
        } else {
            ((100. * n[0] as f64 / total as f64) * 10.0).floor() / 10.0
        }
    };
    let bar = |level: u8, n: [usize; 3], label: String| {
        let pick =
            |i: usize| json!({"open":format!("level:{level}"),"level_part":PARTS[i],"page":0});
        json!({"bar":[n[0],n[1]],"max":n.iter().sum::<usize>().max(1),"picks":[pick(0),pick(1),pick(2)],"label":label,
            "buttons":(0..3).filter(|i|n[*i]>0).map(|i|json!({"label":format!("{} {}",count(n[i] as u64),PARTS[i].to_lowercase()),"patch":pick(i)})).collect::<Vec<_>>()})
    };
    let name = |level: u8| span(e.1, if up { 1 } else { level }, level);
    if let Some(level) = picked {
        let from = if up { 1 } else { level };
        let n = tally(from, level);
        let all_known = if by.0 != "all" {
            Some(Known::by(x.c, x.lang, x.today, Basis::All)?)
        } else {
            None
        };
        rows.push(head(format!("{} · {}", e.2, name(level))));
        rows.push(buttons(
            BY.map(|b| button(b.1, json!({"edition_by":b.0,"page":0}), b == *by))
                .to_vec(),
        ));
        rows.push(line(format!(
            "{} of {} known, {:.1}% · {} · {}",
            count(n[0] as u64),
            plural(n.iter().sum(), "word"),
            pct(n),
            format_args!("{} being learned", count(n[1] as u64)),
            by.1.to_lowercase()
        )));
        let part = x.text("level_part", PARTS[2]);
        rows.push(buttons(
            (0..3)
                .map(|i| {
                    button(
                        format!("{} {}", PARTS[i], count(n[i] as u64)),
                        json!({"level_part":PARTS[i],"page":0}),
                        part == PARTS[i],
                    )
                })
                .collect(),
        ));
        rows.push(choices(
            x.v,
            "level_sort",
            &["Most used in your Library", "List order"],
        ));
        let u = s.used();
        let mut items = all
            .iter()
            .zip(&state)
            .filter(|(w, st)| (from..=level).contains(&w.level) && PARTS[**st] == part)
            .map(|(w, _)| {
                let n = w
                    .keys
                    .iter()
                    .filter_map(|k| u.words.get(k.as_str()))
                    .map(|e| e.count)
                    .sum::<u64>();
                (w, n)
            })
            .collect::<Vec<_>>();
        if x.text("level_sort", "Most used in your Library") != "List order" {
            items.sort_by_key(|(w, n)| (std::cmp::Reverse(*n), w.level))
        }
        let label = format!("{} · {}, {}", e.2, name(level), by.1.to_lowercase());
        let mut then = vec![goal::offer(
            "Set as a goal",
            json!({"metric":"Curriculum","scope":"language","books":[],"rule":Rule::of(x.l,e,from,level,by.0).text(),"label":label}),
            ((pct(n) / 10.).floor() as i64 * 10 + 10).clamp(10, 100),
            "Levels",
        )];
        if !items.is_empty() {
            then.push(json!({"label":"Export this list","action":"export",
                "name":format!("{} {} {}.txt",e.2,name(level),part.to_lowercase()),
                "text":items.iter().map(|(w,n)|format!("{}\t{n}",w.shown)).collect::<Vec<_>>().join("\n")}))
        }
        rows.push(buttons(then));
        let items = items
            .into_iter()
            .map(|(w, n)| {
                let status = if let Some(hit) = w.keys.iter().find(|w| k.now(w).is_some()) {
                    k.label(hit).to_owned()
                } else if part == PARTS[1] {
                    if by.0 == "mature"
                        && w.keys
                            .iter()
                            .any(|w| all_known.as_ref().is_some_and(|ak| ak.now(w) == Some(1)))
                    {
                        "young in Anki".into()
                    } else {
                        "learning in Anki".into()
                    }
                } else if let Some(ak) = all_known.as_ref()
                    && let Some(hit) = w.keys.iter().find(|w| ak.now(w).is_some())
                {
                    format!("{} (not in {})", ak.label(hit), by.1.to_lowercase())
                } else {
                    "not known".into()
                };
                let target_key = w
                    .keys
                    .iter()
                    .find(|w| k.now(w).is_some())
                    .or_else(|| w.keys.iter().find(|w| k.learning(w)))
                    .or_else(|| {
                        all_known
                            .as_ref()
                            .and_then(|ak| w.keys.iter().find(|w| ak.now(w).is_some()))
                    })
                    .unwrap_or(&w.keys[0]);
                item(
                    format!(
                        "{} · {status}{}",
                        w.shown,
                        if n > 0 {
                            format!(" · {} in your Library", plural(n as usize, "time"))
                        } else {
                            " · not in your Library".into()
                        }
                    ),
                    target_key,
                )
            })
            .collect();
        paginate(rows, x.v, items);
        return Ok(words::part(
            "Word lists",
            format!(
                "{} of {}",
                count(n[0] as u64),
                plural(n.iter().sum(), "word")
            ),
            format!("{} · {}", range(e.1, from, level), e.2),
            Some(format!("{:.1}%", pct(n))),
            vec![],
            false,
        ));
    }
    let n = tally(1, u8::MAX);
    rows.push(head(format!(
        "{} of {} · {:.1}%",
        count(n[0] as u64),
        plural(n.iter().sum(), "word"),
        pct(n)
    )));
    rows.push(line(match by.0 {
        "all" => "Estimated from Anki, your marks, books you read, your word lists and other lists' levels. Levels of this list that you switched on do not count, since they would prove themselves.",
        "mature" => "Only words with a mature Anki card.",
        _ => "Only words in Anki or marked by you. Books you read and levels you switched on do not count.",
    }));
    rows.push(line(
        "This is word-list coverage. It is not a test score or a certificate.",
    ));
    for l in &levels {
        let n = tally(if up { 1 } else { l.level }, l.level);
        rows.push(bar(
            l.level,
            n,
            format!(
                "{} · {:.1}% of {}",
                name(l.level),
                pct(n),
                plural(n.iter().sum(), "word")
            ),
        ))
    }
    if x.l.is_latin() || x.l == Lang::Ja {
        rows.push(line(if x.l == Lang::Ja {
            "There is no official JLPT word list. This one is Jonathan Waller's."
        } else {
            "These levels were set by word frequency. They are not an official CEFR list."
        }))
    }
    let sums = levels
        .iter()
        .map(|l| (l.level, tally(if up { 1 } else { l.level }, l.level)))
        .collect::<Vec<_>>();
    let at = words::level_now(&sums, x.num("lv", 0));
    let level = sums[at].0;
    let from = if up { 1 } else { level };
    let u = s.used();
    let mut missing = all
        .iter()
        .zip(&state)
        .filter(|(w, st)| (from..=level).contains(&w.level) && **st == 2)
        .map(|(w, _)| {
            let (shown, n, books) = words::use_of(u, &w.keys);
            (
                shown.unwrap_or_else(|| w.shown.to_owned()),
                w.keys[0].clone(),
                vocab::short_level_label(e.1, w.level),
                n,
                books,
            )
        })
        .collect::<Vec<_>>();
    missing.sort_by_key(|w| std::cmp::Reverse(w.3));
    let export = json!({"label":"Export selection","action":"export","name":format!("{} {} missing.txt",e.2,range(e.1,from,level)),
        "text":missing.iter().map(|w|format!("{}\t{}",w.0,w.3)).collect::<Vec<_>>().join("\n")});
    missing.truncate(board::LONG);
    let n = sums[at].1;
    Ok(words::levels(words::Lists {
        edition: e.2,
        menu: list
            .iter()
            .map(|a| button(a.2, json!({"edition":a.0,"lv":null,"page":0}), a.0 == e.0))
            .collect(),
        up,
        custom: by.0 != "own" || !up,
        goal: goal::offer(
            "Set a level goal",
            json!({"metric":"Curriculum","scope":"language","books":[],"rule":Rule::of(x.l,e,from,level,by.0).text(),
                "label":format!("{} · {}, {}", e.2, name(level), by.1.to_lowercase())}),
            ((pct(n) / 10.).floor() as i64 * 10 + 10).clamp(10, 100),
            "Levels",
        ),
        levels: sums
            .iter()
            .map(|(l, n)| (*l, range(e.1, if up { 1 } else { *l }, *l), *n))
            .collect(),
        missing,
        at,
        export,
    }))
}
#[cfg(test)]
mod tests;
#[cfg(test)]
pub(super) fn prints() -> Vec<String> {
    [
        Lang::Zh,
        Lang::Ko,
        Lang::Ja,
        Lang::En,
        Lang::De,
        Lang::Fr,
        Lang::Es,
        Lang::Id,
    ]
    .into_iter()
    .flat_map(|l| {
        editions(l).iter().map(move |e| {
            let last = vocab::curriculum_levels(e.1).last().unwrap().level;
            Rule::of(l, e, 1, last, "own").text()
        })
    })
    .collect()
}

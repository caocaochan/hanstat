//! Achievements, off until they are turned on, and never needed by a goal.
//!
//! **Evidence.** Everything is worked out from dated history. When achievements
//! are turned on, the reader decides once whether earlier history counts. From
//! then on a reached tier is kept as a small record with its day, and stays when
//! the history behind it is corrected or deleted.
//!
//! **Identity.** Achievement and threshold name a tier, so two devices that
//! reach it make one record, and its points count once. A reset starts a new
//! round: records of an older round, also ones that arrive later, are ignored.
//!
//! **Quiet.** Only the check that follows a session may announce a tier, only
//! one reached since yesterday, and all of them in one line. Turning the
//! achievements on, an import and a sync announce nothing.
use super::*;
use reading::Data;

/// Raise it when an achievement is added. Never reuse an id or change a threshold.
pub(super) const VERSION: u32 = 1;
pub(super) const POINTS: [u32; 5] = [10, 25, 50, 100, 200];
pub(super) const RANKS: [(u32, &str); 6] = [
    (0, "First page"),
    (50, "Reader"),
    (150, "Page-turner"),
    (350, "Bookworm"),
    (700, "Night reader"),
    (1200, "Scholar"),
];
pub(super) struct Award {
    pub id: &'static str,
    pub name: &'static str,
    pub about: &'static str,
    tiers: &'static [i64],
    /// Named only once a tier of it is reached.
    pub hidden: bool,
}
const fn award(
    id: &'static str,
    name: &'static str,
    about: &'static str,
    tiers: &'static [i64],
    hidden: bool,
) -> Award {
    Award {
        id,
        name,
        about,
        tiers,
        hidden,
    }
}
/// Words are longer than characters and syllables, so fewer make a book.
const LETTERS: &[i64] = &[100_000, 1_000_000, 3_000_000, 10_000_000, 30_000_000];
const WORDS: &[i64] = &[50_000, 500_000, 1_500_000, 5_000_000, 15_000_000];
static AWARDS: [Award; 8] = [
    award("first", "First book", "Finish a book", &[1], false),
    award(
        "books",
        "Bookshelf",
        "Finish books",
        &[5, 10, 25, 50, 100],
        false,
    ),
    award("volume", "Long road", "Read", LETTERS, false),
    award(
        "hours",
        "Lamp oil",
        "Read and listen",
        &[10, 100, 300, 1000],
        false,
    ),
    award(
        "again",
        "Old friends",
        "Meet words in a book after they became mature in Anki",
        &[100, 500, 2000, 5000],
        false,
    ),
    award(
        "flow",
        "Undisturbed",
        "Read without a break, with pauses of at most 2 minutes",
        &[30, 60, 120],
        false,
    ),
    award(
        "authors",
        "Many voices",
        "Finish books by different authors",
        &[5, 10, 25, 50],
        false,
    ),
    award(
        "reread",
        "Second look",
        "Reread text at least 5% faster or with a tenth fewer lookups",
        &[1, 3, 10],
        true,
    ),
];
/// The emblem of a tier: `<id>-<tier>`, the name of its file in every style.
/// A tier this version does not know has none.
pub(super) fn emblem(x: &Ctx, id: &str, least: i64) -> Option<String> {
    let a = AWARDS.iter().find(|a| a.id == id)?;
    let i = tiers(a, x.l).iter().position(|t| *t == least)?;
    Some(format!("{id}-{}", i + 1))
}
pub(super) fn tiers(a: &Award, l: hanstat_reading_core::lang::Lang) -> &'static [i64] {
    if a.id == "volume" && l.is_latin() {
        WORDS
    } else {
        a.tiers
    }
}
pub(super) fn amount(x: &Ctx, id: &str, n: i64) -> String {
    let n = n.max(0);
    match id {
        "first" | "books" => plural(n as usize, "book"),
        "volume" => format!("{} {}", count(n as u64), x.l.spec().count_unit.plural()),
        "hours" => plural(n as usize, "hour"),
        "again" => plural(n as usize, "word"),
        "flow" => format!("{n} minutes"),
        "authors" => plural(n as usize, "author"),
        _ => plural(n as usize, "reread"),
    }
}
#[derive(Clone, Debug)]
pub(super) struct Kept {
    pub id: String,
    pub least: i64,
    pub day: i32,
    pub points: u32,
    pub book: String,
    text: String,
}
impl Kept {
    pub fn name(&self) -> &str {
        &self.text
    }
}
struct State {
    on: bool,
    since: i32,
    round: i64,
    points: bool,
}
fn state(c: &Connection, lang: &str) -> Result<State> {
    let all = records::all(c, lang, "awards")?;
    let v = all.get("on").map(|r| r.value.clone()).unwrap_or_default();
    Ok(State {
        on: v["on"] == true,
        since: num(&v, "since", 0),
        round: v["round"].as_i64().unwrap_or(0),
        points: all.get("points").is_none_or(|r| r.value["on"] != false),
    })
}
/// Every tier that was reached in this round, oldest first.
pub(super) fn kept(x: &Ctx) -> Result<Vec<Kept>> {
    let s = state(x.c, x.lang)?;
    if !s.on {
        return Ok(vec![]);
    }
    let mut out = records::all(x.c, x.lang, "award")?
        .into_iter()
        .filter_map(|(key, r)| {
            let (round, tier) = key.split_once('/')?;
            let (id, least) = tier.split_once('/')?;
            if round.parse::<i64>().ok()? != s.round {
                return None;
            }
            let least = least.parse().ok()?;
            Some(Kept {
                // A later version may know more achievements than this one.
                text: AWARDS.iter().find(|a| a.id == id).map_or_else(
                    || r.value["name"].as_str().unwrap_or("Achievement").to_owned(),
                    |a| {
                        if a.tiers.len() == 1 {
                            a.name.to_owned()
                        } else {
                            format!("{}, {}", a.name, amount(x, id, least))
                        }
                    },
                ),
                id: id.to_owned(),
                least,
                day: num(&r.value, "day", 0),
                points: r.value["points"].as_u64().unwrap_or(0) as u32,
                book: r.value["book"].as_str().unwrap_or_default().to_owned(),
            })
        })
        .collect::<Vec<_>>();
    out.sort_by(|a, b| (a.day, &a.id, a.least).cmp(&(b.day, &b.id, b.least)));
    Ok(out)
}
/// How far one achievement is, and when each amount was reached.
#[derive(Default)]
struct Path {
    now: i64,
    /// Rising amounts with their day and book.
    steps: Vec<(i64, i32, String)>,
}
impl Path {
    fn sum(all: impl IntoIterator<Item = (i32, i64, String)>, unit: i64) -> Self {
        let (mut n, mut steps) = (0, vec![]);
        for (day, k, book) in all {
            n += k;
            steps.push((n / unit, day, book))
        }
        Self {
            now: n / unit,
            steps,
        }
    }
    fn reached(&self, least: i64) -> Option<(i32, &str)> {
        let i = self.steps.partition_point(|s| s.0 < least);
        self.steps.get(i).map(|s| (s.1, s.2.as_str()))
    }
}
/// The first day each word was met again after the day it became mature.
fn again(x: &Ctx, f: &Facts, since: i32) -> Result<Map<i32, i64>> {
    let mut out = Map::new();
    if f.mature.is_empty() {
        return Ok(out);
    }
    let days =
        x.c.prepare(
            "SELECT e.seq,e.day FROM events e WHERE e.lang=? AND e.kind='encounter' AND e.day BETWEEN ? AND ? AND EXISTS(SELECT 1 FROM native n WHERE n.session=e.session)",
        )?
        .query_map(params![x.lang, since, x.today], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, i32>(1)?))
        })?
        .collect::<rusqlite::Result<std::collections::HashMap<_, _>>>()?;
    let zh_keys: Set<String> = if x.lang == "zh" {
        f.mature
            .values()
            .flatten()
            .map(|w| hanstat_reading_core::knowledge::fold(w, true))
            .collect()
    } else {
        Set::new()
    };
    let zh_forms = known::zh_posting_forms(x.c, x.lang, &zh_keys)?;
    let mut stmt = x.c.prepare("SELECT event FROM postings WHERE word=?")?;
    for (&from, words) in &f.mature {
        for w in words {
            let mut first: Option<i32> = None;
            let folded = (x.lang == "zh")
                .then(|| hanstat_reading_core::knowledge::fold(w, true));
            let mut all_forms: Set<&str> = f.k.forms(w).map(String::as_str).collect();
            all_forms.insert(w.as_str());
            if let Some(ref fk) = folded
                && let Some(extra) = zh_forms.get(fk)
            {
                all_forms.extend(extra.iter().map(String::as_str));
            }
            for form in all_forms {
                for seq in stmt.query_map([form], |r| r.get::<_, i64>(0))? {
                    if let Some(&d) = days.get(&seq?).filter(|d| **d > from) {
                        first = Some(first.map_or(d, |n| n.min(d)))
                    }
                }
            }
            if let Some(d) = first {
                *out.entry(d).or_default() += 1
            }
        }
    }
    Ok(out)
}
fn paths(
    x: &Ctx,
    s: &Shelf,
    f: &Facts,
    data: &Data,
    since: i32,
) -> Result<Map<&'static str, Path>> {
    let mut out = Map::new();
    let done = f
        .finished
        .range(since..)
        .flat_map(|(d, v)| v.iter().map(|i| (*d, 1, s.books[*i].info.id.clone())))
        .collect::<Vec<_>>();
    let mut names = Set::new();
    let authors = done
        .iter()
        .filter(|d| {
            let a = s.find(&d.2).map_or("", |i| s.books[i].info.author.trim());
            !a.is_empty() && names.insert(a.to_lowercase())
        })
        .cloned()
        .collect::<Vec<_>>();
    out.insert("first", Path::sum(done.first().cloned(), 1));
    out.insert("books", Path::sum(done, 1));
    out.insert("authors", Path::sum(authors, 1));
    let days = || f.days.range(since..=x.today);
    out.insert(
        "volume",
        Path::sum(
            days().map(|(d, r)| (*d, r.units + r.heard, String::new())),
            1,
        ),
    );
    out.insert(
        "hours",
        Path::sum(
            days().map(|(d, r)| (*d, r.ms + r.heard_ms, String::new())),
            3_600_000,
        ),
    );
    out.insert(
        "again",
        Path::sum(
            again(x, f, since)?
                .into_iter()
                .map(|(d, n)| (d, n, String::new())),
            1,
        ),
    );
    let mut flow = Path::default();
    for (day, ms, id) in bests::flow(data).into_iter().filter(|v| v.0 >= since) {
        if ms / 60_000 > flow.now {
            flow.now = ms / 60_000;
            let book = data
                .sessions
                .iter()
                .find(|s| s.id == id)
                .map_or(String::new(), |s| s.book.clone());
            flow.steps.push((flow.now, day, book))
        }
    }
    out.insert("flow", flow);
    let mut better = reading::better(x, s, data, &f.k)?;
    better.retain(|b| b.0 >= since);
    better.sort();
    out.insert(
        "reread",
        Path::sum(better.into_iter().map(|(d, b)| (d, 1, b)), 1),
    );
    Ok(out)
}
/// Keeps every tier that was reached and is not kept yet, and returns those.
fn settle(
    x: &Ctx,
    st: &State,
    paths: &Map<&'static str, Path>,
    clock: &Value,
) -> Result<Vec<Kept>> {
    let have = kept(x)?
        .into_iter()
        .map(|k| (k.id, k.least))
        .collect::<Set<_>>();
    let mut fresh = vec![];
    for a in &AWARDS {
        let Some(p) = paths.get(a.id) else { continue };
        for (i, &least) in tiers(a, x.l).iter().enumerate() {
            let Some((day, book)) = p
                .reached(least)
                .filter(|_| !have.contains(&(a.id.to_owned(), least)))
            else {
                continue;
            };
            let key = format!("{}/{}/{least}", st.round, a.id);
            let mut v = json!({"v":VERSION,"day":day,"points":POINTS[i.min(4)],"name":a.name});
            if !book.is_empty() {
                v["book"] = json!(book)
            }
            records::put(x.c, x.lang, clock, x.today, "award", &key, v)?;
            fresh.push((a.id, least))
        }
    }
    if fresh.is_empty() {
        return Ok(vec![]);
    }
    Ok(kept(x)?
        .into_iter()
        .filter(|k| fresh.contains(&(k.id.as_str(), k.least)))
        .collect())
}
/// The check that follows a session, and a quiet one at other times.
pub(in super::super::super) fn check(
    c: &Connection,
    v: &Value,
    shelf: Option<&Shelf>,
) -> Result<Value> {
    let lang = required(v, "lang")?;
    let l = hanstat_reading_core::lang::Lang::from_code(lang).ok_or("Unknown language")?;
    let today = num(v, "today", -1);
    if !(0..=2932896).contains(&today) {
        return Err("Invalid date".into());
    }
    let st = state(c, lang)?;
    if !st.on {
        return Ok(json!({"on":false}));
    }
    // Only the hidden reread achievement needs word profiles, and only if
    // detailed `span` events actually exist for this language.
    let has_spans: i64 = c
        .query_row(
            "SELECT coalesce(sum(n),0) FROM daily WHERE lang=? AND kind='span'",
            [lang],
            |r| r.get(0),
        )
        .unwrap_or(0);
    let catalog = (shelf.is_none() && has_spans == 0)
        .then(|| Shelf::from_catalog(&v["catalog"]))
        .flatten();
    let Some(s) = shelf.or(catalog.as_ref()) else {
        return Ok(json!({"on":true,"need":"shelf"}));
    };
    let x = Ctx {
        c,
        lang,
        l,
        v,
        today,
        end: today,
    };
    let f = Facts::load(&x, s)?;
    let data = reading::load(&x, Some(s))?;
    let fresh = settle(&x, &st, &paths(&x, s, &f, &data, st.since)?, &v["clock"])?;
    let mut out = json!({"on":true,"kept":fresh.len()});
    let told = fresh
        .iter()
        .filter(|k| k.day >= today - 1)
        .collect::<Vec<_>>();
    if v["announce"] == true && !told.is_empty() {
        out["say"] = json!(match told.as_slice() {
            [one] => format!("Achievement · {}", one.name()),
            [a, rest @ ..] => format!(
                "{} achievements · {} and {} more",
                told.len(),
                a.name(),
                rest.len()
            ),
            [] => unreachable!(),
        })
    }
    Ok(out)
}
pub(super) fn command(x: &Ctx, cmd: &Value) -> Result<Option<Value>> {
    if cmd["do"] != "awards" {
        return Ok(None);
    }
    let st = state(x.c, x.lang)?;
    let put =
        |id: &str, v: Value| records::put(x.c, x.lang, &cmd["clock"], x.today, "awards", id, v);
    match field(cmd, "to", "") {
        "all" | "today" if !st.on => {
            let since = if cmd["to"] == "all" { 0 } else { x.today };
            put("on", json!({"on":true,"since":since,"round":st.round+1}))?
        }
        "all" | "today" => {}
        // The records stay readable for a device that has not heard of it, and count nowhere.
        "reset" => put("on", json!({"on":false,"since":0,"round":st.round}))?,
        "points" => put("points", json!({"on":!st.points}))?,
        _ => return Err("Unknown achievement action".into()),
    }
    Ok(Some(json!({"confirm":null})))
}
pub(super) fn rank(points: u32) -> (usize, &'static str) {
    let i = RANKS.iter().rposition(|r| points >= r.0).unwrap_or(0);
    (i, RANKS[i].1)
}
pub(super) fn show(x: &Ctx, s: &Shelf, f: &Facts, rows: &mut Vec<Value>) -> Result<Value> {
    let st = state(x.c, x.lang)?;
    let turn = |label: &str, to: &str| send(label, json!({"do":"awards","to":to}));
    if !st.on {
        rows.push(head("Achievements are off"));
        rows.push(line("They mark long-term steps, such as a first finished book or 100 hours, in tiers with optional points. Goals work the same with or without them."));
        rows.push(line("Earlier history counts where it has a date. It is added quietly, without a celebration for each."));
        rows.push(buttons(vec![
            turn("Count earlier reading", "all"),
            turn("Start from today", "today"),
        ]));
        return Ok(boards::awards_off());
    }
    let whole = Ctx { end: x.today, ..*x };
    let data = reading::load(&whole, Some(s))?;
    let paths = paths(&whole, s, f, &data, st.since)?;
    // The page can be opened before the next check. Asking with a clock settles it.
    if x.v["clock"].is_object() {
        settle(&whole, &st, &paths, &x.v["clock"])?;
    }
    let have = kept(x)?;
    let all = AWARDS.iter().map(|a| tiers(a, x.l).len()).sum::<usize>();
    let mut t = format!("{} of {all} tiers", have.len());
    if st.points {
        let n = have.iter().map(|k| k.points).sum::<u32>();
        let (i, name) = rank(n);
        t += &format!(" · {} · {name}", plural(n as usize, "point"));
        if let Some(next) = RANKS.get(i + 1) {
            t += &format!("\n{} at {} points", next.1, next.0)
        }
    }
    rows.push(head(t));
    if st.since > 0 {
        rows.push(line(format!("Counted from {}.", date(st.since))))
    }
    rows.push(choices(
        x.v,
        "award_list",
        &["All", "Earned", "Upcoming", "Hidden"],
    ));
    let list = x.text("award_list", "All");
    let mut n = 0;
    for a in &AWARDS {
        let mine = have.iter().filter(|k| k.id == a.id).collect::<Vec<_>>();
        let steps = tiers(a, x.l);
        let next = steps.iter().find(|t| !mine.iter().any(|k| k.least == **t));
        let secret = a.hidden && mine.is_empty();
        let fits = match list {
            "Earned" => !mine.is_empty(),
            "Upcoming" => next.is_some() && !secret,
            "Hidden" => secret,
            _ => true,
        };
        if !fits {
            continue;
        }
        n += 1;
        if secret {
            rows.push(line(
                "Hidden achievement\nIt shows itself when you earn it.",
            ));
            continue;
        }
        let now = paths.get(a.id).map_or(0, |p| p.now);
        let mut t = format!("{}\n{}", a.name, a.about);
        for k in &mine {
            t += &format!("\n✓ {} · {}", amount(x, a.id, k.least), date(k.day));
            if st.points {
                t += &format!(" · {}", plural(k.points as usize, "point"))
            }
        }
        if let Some(&least) = next {
            t += &format!(
                "\n○ {} · {} so far",
                amount(x, a.id, least),
                amount(x, a.id, now)
            )
        }
        // The newest evidence behind it.
        let last = mine.iter().max_by_key(|k| (k.day, k.least));
        let mut row = match last.filter(|k| s.find(&k.book).is_some()) {
            Some(k) => book(&k.book, t, vec![]),
            None => line(t),
        };
        if let Some(k) = last {
            row["patch"] = open_day(k.day)
        }
        rows.push(row);
        if let Some(&least) = next {
            let part = now.clamp(0, least);
            rows.push(json!({"bar":[part],"max":least.max(1),"label":format!("{}% of the way to {}",100*part/least.max(1),amount(x,a.id,least))}))
        }
    }
    if n == 0 {
        rows.push(line("None here."))
    }
    // Tiers this version does not know, from a newer one.
    let newer = have
        .iter()
        .filter(|k| !AWARDS.iter().any(|a| a.id == k.id))
        .count();
    if newer > 0 {
        rows.push(line(format!(
            "{} from a newer version of 夜读.",
            plural(newer, "tier")
        )))
    }
    rows.push(head("Options"));
    if x.v["confirm"] == "awards" {
        rows.push(json!({"label":"Turn achievements off and forget every tier, on all your devices? Your history and your goals stay.",
            "buttons":[turn("Turn off and reset", "reset"),button("Keep them",json!({"confirm":null}),false)]}))
    } else {
        rows.push(buttons(vec![
            turn(
                if st.points {
                    "Hide points and ranks"
                } else {
                    "Show points and ranks"
                },
                "points",
            ),
            button("Turn off and reset", json!({"confirm":"awards"}), false),
        ]))
    }
    Ok(boards::achievements(
        x,
        boards::Shown {
            have: &have,
            now: AWARDS
                .iter()
                .map(|a| (a, paths.get(a.id).map_or(0, |p| p.now)))
                .collect(),
            points: st.points,
            since: st.since,
        },
    ))
}

//! What became of the words you mined.
//!
//! **Cohort.** Words that were not known when you first looked them up, saved
//! them or sent them to Anki. A word joins on that day, once. Words mined before
//! the vocabulary was recorded are counted apart: whether they were known is
//! not recorded.
//!
//! **Follow-up.** A stage counts when it was reached within the chosen days
//! after joining. Words that have not had those days yet are shown apart, so a
//! recent week never looks worse than an old one.
//!
//! **Links.** Events join by the word, whatever its spelling. A card is linked
//! when 夜读 made it. A card found only in Anki counts as a card, and is named as
//! one 夜读 did not make. Books and dictionaries are named only where an event
//! recorded them.
use super::{known::Known, shelf::Shelf, ui::*, *};
use hanstat_reading_core::lang::Lang;
use hanstat_stats::stats::format_int_commas as count;
use std::collections::{HashMap, HashSet};

type Moment = (i32, i64);
#[derive(Default)]
pub(super) struct Word {
    pub key: String,
    pub shown: String,
    pub start: Moment,
    /// By [`STAGES`].
    pub at: [Option<Moment>; 7],
    pub book: String,
    pub dict: String,
    /// The card is in Anki, but 夜读 did not record making it.
    pub outside: bool,
    /// The card came before any lookup or save.
    pub direct: bool,
}
const STAGES: [&str; 7] = [
    "Met in a book",
    "Looked up",
    "Saved",
    "Card",
    "Reviewed",
    "Mature",
    "Met after maturity",
];
const CARD: usize = 3;
#[derive(Default)]
pub(super) struct Cohort {
    pub words: Vec<Word>,
    /// Mined while already known.
    pub known: usize,
    /// Mined before the vocabulary was recorded.
    pub early: usize,
    /// Notes made in the period, and the words they are for.
    pub cards: usize,
    pub for_words: usize,
    /// Cards refused in the period because one exists, and for another reason.
    pub exists: usize,
    pub failed: usize,
}
struct Mined {
    at: Moment,
    stage: usize,
    word: String,
    book: String,
    dict: String,
}
pub(super) fn cohort(x: &Ctx) -> Result<Cohort> {
    let mut out = Cohort::default();
    let (from, to) = x.span();
    let k = Known::load(x.c, x.lang, x.today)?;
    let aliases = x.aliases()?;
    let mut events = Map::<String, Vec<Mined>>::new();
    let mut notes = HashSet::new();
    let mut words = HashSet::new();
    // Query per kind via `by_lang_kind_day_at` without SQL ORDER BY so SQLite
    // never temp-sorts JSON payloads; sort compact per-word events in Rust.
    let mut stmt = x.c.prepare(
        "SELECT seq,day,at_ms,word,book,CASE WHEN kind IN ('card','attempt') THEN payload ELSE '' END \
         FROM events WHERE lang=?1 AND kind=?2 AND day<=?3",
    )?;
    let mut keyed: Vec<(i64, i64, String, Mined)> = vec![];
    for kind in ["lookup", "save", "card", "attempt"] {
        let mut rows = stmt.query(params![x.lang, kind, x.today])?;
        while let Some(r) = rows.next()? {
            let seq: i64 = r.get(0)?;
            let (day, at): Moment = (r.get(1)?, r.get(2)?);
            let word: String = r.get(3)?;
            let book: String = r.get(4)?;
            let key = known::key(x.l, &word);
            let inside = (from..=to).contains(&day);
            let extra = if matches!(kind, "card" | "attempt") {
                serde_json::from_str::<events::Fact>(r.get_ref(5)?.as_str()?)?.extra
            } else {
                Default::default()
            };
            if kind == "attempt" {
                if inside {
                    *(if extra.reason == "exists" {
                        &mut out.exists
                    } else {
                        &mut out.failed
                    }) += 1
                }
                continue;
            }
            if kind == "card" && inside {
                out.cards += usize::from(extra.note == 0 || notes.insert(extra.note));
                words.insert(key.clone());
            }
            keyed.push((
                at,
                seq,
                key,
                Mined {
                    at: (day, at),
                    stage: match kind {
                        "lookup" => 1,
                        "save" => 2,
                        _ => CARD,
                    },
                    word,
                    book: aliases.get(&book).cloned().unwrap_or(book),
                    dict: extra.dict,
                },
            ));
        }
    }
    keyed.sort_by_key(|x| (x.0, x.1));
    for (_, _, key, m) in keyed {
        events.entry(key).or_default().push(m);
    }
    out.for_words = words.len();
    // Notes and reviews by word, from every active source.
    let mut anki = HashMap::<&str, Moment>::new();
    let mut reviewed = HashMap::<&str, Vec<Moment>>::new();
    let active = reviews::active(x.c, x.lang)?;
    for a in active.values() {
        let mut cards = HashMap::<i64, Vec<&str>>::new();
        for c in &a.batch.cards {
            for w in c.words.keys().filter(|w| events.contains_key(*w)) {
                cards.entry(c.id).or_default().push(w);
                // A note's number is the moment it was made.
                let made = c.note.max(0);
                let e = anki.entry(w).or_insert((i32::MAX, i64::MAX));
                if made < e.1 {
                    *e = ((made / 86_400_000) as i32, made)
                }
            }
        }
        for r in a.batch.reviews.iter().filter(|r| r.rating > 0) {
            for w in cards.get(&r.card).into_iter().flatten() {
                reviewed.entry(w).or_default().push((r.day, r.id))
            }
        }
    }
    for v in reviewed.values_mut() {
        v.sort_by_key(|r| r.1)
    }
    // Common words were met hundreds of thousands of times, so each time is not looked up alone.
    let whens = x
        .c
        .prepare("SELECT e.seq,e.day,e.at_ms FROM events e WHERE e.lang=? AND e.kind='encounter' AND e.day<=? AND EXISTS(SELECT 1 FROM native n WHERE n.session=e.session)")?
        .query_map(params![x.lang, x.today], |r| {
            Ok((r.get::<_, i64>(0)?, (r.get(1)?, r.get(2)?)))
        })?
        .collect::<rusqlite::Result<HashMap<i64, Moment>>>()?;
    let wanted_keys: Set<String> = events.keys().cloned().collect();
    let zh_forms = known::zh_posting_forms(x.c, x.lang, &wanted_keys)?;
    let mut met = x.c.prepare("SELECT event FROM postings WHERE word=?")?;
    for (key, v) in &events {
        let start = v[0].at;
        if !(from..=to).contains(&start.0) {
            continue;
        }
        if k.first.is_none_or(|f| start.1 < f.1) {
            out.early += 1;
            continue;
        }
        if k.at(key, start.1).is_some() {
            out.known += 1;
            continue;
        }
        let mut w = Word {
            key: key.clone(),
            shown: v[0].word.clone(),
            start,
            ..Default::default()
        };
        for e in v {
            w.at[e.stage].get_or_insert(e.at);
            if w.book.is_empty() {
                w.book.clone_from(&e.book)
            }
            if w.dict.is_empty() {
                w.dict.clone_from(&e.dict)
            }
        }
        w.direct = v[0].stage == CARD;
        let note = anki.get(key.as_str()).copied().filter(|n| n.1 < i64::MAX);
        if w.at[CARD].is_none()
            && let Some(n) = note
        {
            w.outside = true;
            // An old note did not come from this lookup, but it is a card.
            w.at[CARD] = Some(n.max(start))
        }
        if let Some(card) = w.at[CARD] {
            w.at[4] = reviewed
                .get(key.as_str())
                .and_then(|r| r.iter().find(|r| r.1 >= card.1))
                .copied();
            w.at[5] = k.matures(key, card.1);
        }
        let mut forms = k.forms(key).cloned().collect::<Set<_>>();
        forms.insert(key.clone());
        forms.extend(v.iter().map(|e| e.word.clone()));
        if let Some(extra) = zh_forms.get(key) {
            forms.extend(extra.iter().cloned());
        }
        for f in forms {
            for r in met.query_map([f], |r| r.get::<_, i64>(0))? {
                let Some(&r) = whens.get(&r?) else { continue };
                if w.at[0].is_none_or(|m| r.1 < m.1) {
                    w.at[0] = Some(r)
                }
                if w.at[5].is_some_and(|m| r.1 > m.1) && w.at[6].is_none_or(|m| r.1 < m.1) {
                    w.at[6] = Some(r)
                }
            }
        }
        out.words.push(w)
    }
    Ok(out)
}
impl Word {
    /// Reached in time. Meeting it can come first, the other stages follow.
    fn reached(&self, stage: usize, follow: i32) -> bool {
        self.at[stage].is_some_and(|a| follow == 0 || a.0 - self.start.0 <= follow)
    }
    /// It has had all the days it is judged by.
    fn followed(&self, follow: i32, today: i32) -> bool {
        follow == 0 || today - self.start.0 >= follow
    }
    fn days(&self, a: usize, b: usize) -> Option<f64> {
        let (a, b) = (if a == 0 { self.start } else { self.at[a]? }, self.at[b]?);
        (b.1 >= a.1).then(|| f64::from(b.0 - a.0))
    }
}
/// Middle values, so one word that took a year does not decide it.
fn middle(all: &[&Word], a: usize, b: usize, follow: i32) -> Option<(f64, usize)> {
    let mut v = all
        .iter()
        .filter(|w| !w.outside && w.reached(b, follow))
        .filter_map(|w| w.days(a, b))
        .collect::<Vec<_>>();
    let n = v.len();
    // One or two words are an anecdote.
    median(&mut v).filter(|_| n >= 3).map(|m| (m, n))
}
fn length(d: f64) -> String {
    if d < 0.5 {
        "same day".into()
    } else {
        format!("{d:.0} day{}", if d.round() == 1. { "" } else { "s" })
    }
}
fn month(day: i32) -> String {
    date(day)[..7].to_owned()
}
const GROUPS: [&str; 5] = ["All together", "Book", "Month", "Dictionary", "Language"];
const NONE: &str = "Not recorded";
fn group(w: &Word, by: &str) -> String {
    let s = match by {
        "Book" => w.book.clone(),
        "Month" => month(w.start.0),
        "Dictionary" => w.dict.clone(),
        _ => String::new(),
    };
    if s.is_empty() { NONE.into() } else { s }
}
pub(super) fn show(x: &Ctx, s: &Shelf, rows: &mut Vec<Value>) -> Result<Value> {
    let data = cohort(x)?;
    // Unless you choose, the longest time that any of these words has had.
    let usual = [90, 30]
        .into_iter()
        .find(|n| data.words.iter().any(|w| w.followed(*n, x.today)))
        .unwrap_or(0);
    let follow = x.num("follow", usual).clamp(0, 3650);
    let title = |id: &str| match s.find(id) {
        Some(i) => s.books[i].info.title.clone(),
        None if id == NONE => "No book recorded".into(),
        None => "Removed book".into(),
    };
    let by = x.text("mined_by", GROUPS[0]);
    let only = x.text("mined_in", "");
    let mut words = data.words.iter().collect::<Vec<_>>();
    if !only.is_empty() {
        words.retain(|w| group(w, by) == only)
    }
    let (done, waiting): (Vec<&Word>, Vec<&Word>) =
        words.iter().partition(|w| w.followed(follow, x.today));
    let name = |g: &str| match by {
        "Book" => title(g),
        "Dictionary" if g == NONE => "No dictionary recorded".into(),
        _ => g.to_owned(),
    };
    if let Some(stage) = x.text("open", "").strip_prefix("stage:") {
        return list(x, &done, &waiting, stage, follow, rows);
    }
    let offer = goal::offer(
        "Set a card goal",
        json!({"metric":"Cards","scope":"language","books":[],"label":"","rule":"","by":date(x.today+30)}),
        100,
        "Mining",
    );
    let first =
        x.c.query_row("SELECT min(day) FROM events WHERE lang=?", [x.lang], |r| {
            r.get::<_, Option<i32>>(0)
        })?
        .unwrap_or(x.today);
    let of = |stage: &str| done.iter().filter(|w| fits(w, stage, follow)).count();
    let scope = (!only.is_empty()).then(|| name(only));
    let board = anki::mining(
        x,
        anki::Funnel {
            first,
            follow,
            waiting: waiting.len(),
            done: done.len(),
            at: std::array::from_fn(|i| done.iter().filter(|w| w.reached(i, follow)).count()),
            outside: done
                .iter()
                .filter(|w| w.outside && w.reached(CARD, follow))
                .count(),
            direct: of("direct"),
            only: of("only"),
            unsent: of("saved"),
            filtered: by != GROUPS[0] || !only.is_empty() || follow != usual,
            scope: scope.as_deref(),
            goal: offer.clone(),
        },
    );
    rows.push(periods(x, first, &[30, 90, 365, 36600]));
    let limits = [
        (30, "30 days"),
        (90, "90 days"),
        (180, "180 days"),
        (0, "No limit"),
    ]
    .map(|(n, l)| button(l, json!({"follow":n,"page":0}), n == follow));
    rows.push(json!({"label":"Time given to each word","buttons":limits}));
    if !only.is_empty() {
        rows.push(json!({"label":format!("Only {}",name(only)),"buttons":[button("Show all",json!({"mined_in":"","page":0}),false)]}))
    }
    rows.push(head(format!("{} you mined", plural(words.len(), "word"))));
    rows.push(line(format!(
        "Not known when you first looked them up, saved them or made a card, {} to {}. {}",
        date(x.span().0.max(first)),
        date(x.end),
        if follow == 0 {
            "Everything since then counts.".to_owned()
        } else if waiting.is_empty() {
            format!("All have had {follow} days.")
        } else {
            format!(
                "{} had {follow} days so far. {} still waiting and not counted below.",
                count(done.len() as u64),
                if waiting.len() == 1 {
                    "1 is".into()
                } else {
                    format!("{} are", count(waiting.len() as u64))
                }
            )
        }
    )));
    if by == GROUPS[0] || !only.is_empty() {
        funnel(&done, follow, rows)
    }
    rows.push(line("Break down by"));
    rows.push(json!({"buttons":GROUPS.map(|g|button(g,json!({"mined_by":g,"mined_in":"","page":0}),g==by))}));
    if by == "Language" {
        let mut others = vec![];
        for l in Lang::ALL.into_iter().filter(|l| *l != x.l) {
            let there = Ctx {
                c: x.c,
                lang: l.tag(),
                l,
                v: x.v,
                today: x.today,
                end: x.end,
            };
            others.push((l, cohort(&there)?))
        }
        let lines = std::iter::once((x.l, &data))
            .chain(others.iter().map(|o| (o.0, &o.1)))
            .filter(|o| !o.1.words.is_empty())
            .map(|(l, c)| {
                let done = c
                    .words
                    .iter()
                    .filter(|w| w.followed(follow, x.today))
                    .collect();
                (l.name().to_owned(), done, Value::Null)
            })
            .collect();
        rows.push(table("Language", lines, follow));
    } else if by != GROUPS[0] && only.is_empty() {
        let mut groups = Map::<String, Vec<&Word>>::new();
        for w in &done {
            groups.entry(group(w, by)).or_default().push(w)
        }
        let mut v = groups.into_iter().collect::<Vec<_>>();
        if by == "Month" {
            v.reverse()
        } else {
            v.sort_by_key(|g| std::cmp::Reverse(g.1.len()))
        }
        let more = v.len().saturating_sub(40);
        let lines = v
            .into_iter()
            .take(40)
            .map(|(g, w)| (name(&g), w, json!({"mined_in":g,"page":0})))
            .collect();
        rows.push(table(by, lines, follow));
        if more > 0 {
            rows.push(line(format!(
                "{} with fewer words not shown",
                plural(more, "line")
            )))
        }
        if by == "Dictionary" {
            rows.push(line("The dictionary is recorded when a card is made. Cards from before this version have none."))
        }
    }
    rows.push(line(format!(
        "Cards made in this period · {} for {}{}{}",
        plural(data.cards, "card"),
        plural(data.for_words, "word"),
        if data.exists > 0 {
            format!(
                " · {} not made because the note exists",
                count(data.exists as u64)
            )
        } else {
            String::new()
        },
        if data.failed > 0 {
            format!(" · {} refused or failed", count(data.failed as u64))
        } else {
            String::new()
        },
    )));
    let mut left = vec![];
    if data.known > 0 {
        left.push(format!("{} already known", count(data.known as u64)))
    }
    if data.early > 0 {
        left.push(format!(
            "{} from before the vocabulary was recorded",
            count(data.early as u64)
        ))
    }
    if !left.is_empty() {
        rows.push(line(format!("Left out · {}", left.join(", "))))
    }
    if reviews::active(x.c, x.lang)?.is_empty() {
        rows.push(json!({"label":"Reviews are not imported, so the stages after the card come only from vocabulary snapshots.",
            "buttons":[button("Import reviews",json!({"tab":"Import","page":0}),false)]}))
    }
    rows.push(line(
        "A word is mature once Anki leaves 21 days or more between its reviews.",
    ));
    rows.push(buttons(vec![offer]));
    Ok(board)
}
/// Whether a word belongs to one of the lists the page can open.
fn fits(w: &Word, stage: &str, follow: i32) -> bool {
    let card = w.reached(CARD, follow);
    match stage {
        "direct" => w.direct && card,
        "unsaved" => {
            !w.direct
                && !w.outside
                && card
                && w.at[2].is_none_or(|s| w.at[CARD].is_some_and(|c| s.1 > c.1))
        }
        "saved" => w.reached(2, follow) && !card,
        "only" => w.reached(1, follow) && !w.reached(2, follow) && !card,
        "waiting" => true,
        n => match n.parse::<usize>() {
            Ok(i) if i < STAGES.len() => w.reached(i, follow),
            _ => !card,
        },
    }
}
fn funnel(all: &[&Word], follow: i32, rows: &mut Vec<Value>) {
    if all.is_empty() {
        return;
    }
    for (i, stage) in STAGES.iter().enumerate() {
        let n = all.iter().filter(|w| w.reached(i, follow)).count();
        let mut label = format!(
            "{stage} · {} · {:.0}%",
            count(n as u64),
            100. * n as f64 / all.len() as f64
        );
        let outside = all
            .iter()
            .filter(|w| w.outside && w.reached(i, follow))
            .count();
        if i == CARD && outside > 0 {
            label += &format!(" · {} not made by 夜读", count(outside as u64))
        }
        let patch = json!({"open":format!("stage:{i}"),"page":0});
        rows.push(
            json!({"bar":[n],"max":all.len(),"label":label,"picks":[patch],
            "buttons":if n>0{json!([{"label":"Show words","patch":patch}])}else{json!([])}}),
        )
    }
    rows.push(line(
        "A word can skip a stage, so a later stage can hold words that missed an earlier one.",
    ));
    let direct = all
        .iter()
        .filter(|w| w.direct && w.reached(CARD, follow))
        .count();
    let unsaved = all
        .iter()
        .filter(|w| !w.direct && !w.outside && w.reached(CARD, follow))
        .filter(|w| w.at[2].is_none_or(|s| w.at[CARD].is_some_and(|c| s.1 > c.1)))
        .count();
    let pick = |label: String, to: &str| json!({"label":label,"patch":{"open":format!("stage:{to}"),"page":0}});
    let mut b = vec![];
    if direct > 0 {
        b.push(pick(
            format!("Straight to a card {}", count(direct as u64)),
            "direct",
        ))
    }
    if unsaved > 0 {
        b.push(pick(
            format!(
                "Looked up, then a card without saving {}",
                count(unsaved as u64)
            ),
            "unsaved",
        ))
    }
    let lost = all.iter().filter(|w| !w.reached(CARD, follow)).count();
    if lost > 0 {
        b.push(pick(format!("No card yet {}", count(lost as u64)), "none"))
    }
    if !b.is_empty() {
        rows.push(buttons(b))
    }
    let times = [
        (0, CARD, "First contact to card"),
        (CARD, 4, "Card to first review"),
        (CARD, 5, "Card to mature"),
        (5, 6, "Mature to met again"),
    ]
    .into_iter()
    .filter_map(|(a, b, name)| {
        middle(all, a, b, follow)
            .map(|(d, n)| format!("{name} · {} ({})", length(d), plural(n, "word")))
    })
    .collect::<Vec<_>>();
    rows.push(line(if times.is_empty() {
        "Usual times appear once three words have reached a stage.".to_owned()
    } else {
        format!("Usual time, half are faster\n{}", times.join("\n"))
    }))
}
fn table(by: &str, lines: Vec<(String, Vec<&Word>, Value)>, follow: i32) -> Value {
    let columns = [
        by,
        "Words",
        "Saved",
        "Card",
        "Reviewed",
        "Mature",
        "Met again",
        "To card",
        "To mature",
    ]
    .map(|c| json!({ "label": c }));
    json!({"table":{"columns":columns,"rows":lines.into_iter().map(|(name,w,patch)|{
        let share = |i: usize| {
            if w.is_empty() { return "—".to_owned() }
            let n = w.iter().filter(|w| w.reached(i, follow)).count();
            format!("{} · {:.0}%", count(n as u64), 100. * n as f64 / w.len() as f64)
        };
        let time = |a, b| middle(&w, a, b, follow).map_or("—".into(), |m| length(m.0));
        let mut r = json!({"cells":[name,count(w.len() as u64),share(2),share(CARD),share(4),share(5),share(6),time(0,CARD),time(CARD,5)]});
        if patch.is_object() { r["patch"] = patch }
        r
    }).collect::<Vec<_>>()}})
}
/// The words of one stage, with what was recorded for each.
fn list(
    x: &Ctx,
    done: &[&Word],
    waiting: &[&Word],
    stage: &str,
    follow: i32,
    rows: &mut Vec<Value>,
) -> Result<Value> {
    let number = stage.parse::<usize>().ok().filter(|i| *i < STAGES.len());
    let from = if stage == "waiting" { waiting } else { done };
    let mut v = from
        .iter()
        .filter(|w| fits(w, stage, follow))
        .collect::<Vec<_>>();
    v.sort_by_key(|w| std::cmp::Reverse(w.start.1));
    let title = match (stage, number) {
        (_, Some(i)) => STAGES[i],
        ("direct", _) => "Straight to a card",
        ("unsaved", _) => "Looked up, then a card without saving",
        ("saved", _) => "Saved without a card",
        ("only", _) => "Looked up only",
        ("waiting", _) => "Still waiting",
        _ => "No card yet",
    };
    let denom = if stage == "waiting" {
        done.len() + waiting.len()
    } else {
        from.len()
    };
    let board = anki::stage(title, v.len(), denom);
    rows.push(head(title));
    rows.push(line(format!(
        "{}{}. Open one to see every step.",
        plural(v.len(), "word"),
        if waiting.is_empty() || stage == "waiting" {
            String::new()
        } else {
            format!(
                ", without the {} still waiting",
                count(waiting.len() as u64)
            )
        }
    )));
    if !v.is_empty() {
        rows.push(buttons(vec![
            json!({"label":"Export words","action":"export","name":"mined-words.txt",
            "text":v.iter().map(|w|w.shown.as_str()).collect::<Vec<_>>().join("\n")}),
        ]));
    }
    let items = v
        .into_iter()
        .map(|w| {
            let steps = STAGES
                .iter()
                .enumerate()
                .filter_map(|(i, s)| {
                    let at = w.at[i]?;
                    Some(if i == CARD && w.outside {
                        "card in Anki, not made by 夜读".to_owned()
                    } else {
                        format!("{} {}", s.to_lowercase(), date(at.0))
                    })
                })
                .collect::<Vec<_>>();
            item(format!("{} · {}", w.shown, steps.join(" · ")), &w.key)
        })
        .collect();
    paginate(rows, x.v, items);
    Ok(board)
}
/// Notes created by day. A note counts once, however often its card was sent.
pub(in super::super) fn created(c: &Connection, lang: &str, today: i32) -> Result<Map<i32, i64>> {
    let mut stmt = c.prepare(
        "SELECT day,json_extract(payload,'$.extra.note'),seq FROM events WHERE lang=? AND kind='card' AND day<=? ORDER BY at_ms",
    )?;
    let mut seen = Set::new();
    let mut out = Map::new();
    let mut rows = stmt.query(params![lang, today])?;
    while let Some(r) = rows.next()? {
        // Events without a note number can only be told apart as events.
        let id = r.get::<_, Option<i64>>(1)?.unwrap_or(-r.get::<_, i64>(2)?);
        if seen.insert(id) {
            *out.entry(r.get(0)?).or_default() += 1
        }
    }
    Ok(out)
}
#[cfg(test)]
mod tests;

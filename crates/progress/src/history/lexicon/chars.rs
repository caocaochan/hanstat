//! Characters behind the known words.
//!
//! Nobody records what a character means to them, so a page about characters
//! has to say what each one rests on. A character is **studied alone** when it
//! is itself an entry: mature or young in Anki, or marked by you. It is
//! **inferred** when two known words that do not contain each other use it.
//! 学生 and 学生会 are one support, 学生 and 大学 are two. One such word is
//! **weak** support. **Met** means only that you came across it, in a recorded
//! encounter, a lookup, a card still being learned or a finished book.
//!
//! Chinese characters are counted under their simplified form. The forms you
//! saw are kept and shown.
use super::{
    board::fact,
    known::{BASES, Basis, Known},
    shelf::{Shelf, Used},
    ui::*,
    *,
};
use hanstat_reading_core::knowledge::fold_char;
use hanstat_reading_core::lang::Lang;
use hanstat_stats::stats::format_int_commas as count;

pub(in super::super) fn applies(l: Lang) -> bool {
    l.is_zh() || l == Lang::Ja
}
const RULES: [(&str, &str); 3] = [
    ("two", "In two or more known words, or studied alone"),
    ("one", "In any known word"),
    ("alone", "Studied alone"),
];
/// Every rule and basis, as a goal stores them.
pub(in super::super) fn rules() -> Vec<(String, String)> {
    let bases = [1, 0, 2].map(|i| BASES[i]);
    RULES
        .iter()
        .flat_map(|r| bases.map(|b| (format!("{}/{}", r.0, b.0), format!("{}, {}", r.1, b.1))))
        .collect()
}
/// What counts, as `two/all`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in super::super) struct Rule {
    least: usize,
    basis: Basis,
}
impl Rule {
    pub fn parse(s: &str) -> Option<Self> {
        let (least, basis) = s.split_once('/')?;
        Some(Self {
            least: RULES.iter().position(|r| r.0 == least)?,
            basis: Basis::parse(basis)?,
        })
    }
    /// In two or more words or alone, from every source.
    pub fn usual(self) -> bool {
        self.least == 0 && self.basis == Basis::All
    }
    fn meets(self, state: State) -> bool {
        match self.least {
            0 => state <= State::Inferred,
            1 => state <= State::Weak,
            _ => state == State::Alone,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum State {
    Alone,
    Inferred,
    Weak,
    Met,
    New,
}
const STATES: [(&str, &str); 5] = [
    ("Studied alone", "studied alone"),
    ("Inferred", "inferred from two or more words"),
    ("One word only", "in one known word"),
    ("Met", "met, in no known word"),
    ("Not met", "not met yet"),
];
/// The known words behind one character, shortest first.
#[derive(Default)]
struct Support<'a> {
    words: Set<(usize, &'a str)>,
    /// Standalone single-character entries keyed by raw spelling so folded
    /// variants (`发` / `髮`) do not overwrite or clear each other.
    itself_map: Map<&'a str, usize>,
}
impl<'a> Support<'a> {
    fn itself(&self) -> Option<usize> {
        self.itself_map.values().copied().min()
    }
    /// Words that do not contain an earlier one (folded for zh so Trad+Simp
    /// duplicates don't double-count). Stops at `enough`.
    fn independent(&self, enough: usize, zh: bool) -> Vec<&'a str> {
        let mut out: Vec<&str> = vec![];
        let mut folded_out: Vec<String> = vec![];
        for (_, w) in &self.words {
            if out.len() >= enough {
                break;
            }
            let fw = hanstat_reading_core::knowledge::fold(w, zh);
            if !folded_out.iter().any(|o| fw.contains(o.as_str())) {
                out.push(w);
                folded_out.push(fw);
            }
        }
        out
    }
    fn state(&self, zh: bool) -> Option<State> {
        let own = self.itself();
        if own.is_some_and(|i| i <= 2) {
            return Some(State::Alone);
        }
        // Credited by a book or a list, the entry itself is one more support.
        match self.independent(2, zh).len() + usize::from(own.is_some()) {
            0 => None,
            1 => Some(State::Weak),
            _ => Some(State::Inferred),
        }
    }
    fn set(&mut self, w: &'a str, best: Option<usize>) {
        let n = w.chars().count();
        if n == 1 {
            match best {
                Some(b) => {
                    self.itself_map.insert(w, b);
                }
                None => {
                    self.itself_map.remove(w);
                }
            }
        } else if best.is_some() {
            self.words.insert((n, w));
        } else {
            self.words.remove(&(n, w));
        }
    }
}
fn letters(l: Lang, w: &str) -> Set<char> {
    w.chars()
        .filter(|c| hanstat_reading_core::chars::is_han(*c))
        .map(|c| fold_char(c, l.is_zh()))
        .collect()
}
fn supports(l: Lang, k: &Known) -> Map<char, Support<'_>> {
    let mut out = Map::<char, Support>::new();
    for w in k.words() {
        if let Some(best) = k.now(w) {
            for c in letters(l, w) {
                out.entry(c).or_default().set(w, Some(best))
            }
        }
    }
    out
}
/// Characters you came across, whatever became of them.
fn met(x: &Ctx, s: &Shelf) -> Result<Set<char>> {
    let mut out = Set::new();
    // Whatever counts as knowledge on this page, any record is contact.
    for w in Known::load(x.c, x.lang, x.today)?.words() {
        out.extend(letters(x.l, w))
    }
    for (i, _) in s
        .books
        .iter()
        .enumerate()
        .filter(|b| b.1.info.finished.is_some())
    {
        s.words(i, |w| out.extend(letters(x.l, w)))?
    }
    let mut stmt = x.c.prepare(
        "SELECT DISTINCT word FROM events WHERE lang=?1 AND day<=?2 AND kind IN ('lookup','save','card') AND word!=''",
    )?;
    let mut rows = stmt.query(params![x.lang, x.today])?;
    while let Some(r) = rows.next()? {
        out.extend(letters(x.l, r.get_ref(0)?.as_str()?))
    }
    // Step from one distinct word to the next instead of reading every page. The language is
    // in the event, far away on disk, so only a word with a new character is worth asking.
    let mut next = x.c.prepare("SELECT min(word) FROM postings WHERE word>?")?;
    let mut ours = x.c.prepare(
        "SELECT 1 FROM postings p JOIN events e ON e.seq=p.event WHERE p.word=?1 AND e.lang=?2 AND e.day<=?3 AND EXISTS(SELECT 1 FROM native n WHERE n.session=e.session)",
    )?;
    let mut word = String::new();
    while let Some(w) = next.query_row([&word], |r| r.get::<_, Option<String>>(0))? {
        let new = letters(x.l, &w)
            .into_iter()
            .filter(|c| !out.contains(c))
            .collect::<Vec<_>>();
        if !new.is_empty() && ours.exists(params![w, x.lang, x.today])? {
            out.extend(new)
        }
        word = w
    }
    Ok(out)
}
/// Characters that meet a rule, by day. Imports and settings are bulk days.
pub(in super::super) fn series(
    c: &Connection,
    l: Lang,
    today: i32,
    rule: &str,
) -> Result<(Map<i32, i64>, Set<i32>)> {
    let rule = Rule::parse(rule).ok_or("Unknown character rule")?;
    let k = Known::by(c, l.tag(), today, rule.basis)?;
    let turns = k.turns();
    let mut all = Map::<char, Support>::new();
    let mut good = Set::new();
    let mut out = Map::new();
    if let Some((day, _)) = k.first {
        out.insert(day, 0);
    }
    for group in turns.chunk_by(|a, b| a.0 == b.0) {
        let mut dirty = Set::new();
        for (_, w, best) in group {
            for c in letters(l, w) {
                all.entry(c).or_default().set(w, *best);
                dirty.insert(c);
            }
        }
        for c in dirty {
            if all[&c].state(l.is_zh()).is_some_and(|s| rule.meets(s)) {
                good.insert(c);
            } else {
                good.remove(&c);
            }
        }
        out.insert(group[0].0, good.len() as i64);
    }
    if !out.is_empty() {
        out.insert(today, good.len() as i64);
    }
    Ok((out, k.bulk.clone()))
}
use words::Glyph as Row;
fn all(x: &Ctx, s: &Shelf, k: &Known) -> Result<Vec<Row>> {
    let u = s.used();
    let by = supports(x.l, k);
    let met = met(x, s)?;
    let keys = u.chars.keys().chain(by.keys()).copied().collect::<Set<_>>();
    let mut out = keys
        .into_iter()
        .map(|c| Row {
            c,
            shown: shown(u, c),
            n: u.chars.get(&c).map_or(0, |e| e.count),
            state: by
                .get(&c)
                .and_then(|sup| sup.state(x.l.is_zh()))
                .unwrap_or(if met.contains(&c) {
                    State::Met
                } else {
                    State::New
                }),
        })
        .collect::<Vec<_>>();
    out.sort_by_key(|r| (std::cmp::Reverse(r.n), r.c));
    Ok(out)
}
/// The form your books use most.
fn shown(u: &Used, c: char) -> char {
    u.chars
        .get(&c)
        .and_then(|e| e.forms.iter().max_by_key(|f| *f.1))
        .map_or(c, |f| *f.0)
}
const TOPS: [i32; 7] = [500, 1000, 1500, 2000, 2500, 3000, 3500];
pub(super) fn show(x: &Ctx, s: &Shelf, rows: &mut Vec<Value>) -> Result<Value> {
    if !applies(x.l) {
        rows.push(line("This language is counted in words."));
        return Ok(Value::Null);
    }
    let by = BASES
        .iter()
        .find(|b| b.0 == x.text("chars_by", "all"))
        .unwrap_or(&BASES[1]);
    let kind = RULES
        .iter()
        .find(|r| r.0 == x.text("chars_rule", "two"))
        .unwrap_or(&RULES[0]);
    let name = format!("{}/{}", kind.0, by.0);
    let rule = Rule::parse(&name).ok_or("Unknown character rule")?;
    let k = Known::by(x.c, x.lang, x.today, rule.basis)?;
    if let Some(c) = x
        .text("open", "")
        .strip_prefix("char:")
        .and_then(|s| s.chars().next())
    {
        return one(x, s, &k, fold_char(c, x.l.is_zh()), rows);
    }
    let every = all(x, s, &k)?;
    let u = s.used();
    rows.push(buttons(
        BASES
            .map(|b| button(b.1, json!({"chars_by":b.0}), b == *by))
            .to_vec(),
    ));
    rows.push(buttons(
        RULES
            .map(|r| button(r.1, json!({"chars_rule":r.0}), r == *kind))
            .to_vec(),
    ));
    let good = every.iter().filter(|r| rule.meets(r.state)).count();
    rows.push(head(plural(good, "character")));
    rows.push(line(format!(
        "{}. Inferred from your words, not tested.{}",
        kind.1,
        if x.l.is_zh() {
            " Traditional and simplified forms count once."
        } else {
            ""
        }
    )));
    if u.running > 0 {
        let n = every
            .iter()
            .filter(|r| rule.meets(r.state))
            .map(|r| r.n)
            .sum::<u64>();
        rows.push(line(format!(
            "They make up {:.1}% of the characters in your Library ({})",
            100. * n as f64 / u.running as f64,
            plural(u.books, "book")
        )));
    }
    let top = x.num("chars_top", 0).max(0) as usize;
    let used = every.iter().filter(|r| r.n > 0).count();
    let mut tops = vec![button("All", json!({"chars_top":0}), top == 0)];
    tops.extend(TOPS.iter().filter(|n| **n as usize <= used).map(|n| {
        button(
            format!("Top {}", count(*n as u64)),
            json!({"chars_top":n}),
            top == *n as usize,
        )
    }));
    rows.push(json!({"label":"Most used in your Library","buttons":tops}));
    let scope = &every[..if top == 0 {
        every.len()
    } else {
        top.min(every.len())
    }];
    if top > 0 {
        let have = scope.iter().filter(|r| rule.meets(r.state)).count();
        rows.push(
            json!({"bar":[have],"max":scope.len().max(1),"label":format!(
            "{} of the {} most used · {} to go",
            count(have as u64), count(scope.len() as u64), count((scope.len() - have) as u64))}),
        );
    }
    // The legend filters the matrix.
    let part = x.text("chars_state", "");
    let mut counts = [0usize; 5];
    for r in scope {
        counts[r.state as usize] += 1
    }
    rows.push(json!({"legend":true,"buttons":(0..5).map(|i|{
        let on = part == STATES[i].0;
        button(format!("{} {}",STATES[i].0,count(counts[i] as u64)),json!({"chars_state":if on{""}else{STATES[i].0}}),on)
    }).collect::<Vec<_>>()}));
    rows.push(choices(
        x.v,
        "chars_order",
        &[
            "Most used first",
            "Least familiar first",
            "Most familiar first",
        ],
    ));
    let mut list = scope
        .iter()
        .filter(|r| part.is_empty() || STATES[r.state as usize].0 == part)
        .collect::<Vec<_>>();
    match x.text("chars_order", "") {
        "Least familiar first" => {
            list.sort_by_key(|r| (std::cmp::Reverse(r.state), std::cmp::Reverse(r.n)))
        }
        "Most familiar first" => list.sort_by_key(|r| (r.state, std::cmp::Reverse(r.n))),
        _ => {}
    }
    let times = |r: &Row| {
        if r.n > 0 {
            plural(r.n as usize, "time")
        } else {
            "not in your Library".into()
        }
    };
    if list.is_empty() {
        rows.push(line("No character fits this filter."))
    } else {
        rows.push(json!({"matrix":list.iter().map(|r|json!([r.shown.to_string(),r.state as usize,
            format!("{} · {} · {}",r.shown,STATES[r.state as usize].1,times(r))])).collect::<Vec<_>>(),
            "opens":"char:","label":plural(list.len(),"character")}));
    }
    // The first inferred one in the initial rows explains the page best.
    // Keep selection within the tiles preview so a filter change cannot leave an off-grid character selected.
    let sel = x.text("sel", "");
    let chosen = list
        .iter()
        .take(words::TILES)
        .position(|r| r.shown.to_string() == sel || r.c.to_string() == sel)
        .or_else(|| {
            list.iter()
                .take(32)
                .position(|r| r.state == State::Inferred)
        })
        .unwrap_or(0);
    let missing = scope
        .iter()
        .filter(|r| !rule.meets(r.state) && r.n > 0)
        .collect::<Vec<_>>();
    let next = TOPS
        .iter()
        .copied()
        .find(|t| *t as usize > good)
        .unwrap_or(good as i32 + 500);
    let goal = goal::offer(
        "Set as a goal",
        json!({"metric":"Characters","scope":"language","books":[],"rule":name,"label":format!("{}, {}",kind.1,by.1)}),
        next,
        "Characters",
    );
    let mut then = vec![goal.clone()];
    if !missing.is_empty() {
        then.push(json!({"label":"Export missing characters","action":"export","name":"missing-characters.txt",
            "text":missing.iter().map(|r|format!("{}\t{}",r.shown,r.n)).collect::<Vec<_>>().join("\n")}));
        rows.push(line("Most used characters that do not count yet"));
        rows.push(
            json!({"grid":missing.iter().take(40).map(|r|json!({"t":r.shown.to_string(),
            "part":r.state as usize,
            "label":format!("{} · {} · {}",r.shown,STATES[r.state as usize].1,times(r)),
            "patch":{"open":format!("char:{}",r.shown),"page":0}})).collect::<Vec<_>>()}),
        );
    }
    rows.push(buttons(then));
    let by = supports(x.l, &k);
    let c = list.get(chosen).map_or(' ', |r| r.c);
    let behind = by.get(&c);
    let used = |w: &str| u.words.get(w).map_or(0, |e| e.count);
    let mut examples = behind
        .map(|b| b.independent(usize::MAX, x.l.is_zh()))
        .unwrap_or_default();
    let known = examples.len();
    examples.sort_by_key(|w| std::cmp::Reverse(used(w)));
    if known < words::ENOUGH {
        let mut more = u
            .words
            .iter()
            .filter(|(w, e)| !e.name && k.now(w).is_none() && letters(x.l, w).contains(&c))
            .map(|(w, e)| (std::cmp::Reverse(e.count), w.as_ref()))
            .collect::<Vec<_>>();
        more.sort();
        examples.extend(
            more.into_iter()
                .map(|w| w.1)
                .filter(|w| w.chars().count() > 1)
                .take(words::ENOUGH - known),
        )
    }
    let behind = words::Behind {
        words: examples,
        known,
        alone: behind.is_some_and(|b| b.itself().is_some_and(|i| i <= 1)),
    };
    words::characters(x, s, &k, rule, kind.1, good, &list, chosen, behind, goal)
}
fn one(x: &Ctx, s: &Shelf, k: &Known, c: char, rows: &mut Vec<Value>) -> Result<Value> {
    let u = s.used();
    let every = all(x, s, k)?;
    let rank = every.iter().position(|r| r.c == c);
    let state = rank.map_or(State::New, |i| every[i].state);
    let show = shown(u, c);
    let by = supports(x.l, k);
    let empty = Support::default();
    let support = by.get(&c).unwrap_or(&empty);
    // Every form you have seen, in books and in your words.
    let mut forms = u
        .chars
        .get(&c)
        .map(|e| e.forms.keys().copied().collect::<Set<_>>())
        .unwrap_or_default();
    for (_, w) in &support.words {
        for f in k.forms(w) {
            forms.extend(f.chars().filter(|a| fold_char(*a, x.l.is_zh()) == c))
        }
    }
    forms.insert(c);
    let other = forms
        .iter()
        .filter(|f| **f != show)
        .map(char::to_string)
        .collect::<Vec<_>>();
    rows.push(head(if other.is_empty() {
        show.to_string()
    } else {
        format!("{show} · also written {}", other.join(" "))
    }));
    let independent = support.independent(usize::MAX, x.l.is_zh());
    let itself = usize::from(support.itself().is_some());
    rows.push(line(match state {
        State::Alone => format!(
            "Studied alone · {}. {} it.",
            k.label(&c.to_string()),
            match support.words.len() {
                0 => "No other word you know uses".into(),
                1 => "1 other word you know uses".into(),
                n => format!("{} other words you know use", count(n as u64)),
            }
        ),
        State::Inferred => format!(
            "Inferred from {}. You never studied it alone.",
            plural(independent.len() + itself, "independent word")
        ),
        State::Weak => "Weak support · only one known word uses it. You may know the word without knowing the character.".into(),
        State::Met => "Met, but in no word you know.".into(),
        State::New => "Not met yet in anything recorded.".into(),
    }));
    let board = words::part(
        "One character",
        show.to_string(),
        if other.is_empty() {
            STATES[state as usize].1.to_owned()
        } else {
            format!("Also written {}", other.join(" "))
        },
        Some(STATES[state as usize].0.to_owned()),
        vec![
            fact("Known words with it", count(support.words.len() as u64)),
            fact(
                "Times in your books",
                count(u.chars.get(&c).map_or(0, |e| e.count)),
            ),
        ],
        true,
    );
    if let Some(e) = u.chars.get(&c) {
        let forms = e
            .forms
            .iter()
            .map(|(f, n)| format!("{f} {}", count(*n)))
            .collect::<Vec<_>>()
            .join(", ");
        rows.push(line(format!(
            "No. {} in your Library · {}{}",
            count(rank.unwrap_or_default() as u64 + 1),
            plural(e.count as usize, "time"),
            if e.forms.len() > 1 {
                format!(" · {forms}")
            } else {
                String::new()
            }
        )))
    }
    let own = c.to_string();
    let full_k = Known::load(x.c, x.lang, x.today)?;
    rows.push(if state == State::Alone || full_k.now(&own).is_none() {
        reading::status(x, &full_k, &own, &show.to_string())?
    } else {
        // Credited by a book or a list. Your own mark says more.
        buttons(vec![
            json!({"label":"Mark known","action":"mark","word":show.to_string(),"to":"known","patch":{"undo":"clear"}}),
        ])
    });
    let used = |w: &str| u.words.get(w).map_or(0, |e| e.count);
    let mut words = independent.iter().map(|w| (*w, true)).collect::<Vec<_>>();
    words.extend(
        support
            .words
            .iter()
            .filter(|p| !independent.contains(&p.1))
            .map(|p| (p.1, false)),
    );
    words.sort_by_key(|(w, i)| (!i, std::cmp::Reverse(used(w))));
    let mut unknown = u
        .words
        .iter()
        .filter(|(w, e)| !e.name && k.now(w).is_none() && letters(x.l, w).contains(&c))
        .collect::<Vec<_>>();
    unknown.sort_by_key(|(w, e)| (std::cmp::Reverse(e.count), &***w));
    // A character is easiest to judge where it stood.
    let mut places = 0;
    for w in words
        .iter()
        .map(|w| w.0)
        .chain(unknown.iter().map(|w| w.0.as_ref()))
        .take(40)
    {
        if places >= 3 {
            break;
        }
        if let Some((book, place)) = passage(x, u, k, w)? {
            places += 1;
            let title = s
                .find(&book)
                .map_or("Removed book", |i| s.books[i].info.title.as_str());
            let mut row = reading::excerpt(line(format!("{w} · {title}")), &book, place);
            row["buttons"] = json!([reading::passage(&book, place)]);
            rows.push(row)
        }
    }
    if words.is_empty() && unknown.is_empty() {
        rows.push(line(format!("No other words with {show} in your Library.")));
        return Ok(board);
    }
    rows.push(line(format!(
        "Words with {show} · {} known · {} more in your Library",
        support.words.len(),
        unknown.len()
    )));
    let mut items = words
        .into_iter()
        .map(|(w, i)| {
            item(
                format!(
                    "{} · {}{}",
                    u.words.get(w).map_or(w, |e| &*e.shown),
                    k.label(w),
                    if i {
                        ""
                    } else {
                        " · contains another word listed here"
                    }
                ),
                w,
            )
        })
        .collect::<Vec<_>>();
    items.extend(unknown.into_iter().map(|(w, e)| {
        let n = plural(e.count as usize, "time");
        item(
            format!("{} · {} · {n} in your Library", e.shown, k.label(w)),
            w,
        )
    }));
    paginate(rows, x.v, items);
    Ok(board)
}
/// Where you last met a word, if pages were recorded.
pub(super) fn passage(
    x: &Ctx,
    u: &Used,
    k: &Known,
    w: &str,
) -> Result<Option<(String, reading::Place)>> {
    let mut forms = k.forms(w).map(String::as_str).collect::<Set<_>>();
    forms.insert(w);
    forms.extend(u.words.get(w).map(|e| &*e.shown));
    let mut stmt = x.c.prepare(
        "SELECT e.book,f.payload,e.offsets,e.at_ms FROM encounters e JOIN events f ON f.origin=e.origin AND f.id=e.id
         WHERE e.lang=?1 AND e.word=?2 AND e.day<=?3 ORDER BY e.at_ms DESC LIMIT 1",
    )?;
    let mut best: Option<(i64, String, reading::Place)> = None;
    for form in forms {
        let found = stmt
            .query_row(params![x.lang, form, x.end], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, i64>(3)?,
                ))
            })
            .optional()?;
        if let Some((book, raw, offsets, at_ms)) = found
            && best.as_ref().is_none_or(|b| at_ms > b.0)
        {
            let f: events::Fact = serde_json::from_str(&raw)?;
            let offsets: Vec<u32> = serde_json::from_str(&offsets)?;
            let at = f
                .extra
                .start
                .saturating_add(offsets.first().copied().unwrap_or_default());
            best = Some((at_ms, book, (f.extra.chapter, f.extra.paragraph, at)));
        }
    }
    Ok(best.map(|(_, book, place)| (book, place)))
}

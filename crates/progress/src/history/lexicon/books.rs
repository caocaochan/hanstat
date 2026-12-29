//! What each book gave you, for the time you spent in it.
//!
//! **New words.** A word counts once, when you marked it known or Anki confirmed
//! it, and it was not known just before. It is shared among books by how often
//! each of them showed it to you before that moment. With no recorded meeting it
//! goes to the book where you last looked it up, saved it or made its card. With
//! neither, it is given to no book. A word that a finished book credited is not
//! a confirmed gain.
//!
//! **Rates.** Only sessions that count for pace, and only from the day the
//! evidence was recorded. A book needs the chosen reading time first.
use super::{
    board::*,
    known::Known,
    reading::{
        Mode, Session,
        boards::{below, period, tool, whole},
        load,
    },
    shelf::Shelf,
    ui::*,
    *,
};
use hanstat_stats::stats::format_int_commas as count;
use std::collections::{HashMap, HashSet};

const HOUR: f64 = 3_600_000.;
struct Gain {
    word: String,
    share: f64,
    day: i32,
    /// Times this book showed it before. 0 when a lookup or card decided.
    times: u64,
}
#[derive(Default)]
pub(super) struct Book {
    pub id: String,
    title: String,
    ms: i64,
    /// The part since vocabulary, and since cards, were recorded.
    gain_ms: i64,
    card_ms: i64,
    sessions: usize,
    gains: Vec<Gain>,
    cards: Vec<(String, i32)>,
    /// Running words read with their text recorded, and those studied in Anki.
    met: u64,
    studied: u64,
    again: HashSet<String>,
    /// Percentage points of the running words of your other books.
    others: f64,
    known: Option<f64>,
    pace: Option<f64>,
}
impl Book {
    fn gained(&self) -> f64 {
        // An empty sum of floats is minus zero.
        self.gains.iter().fold(0., |n, g| n + g.share)
    }
    fn rate(n: f64, ms: i64, least: i64) -> Option<f64> {
        (ms >= least.max(1)).then_some(n * HOUR / ms as f64)
    }
    /// By [`COLUMNS`].
    fn value(&self, i: usize, least: i64) -> Option<f64> {
        match i {
            1 => Some(self.ms as f64),
            2 => (self.gain_ms > 0).then(|| self.gained()),
            3 => Self::rate(self.gained(), self.gain_ms, least),
            4 => Self::rate(self.cards.len() as f64, self.card_ms, least),
            5 => (self.met > 0).then_some(100. * self.studied as f64 / self.met as f64),
            6 => (self.met > 0).then_some(self.again.len() as f64),
            7 => (self.gain_ms > 0).then_some(self.others),
            8 => self.pace,
            9 => self.known,
            _ => None,
        }
    }
}
const COLUMNS: [(&str, &str); 10] = [
    ("Book", ""),
    (
        "Time",
        "Silent and listening time in sessions that count for pace",
    ),
    (
        "New words",
        "Confirmed by you or Anki, shared among the books that showed them",
    ),
    ("New words an hour", ""),
    ("Cards an hour", "Different notes made in 夜读"),
    (
        "Studied words",
        "Share of the words you read that were young or mature in Anki",
    ),
    (
        "Mature met again",
        "Different words met after they became mature",
    ),
    (
        "Helps other books",
        "Share of the running words of your other books that its new words cover",
    ),
    (
        "Pace",
        "Compared with your usual pace in the same way of reading",
    ),
    ("Known", "Share of the book you knew while reading it"),
];
fn text(i: usize, v: Option<f64>) -> String {
    let Some(v) = v else { return "—".into() };
    match i {
        1 => duration(v as i64),
        2..=4 => format!("{v:.1}"),
        5 | 9 => format!("{v:.0}%"),
        6 => count(v as u64),
        7 => format!("+{v:.2}%"),
        _ => format!("{v:.2}×"),
    }
}
pub(super) struct All {
    pub books: Vec<Book>,
    /// New words no book can be named for.
    pub loose: usize,
    pub gains: usize,
}
pub(super) fn read(x: &Ctx, s: &Shelf) -> Result<All> {
    let (from, to) = x.span();
    let data = load(x, Some(s))?;
    let k = Known::load(x.c, x.lang, x.today)?;
    let aliases = x.aliases()?;
    let tracked =
        x.c.query_row(
            "SELECT min(day) FROM daily WHERE lang=? AND kind IN ('watch','lookup','save','card')",
            [x.lang],
            |r| r.get::<_, Option<i32>>(0),
        )?
        .unwrap_or(i32::MAX);
    let recorded = k.first.map_or(i32::MAX, |f| f.0);
    let mut books = Map::<String, Book>::new();
    let used = data
        .sessions
        .iter()
        .filter(|s| s.out.is_none() && s.day >= from)
        .collect::<Vec<&Session>>();
    // The usual pace of each way of reading, over every book of the period.
    let usual = [Mode::Silent, Mode::Aloud, Mode::Mixed].map(|m| {
        let mine = used.iter().filter(|s| s.mode == m).collect::<Vec<_>>();
        let several = mine.iter().map(|s| &s.book).collect::<HashSet<_>>().len() > 1;
        let mut v = mine.iter().map(|s| s.pace()).collect::<Vec<_>>();
        median(&mut v).filter(|p| *p > 0. && several && v.len() >= 3)
    });
    let mut pace = HashMap::<&str, (f64, f64)>::new();
    let mut known = HashMap::<&str, (f64, f64)>::new();
    for s in used {
        let b = books.entry(s.book.clone()).or_insert_with(|| Book {
            id: s.book.clone(),
            title: s.title.clone(),
            ..Default::default()
        });
        b.sessions += 1;
        b.ms += s.ms;
        b.gain_ms += if s.day >= recorded { s.ms } else { 0 };
        b.card_ms += if s.day >= tracked { s.ms } else { 0 };
        if let Some(u) = usual[s.mode as usize] {
            let p = pace.entry(&s.book).or_default();
            p.0 += s.pace() / u * s.ms as f64;
            p.1 += s.ms as f64
        }
        if let Some(c) = s.coverage {
            let p = known.entry(&s.book).or_default();
            p.0 += c * s.units as f64;
            p.1 += s.units as f64
        }
    }
    for b in books.values_mut() {
        b.pace = pace.get(b.id.as_str()).map(|p| p.0 / p.1);
        b.known = known
            .get(b.id.as_str())
            .filter(|p| p.1 > 0.)
            .map(|p| p.0 / p.1);
    }
    // Where each word was met. One walk over the recorded text.
    let fresh = k.fresh(from, to);
    let wanted = fresh.iter().map(|g| (g.0, g.2)).collect::<HashMap<_, _>>();
    let mut shares = HashMap::<&str, Map<String, u64>>::new();
    let mut events = HashMap::<i64, (i64, i32, String)>::new();
    let mut stmt = x.c.prepare(
        "SELECT e.seq,e.at_ms,e.day,e.book FROM events e WHERE e.lang=? AND e.kind='encounter' AND e.day<=? AND EXISTS(SELECT 1 FROM native n WHERE n.session=e.session)",
    )?;
    let mut rows = stmt.query(params![x.lang, to])?;
    while let Some(r) = rows.next()? {
        let book: String = r.get(3)?;
        let book = aliases.get(&book).cloned().unwrap_or(book);
        events.insert(r.get(0)?, (r.get(1)?, r.get(2)?, book));
    }
    struct Spelling<'a> {
        key: String,
        /// The word as [`Known::fresh`] names it, and when it was gained.
        gain: Option<(&'a str, i64)>,
        steps: Option<&'a [known::Step]>,
    }
    let mut spellings = HashMap::<String, Spelling>::new();
    let mut stmt = x.c.prepare(
        "SELECT event,word,length(offsets)-length(replace(offsets,',',''))+1 FROM postings",
    )?;
    let mut rows = stmt.query([])?;
    while let Some(r) = rows.next()? {
        let Some((at, day, book)) = events.get(&r.get::<_, i64>(0)?) else {
            continue;
        };
        let w = r.get_ref(1)?.as_str()?;
        let n: u64 = r.get::<_, i64>(2)? as u64;
        if !spellings.contains_key(w) {
            let key = known::key(x.l, w);
            let e = Spelling {
                gain: wanted.get_key_value(key.as_str()).map(|(k, v)| (*k, *v)),
                steps: k.studied(&key),
                key,
            };
            spellings.insert(w.to_owned(), e);
        }
        let e = &spellings[w];
        if let Some((name, when)) = e.gain
            && *at <= when
        {
            *shares
                .entry(name)
                .or_default()
                .entry(book.clone())
                .or_default() += n
        }
        if *day >= from
            && let Some(b) = books.get_mut(book)
        {
            b.met += n;
            if let Some(v) = e.steps {
                let i = v.partition_point(|s| s.at < *at);
                if i > 0 && v[i - 1].best.is_some_and(|b| b <= 1) {
                    b.studied += n
                }
                // Mature at some moment before it, whatever happened since.
                if !b.again.contains(&e.key) && v[..i].iter().any(|s| s.best == Some(0)) {
                    b.again.insert(e.key.clone());
                }
            }
        }
    }
    // The last lookup, save or card of a word in a book, and cards made.
    let mut last = HashMap::<String, (i64, String)>::new();
    let mut before = HashMap::<&str, String>::new();
    let mut notes = HashSet::<i64>::new();
    let mut stmt = x.c.prepare(
        "SELECT day,at_ms,kind,word,book,payload FROM events WHERE lang=? AND day<=? AND kind IN ('lookup','save','card') ORDER BY at_ms,seq",
    )?;
    let mut rows = stmt.query(params![x.lang, to])?;
    while let Some(r) = rows.next()? {
        let (day, at): (i32, i64) = (r.get(0)?, r.get(1)?);
        let word: String = r.get(3)?;
        let mut book: String = r.get(4)?;
        let key = known::key(x.l, &word);
        if let Some(b) = aliases.get(&book) {
            book.clone_from(b)
        }
        if book.is_empty() {
            book = last.get(&key).map(|l| l.1.clone()).unwrap_or_default()
        }
        if r.get_ref(2)?.as_str()? == "card" {
            let f: events::Fact = serde_json::from_str(r.get_ref(5)?.as_str()?)?;
            let first = f.extra.note == 0 || notes.insert(f.extra.note);
            if first
                && day >= from
                && let Some(b) = books.get_mut(&book)
            {
                b.cards.push((word, day))
            }
        }
        if let Some((name, when)) = wanted.get_key_value(key.as_str())
            && at <= *when
            && !book.is_empty()
        {
            before.insert(name, book.clone());
        }
        if !book.is_empty() {
            last.insert(key, (at, book));
        }
    }
    let used = s.used();
    // How often each book that can get a share uses each of these words.
    let wanted = s.wanted(fresh.iter().map(|w| w.0));
    let mut own = Map::<String, Map<&str, u64>>::new();
    for id in books.keys() {
        if let Some(i) = s.find(id) {
            let uses = s.uses(i, &wanted)?;
            own.insert(
                id.clone(),
                uses.iter().map(|(n, t)| (fresh[*n].0, t.count)).collect(),
            );
        }
    }
    let mut loose = 0;
    for &(word, day, _, _) in &fresh {
        let shown = k
            .forms(word)
            .next()
            .cloned()
            .unwrap_or_else(|| word.to_owned());
        let mut give = |id: &str, share: f64, times: u64| {
            let Some(b) = books.get_mut(id) else { return };
            // Running words of every other book this word covers.
            if let Some(u) = used.words.get(word) {
                let here = own.get(id).and_then(|o| o.get(word)).map_or(0, |n| *n);
                let all = s.find(id).map_or(0, |i| s.books[i].counted.total);
                let rest = used.tokens.saturating_sub(all);
                if rest > 0 {
                    b.others += share * 100. * u.count.saturating_sub(here) as f64 / rest as f64
                }
            }
            b.gains.push(Gain {
                word: shown.clone(),
                share,
                day,
                times,
            })
        };
        if let Some(by) = shares.get(word) {
            let all = by.values().sum::<u64>() as f64;
            for (id, n) in by {
                give(id, *n as f64 / all, *n)
            }
        } else if let Some(id) = before.get(word) {
            give(id, 1., 0)
        } else {
            loose += 1
        }
    }
    Ok(All {
        books: books.into_values().collect(),
        loose,
        gains: fresh.len(),
    })
}
/// Every measure with what it rests on.
fn facts(b: &Book, least: i64) -> Vec<(&'static str, String)> {
    let per = |v: Option<f64>| {
        v.map_or("too little time for a rate".into(), |v| {
            format!("{v:.1} an hour")
        })
    };
    vec![
        (
            "Reading time",
            format!("{} · {}", duration(b.ms), plural(b.sessions, "session")),
        ),
        (
            "New words",
            if b.gain_ms == 0 {
                "Read before the vocabulary was recorded".into()
            } else {
                format!(
                    "{:.1} from {} · {}",
                    b.gained(),
                    plural(b.gains.len(), "word"),
                    per(b.value(3, least))
                )
            },
        ),
        (
            "Cards",
            format!(
                "{} · {}",
                count(b.cards.len() as u64),
                per(b.value(4, least))
            ),
        ),
        (
            "Studied words",
            if b.met == 0 {
                "No text recorded".into()
            } else {
                format!(
                    "{} of {} read · {}",
                    count(b.studied),
                    plural(b.met as usize, "word"),
                    text(5, b.value(5, least))
                )
            },
        ),
        ("Mature words met again", text(6, b.value(6, least))),
        ("Helps other books", text(7, b.value(7, least))),
        (
            "Pace",
            b.pace
                .map_or("Needs three sessions in two books".into(), |p| {
                    format!("{p:.2}× your usual pace")
                }),
        ),
        ("Known while reading", text(9, b.known)),
    ]
}
/// `8 / h`, `6.5 / h`
fn each_hour(v: f64) -> String {
    if (v - v.round()).abs() < 0.05 || v >= 10. {
        format!("{} / h", whole(v))
    } else {
        format!("{v:.1} / h")
    }
}
/// The ranking, the book in front and what it rests on.
fn board(x: &Ctx, first: i32, all: &[Book], least: i64) -> Value {
    let mut b = Board::new("Learning by book");
    period(x, first, &[30, 90, 365, 36600], &mut b);
    b.set(
        "filters",
        button("Filters", json!({"more":true}), least != 3_600_000),
    );
    let by = x
        .text("book_sort", "3-")
        .chars()
        .next()
        .and_then(|c| c.to_digit(10))
        .map(|d| d as usize)
        .filter(|i| matches!(i, 1..=4))
        .unwrap_or(3);
    let show = |v: Option<f64>| match (by, v) {
        (_, None) => "–".into(),
        (1, Some(v)) => hm(v as i64),
        (2, Some(v)) => plural(v.round() as usize, "word"),
        (_, Some(v)) => each_hour(v),
    };
    let mut shown = all
        .iter()
        .filter(|b| b.ms >= least && b.value(by, least).is_some())
        .collect::<Vec<_>>();
    shown.sort_by(|a, b| {
        b.value(by, least)
            .partial_cmp(&a.value(by, least))
            .unwrap()
            .then(b.ms.cmp(&a.ms))
            .then(a.id.cmp(&b.id))
    });
    let links = |b: &mut Board| {
        let all = [
            ("hourglass", "Reading time", "1-", 1),
            ("chart", "New words an hour", "3-", 3),
            ("known-word", "Confirmed words", "2-", 2),
            ("add-card", "Cards an hour", "4-", 4),
        ];
        b.links(
            "Rank by",
            all.iter()
                .filter(|a| a.3 != by)
                .map(|(i, l, s, _)| {
                    tool(
                        i,
                        l,
                        button("", json!({"book_sort":s,"pick":"","page":0}), false),
                    )
                })
                .collect(),
        );
    };
    let Some(best) = shown.first().and_then(|b| b.value(by, least)) else {
        let short = all.iter().filter(|b| b.ms < least).count();
        let pre_hist = all
            .iter()
            .filter(|b| b.ms >= least && b.value(by, least).is_none())
            .count();
        b.put("top", json!({"value":"Not enough reading yet","sub":format!("A book needs {} of reading in this period",hm(least))}));
        let note_text = if all.is_empty() {
            "No reading was recorded in this period.".into()
        } else if short == 0 && pre_hist > 0 {
            format!(
                "{} read before vocabulary or card history began.",
                plural(pre_hist, "book was").replace("book wass", "books were")
            )
        } else {
            format!(
                "{} below that time.",
                plural(short.max(1), "book is").replace("book iss", "books are")
            )
        };
        b.put(
            "note",
            json!({"text":note_text,"button":below("Change the limit",json!({}))}),
        );
        links(&mut b);
        return b.0;
    };
    let (value, sub) = match by {
        1 => (hm(best as i64), "Longest reading time in one book"),
        2 => (
            plural(best.round() as usize, "word"),
            "Most confirmed new words from one book",
        ),
        4 => (
            each_hour(best).replace(" / h", " cards / hour"),
            "Most cards per eligible hour",
        ),
        _ => (
            each_hour(best).replace(" / h", " words / hour"),
            "Highest reading credit per eligible hour",
        ),
    };
    b.put("top", json!({"value":value,"sub":sub}));
    let pick = |b: &Book| button("", json!({"pick":b.id}), false);
    let sel = x.text("pick", "");
    let on = shown.iter().find(|b| b.id == sel).unwrap_or(&shown[0]);
    let most = best.max(1e-9);
    b.put("meters", json!({"from":0,"few":3,"items":shown.iter().take(6).map(|b| json!({"cover":b.id,"label":b.title,"value":show(b.value(by,least)),
        "n":b.value(by,least).unwrap_or(0.)/most,"on":b.id==on.id,"say":format!("{} · {} · {:.0} new words",b.title,hm(b.ms),b.gained()),"button":pick(b)})).collect::<Vec<_>>()}));
    let compare = if shown.len() > 1 {
        button(
            "Compare two books",
            json!({"compare":on.id,"open":"","page":0}),
            false,
        )
    } else {
        Value::Null
    };
    b.put(
        "foot",
        json!({"narrow":true,"title":"","sub":on.title,"button":compare}),
    );
    b.side(
        (
            "trophy",
            if on.id == shown[0].id {
                "Top book"
            } else {
                "Selected book"
            },
        ),
        &on.title,
        format!("{} of eligible reading", hm(on.ms)),
        vec![
            fact("Confirmed words", whole(on.gained())),
            fact("Cards made", count(on.cards.len() as u64)),
            fact(
                "Words read",
                if on.met > 0 {
                    count(on.met)
                } else {
                    "–".into()
                },
            ),
        ],
        if compare.is_null() {
            button(
                "See its words",
                json!({"open":format!("made:{}",on.id),"page":0}),
                false,
            )
        } else {
            compare
        },
        below("How credit is divided", json!({})),
    );
    b.shelf("Reading samples", below("See all", json!({})), shown.iter().take(LONG).map(|b| json!({"cover":b.id,"title":b.title,"plain":true,
        "sub":format!("{} · {}",hm(b.ms),plural(b.gained().round() as usize,"new word")),"value":show(b.value(by,least)),"tone":"lavender",
        "button":button("", json!({"open":format!("made:{}",b.id),"page":0}), false)})).collect(), 3);
    links(&mut b);
    b.0
}
/// One book, or two beside each other. The figures are below.
fn detail(title: &str, value: String, sub: &str, facts: Vec<Value>, cover: Option<&str>) -> Value {
    let mut b = Board::new(title);
    b.set(
        "back",
        button("Back", json!({"open":"","compare":"","page":0}), false),
    );
    let mut top = json!({"value":value,"sub":sub});
    if let Some(id) = cover {
        top["cover"] = json!(id)
    }
    b.put("top", top);
    if !facts.is_empty() {
        b.put("pair", json!({"items":facts}));
    }
    b.set("rows", json!(true));
    b.0
}
pub(super) fn show(x: &Ctx, s: &Shelf, rows: &mut Vec<Value>) -> Result<Value> {
    let all = read(x, s)?;
    let least_min = i64::from(x.num("book_least", 60).clamp(10, 60_000));
    let least = least_min * 60_000;
    let find = |id: &str| all.books.iter().find(|b| b.id == id);
    let open_key = x.text("open", "");
    let compare = find(x.text("compare", ""));
    if let Some(b) = open_key.strip_prefix("made:").and_then(find) {
        rows.push(book(&b.id, &b.title, vec![open(&b.id)]));
        rows.push(line(
            facts(b, least)
                .iter()
                .map(|f| format!("{} · {}", f.0, f.1))
                .collect::<Vec<_>>()
                .join("\n"),
        ));
        rows.push(buttons(vec![button(
            "Compare with another book",
            json!({"compare":b.id,"open":"","page":0}),
            false,
        )]));
        let mut gains = b.gains.iter().collect::<Vec<_>>();
        gains.sort_by(|a, b| {
            b.share
                .total_cmp(&a.share)
                .then(b.day.cmp(&a.day))
                .then(a.word.cmp(&b.word))
        });
        let mut items = gains
            .into_iter()
            .map(|g| {
                let why = match (g.times, g.share) {
                    (0, _) => "looked up, saved or made into a card here".to_owned(),
                    (n, s) if s > 0.999 => {
                        format!("met {} here before", plural(n as usize, "time"))
                    }
                    (n, s) => format!(
                        "met {} here before, {:.0}% of all its meetings",
                        plural(n as usize, "time"),
                        s * 100.
                    ),
                };
                item(format!("{} · new {} · {why}", g.word, date(g.day)), &g.word)
            })
            .collect::<Vec<_>>();
        items.extend(
            b.cards
                .iter()
                .rev()
                .map(|c| item(format!("{} · card made {}", c.0, date(c.1)), &c.0)),
        );
        paginate(rows, x.v, items);
        return Ok(detail(
            "Learning by book",
            format!("{:.0} new words", b.gained()),
            &b.title,
            vec![
                fact("Reading time", hm(b.ms)),
                fact("An hour", b.value(3, least).map_or("–".into(), each_hour)),
                fact("Cards", count(b.cards.len() as u64)),
            ],
            Some(&b.id),
        ));
    }
    if let (Some(a), Some(b)) = (compare, open_key.strip_prefix("pair:").and_then(find)) {
        rows.push(head("Two books side by side"));
        let (fa, fb) = (facts(a, least), facts(b, least));
        rows.push(json!({"table":{"even":true,"columns":[{"label":""},{"label":a.title},{"label":b.title}],
            "rows":fa.iter().zip(&fb).map(|(a,b)|json!({"cells":[a.0,a.1,b.1]})).collect::<Vec<_>>()}}));
        rows.push(line("Different genres and times of day matter too. Few words or little time make a rate jump."));
        rows.push(buttons(vec![
            button(
                "What the first gave",
                json!({"open":format!("made:{}",a.id),"page":0}),
                false,
            ),
            button(
                "What the second gave",
                json!({"open":format!("made:{}",b.id),"page":0}),
                false,
            ),
        ]));
        return Ok(detail(
            "Learning by book",
            "Two books".into(),
            &format!("{} and {}", a.title, b.title),
            vec![],
            None,
        ));
    }
    let first =
        x.c.query_row("SELECT min(day) FROM native WHERE lang=?", [x.lang], |r| {
            r.get::<_, Option<i32>>(0)
        })?
        .unwrap_or(x.today);
    rows.push(periods(x, first, &[30, 90, 365, 36600]));
    let limits = [
        (30, "30 min"),
        (60, "1 hour"),
        (180, "3 hours"),
        (600, "10 hours"),
    ]
    .map(|(n, l)| {
        button(
            l,
            json!({"book_least":n,"page":0}),
            i64::from(n) == least_min,
        )
    });
    rows.push(json!({"label":"Least reading time","buttons":limits}));
    let (mut shown, short): (Vec<&Book>, Vec<&Book>) =
        all.books.iter().partition(|b| b.ms >= least);
    if let Some(a) = compare {
        rows.push(
            json!({"label":format!("Comparing {}. Choose the other book.",a.title),
            "buttons":[button("Stop comparing",json!({"compare":"","page":0}),false)]}),
        );
        shown.retain(|b| b.id != a.id)
    }
    if shown.is_empty() {
        rows.push(line("No book has enough reading time in this period."));
    } else {
        let sort = x.text("book_sort", "3-");
        let column = sort
            .chars()
            .next()
            .and_then(|c| c.to_digit(10))
            .map(|d| d as usize)
            .filter(|i| *i < COLUMNS.len())
            .unwrap_or(3);
        let down = !sort.ends_with('+');
        shown.sort_by(|a, b| {
            let by = if column == 0 {
                a.title.cmp(&b.title)
            } else {
                match (a.value(column, least), b.value(column, least)) {
                    (Some(a), Some(b)) => a.total_cmp(&b),
                    // Books without the number stay last either way.
                    (a, b) => return b.is_some().cmp(&a.is_some()),
                }
            };
            (if down { by.reverse() } else { by }).then(a.id.cmp(&b.id))
        });
        let to = if compare.is_some() { "pair" } else { "made" };
        let page = (x.num("page", 0).max(0) as usize).min((shown.len() - 1) / 25);
        let columns = COLUMNS
            .iter()
            .enumerate()
            .map(|(i, (label, tip))| {
                let next = if i == column && down { '+' } else { '-' };
                let mut c =
                    json!({"label":label,"patch":{"book_sort":format!("{i}{next}"),"page":0}});
                if i == column {
                    c["on"] = down.into()
                }
                if !tip.is_empty() {
                    c["tip"] = json!(tip)
                }
                c
            })
            .collect::<Vec<_>>();
        let lines = shown
            .iter()
            .skip(page * 25)
            .take(25)
            .map(|b| {
                let cells = (0..COLUMNS.len())
                    .map(|i| {
                        if i == 0 {
                            b.title.clone()
                        } else {
                            text(i, b.value(i, least))
                        }
                    })
                    .collect::<Vec<_>>();
                json!({"cells":cells,"patch":{"open":format!("{to}:{}",b.id),"page":0}})
            })
            .collect::<Vec<_>>();
        rows.push(json!({"table":{"columns":columns,"rows":lines},"anchor":"list"}));
        if shown.len() > 25 {
            let mut b = vec![];
            if page > 0 {
                b.push(button("Previous", json!({"page":page-1}), false))
            }
            if page * 25 + 25 < shown.len() {
                b.push(button("Next", json!({"page":page+1}), false))
            }
            rows.push(json!({"label":format!("{} · page {} of {}",plural(shown.len(),"book"),page+1,shown.len().div_ceil(25)),"buttons":b}))
        }
        rows.push(line("Open a book to see the words behind its numbers."));
    }
    let mut notes = vec![];
    if !short.is_empty() {
        notes.push(format!(
            "{} with less reading time not shown",
            plural(short.len(), "book")
        ))
    }
    if all.loose > 0 {
        notes.push(format!(
            "{} of {} have no recorded meeting, lookup or card, so no book gets them",
            count(all.loose as u64),
            plural(all.gains, "new word")
        ))
    }
    notes.push("New words are those you marked or Anki confirmed. Each counts once, shared among the books that showed it to you before. A book that you read earlier can have prepared words that you confirmed later".into());
    rows.push(line(format!("{}.", notes.join(".\n"))));
    Ok(match compare {
        Some(a) => detail(
            "Learning by book",
            "Choose a second book".into(),
            &format!("To compare with {}", a.title),
            vec![],
            Some(&a.id),
        ),
        None => board(x, first, &all.books, least),
    })
}
#[cfg(test)]
mod tests;

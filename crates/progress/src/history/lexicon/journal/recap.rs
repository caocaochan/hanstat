//! One month or one year in numbers, private to this device.
//!
//! **Comparison.** A period that is still running is compared with as many days
//! of the one before, never with all of it. A measure whose record starts inside
//! the earlier period is not compared, and a note says so.
//!
//! **Pace** is compared only between silent sessions with a similar share of
//! known words, because harder books are read more slowly.
use super::*;
use reading::{Data, Mode, Session, Sum};
mod image;

const SHOWN: usize = 24;
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct Period {
    pub year: bool,
    pub from: i32,
    /// The last day of the calendar period.
    pub to: i32,
    /// The last day that has happened.
    pub until: i32,
    /// The same number of days of the period before.
    pub before: (i32, i32),
}
impl Period {
    pub fn at(year: bool, day: i32, today: i32) -> Self {
        let kind = if year { "Year" } else { "Month" };
        let (from, to) = time::period(kind, day.min(today));
        let until = to.min(today);
        let (a, b) = time::period(kind, from - 1);
        let end = if until == to {
            b
        } else {
            (a + until - from).min(b)
        };
        Self {
            year,
            from,
            to,
            until,
            before: (a, end),
        }
    }
    pub fn running(&self) -> bool {
        self.until < self.to
    }
    pub fn name(&self) -> String {
        if self.year {
            year(self.from).to_string()
        } else {
            month_name(self.from)
        }
    }
}
/// The report of a period. The same history always gives the same report.
#[derive(Debug, Default, PartialEq)]
pub(super) struct Report {
    pub read: Read,
    pub days: usize,
    pub goal_days: usize,
    /// Current book ids with their time, longest first.
    pub books: Vec<(String, i64)>,
    pub finished: Vec<usize>,
    /// Totals, and the change against the earlier period when it is comparable.
    pub totals: Vec<(Measure, i64, Option<i64>)>,
    /// Coverage band, pace before and now.
    pub pace: Option<(usize, f64, f64)>,
    pub authors: Vec<(String, i64)>,
    pub genres: Vec<(String, i64)>,
    /// The book and its unknown words per 1,000 at the start.
    pub hardest: Option<(usize, f64)>,
    /// New words by how often they were met in the period.
    pub met: Vec<(String, i64)>,
    pub looked: Vec<(String, i64)>,
    pub notes: Vec<String>,
}
fn top(v: Map<String, i64>, most: usize) -> Vec<(String, i64)> {
    let mut v = v.into_iter().filter(|x| x.1 > 0).collect::<Vec<_>>();
    v.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    v.truncate(most);
    v
}
pub(super) fn report(x: &Ctx, s: &Shelf, f: &Facts, data: &Data, p: Period) -> Result<Report> {
    let mut r = Report::default();
    for (_, n) in f.days.range(p.from..=p.until) {
        r.read.add(*n);
        r.days += 1
    }
    r.goal_days = (p.from..=p.until).filter(|d| f.goal_met(*d)).count();
    let mut books = Map::new();
    let (mut authors, mut genres) = (Map::new(), Map::new());
    let mut gone = 0;
    for (id, days) in &f.books {
        let ms = days
            .range(p.from..=p.until)
            .map(|d| d.1.ms + d.1.heard_ms)
            .sum::<i64>();
        if ms == 0 {
            continue;
        }
        let Some(i) = s.live(id) else {
            gone += 1;
            if title(x, s, id).is_some() {
                books.insert(id.clone(), ms);
            }
            continue;
        };
        books.insert(id.clone(), ms);
        let info = &s.books[i].info;
        for (map, name) in [(&mut authors, &info.author), (&mut genres, &info.genre)] {
            if !name.trim().is_empty() {
                *map.entry(name.trim().to_owned()).or_default() += ms
            }
        }
    }
    r.books = top(books, usize::MAX);
    r.authors = top(authors, 5);
    r.genres = top(genres, 5);
    r.finished = f
        .finished
        .range(p.from..=p.until)
        .flat_map(|d| d.1.iter().copied())
        .collect();
    let mut short = vec![];
    for (m, name) in MEASURES {
        let n = f.sum(m, p.from, p.until).0;
        let Some(first) = f.from(m) else { continue };
        // A finish and a goal are dated by themselves, so nothing is missing before the first.
        let own = matches!(m, Measure::Finished | Measure::Goals);
        let whole = first <= p.before.0 || own && f.first() <= p.before.0;
        let ends = m != Measure::Reviews || f.reviewed.is_some_and(|d| d.1 >= p.until);
        let old = whole.then(|| f.sum(m, p.before.0, p.before.1).0);
        if !ends {
            r.notes.push(format!(
                "Reviews are known until {}.",
                date(f.reviewed.map_or(p.from, |d| d.1))
            ))
        } else if own {
        } else if first > p.from {
            r.notes
                .push(format!("{name} recorded since {}.", date(first)))
        } else if !whole {
            short.push(name.to_lowercase())
        }
        if first <= p.until && (n > 0 || old.is_some_and(|o| o > 0)) {
            r.totals.push((m, n, old.filter(|_| ends)))
        }
    }
    if !short.is_empty() {
        r.notes.push(format!(
            "No comparison for {}: the period before is not fully recorded.",
            short.join(", ")
        ))
    }
    if gone > 0 {
        r.notes.push(format!(
            "{} no longer in your Library. The time counts, the cover is missing.",
            if gone == 1 {
                "1 book is".into()
            } else {
                format!("{gone} books are")
            }
        ))
    }
    // Pace, like with like.
    let part = |(a, b): (i32, i32), n: usize| {
        let all = data.sessions.iter().filter(move |s: &&Session| {
            s.out.is_none()
                && s.mode == Mode::Silent
                && (a..=b).contains(&s.day)
                && s.coverage.is_some_and(|c| reading::band(c) == n)
        });
        Sum::of(data, all, false)
    };
    r.pace = (0..reading::BANDS.len())
        .filter_map(|n| {
            let (old, new) = (part(p.before, n), part((p.from, p.until), n));
            Some((old.ms.min(new.ms), n, old.average()?, new.average()?))
        })
        .max_by_key(|v| v.0)
        .map(|v| (v.1, v.2, v.3));
    r.hardest = bests::finishes(x, s, f)?
        .iter()
        .filter(|b| (p.from..=p.until).contains(&b.day) && b.ms > 0)
        .filter_map(|b| Some((b.i, b.density?)))
        .max_by(|a, b| a.1.total_cmp(&b.1).then(b.0.cmp(&a.0)));
    // Words.
    let mut looked = Map::<&str, (String, i64)>::new();
    for l in data
        .looks
        .iter()
        .filter(|l| (p.from..=p.until).contains(&l.day))
    {
        looked
            .entry(&l.key)
            .or_insert_with(|| (l.word.clone(), 0))
            .1 += 1
    }
    r.looked = top(looked.into_values().filter(|v| v.1 > 1).collect(), 10);
    // CROSS JOIN starts from the word. SQLite would go through every text event
    // of the period for each word instead, which took 18 s for a year.
    let mut stmt = x.c.prepare(
        "SELECT coalesce(sum(json_array_length(p.offsets)),0) FROM postings p CROSS JOIN events e ON e.seq=p.event
         WHERE p.word=? AND e.lang=? AND e.kind='encounter' AND e.day BETWEEN ? AND ?
         AND EXISTS(SELECT 1 FROM native n WHERE n.session=e.session)",
    )?;
    let met_words: Vec<&String> = f
        .known
        .range(p.from..=p.until)
        .flat_map(|d| d.1)
        .take(5000)
        .collect();
    let zh_keys: Set<String> = if x.lang == "zh" {
        met_words
            .iter()
            .map(|w| hanstat_reading_core::knowledge::fold(w, true))
            .collect()
    } else {
        Set::new()
    };
    let zh_forms = known::zh_posting_forms(x.c, x.lang, &zh_keys)?;
    let mut met = Map::new();
    for w in met_words {
        let mut n = 0i64;
        let folded = (x.lang == "zh").then(|| hanstat_reading_core::knowledge::fold(w, true));
        let mut all_forms: Set<&str> = f.k.forms(w).map(String::as_str).collect();
        all_forms.insert(w.as_str());
        if let Some(ref fk) = folded
            && let Some(extra) = zh_forms.get(fk)
        {
            all_forms.extend(extra.iter().map(String::as_str));
        }
        for form in all_forms {
            n += stmt.query_row(params![form, x.lang, p.from, p.until], |r| {
                r.get::<_, i64>(0)
            })?
        }
        met.insert(w.clone(), n);
    }
    r.met = top(met, 10);
    Ok(r)
}
/// The page a total leads to.
fn chart(m: Measure, p: Period) -> Value {
    json!({"tab":"Calendar","heat_by":m.name(),"cal_zoom":if p.year{"Year"}else{"Month"},"shown":p.until,"page":0})
}
fn change(f: &Facts, m: Measure, n: i64, old: i64) -> String {
    let d = n - old;
    if d == 0 {
        return "the same as before".into();
    }
    let size = f.text(m, d.abs());
    let size = size
        .split(" finished")
        .next()
        .unwrap_or(&size)
        .split(" reached")
        .next()
        .unwrap_or_default()
        .to_owned();
    let mut t = format!("{size} {}", if d > 0 { "more" } else { "less" });
    if d < 0 && !matches!(m, Measure::Time | Measure::Listening | Measure::Volume) {
        t = format!("{size} fewer")
    }
    if old >= 10 {
        t += &format!(" ({:+.0}%)", 100. * d as f64 / old as f64)
    }
    t
}
fn words(name: &str, v: &[(String, i64)]) -> Value {
    json!({"label":name,"buttons":v.iter().map(|(w,n)|json!({"label":format!("{w} · {n}"),"word":w})).collect::<Vec<_>>()})
}
pub(super) fn show(
    x: &Ctx,
    s: &Shelf,
    f: &Facts,
    out: &mut Value,
    rows: &mut Vec<Value>,
) -> Result<()> {
    let yearly = x.text("recap_by", "Month") == "Year";
    rows.push(choices(x.v, "recap_by", &["Month", "Year"]));
    // A month that is over says more than the first days of a new one.
    let last = time::period(if yearly { "Year" } else { "Month" }, x.today).0 - 1;
    let at = if x.v["shown"].is_null() && f.days.range(..=last).next().is_some() {
        last
    } else {
        shown(x)
    };
    let p = Period::at(yearly, at, x.today);
    let zoom = |by: &str| json!({"recap_by":by,"page":0});
    out["zoom"] = json!({"in":yearly.then(||zoom("Month")),"out":(!yearly).then(||zoom("Year"))});
    let whole = Ctx { end: x.today, ..*x };
    let data = reading::load(&whole, Some(s))?;
    let r = report(&whole, s, f, &data, p)?;
    let mut marks = timeline::moments(&whole, s, f)?
        .into_iter()
        .filter(|e| (p.from..=p.until).contains(&e.day))
        .collect::<Vec<_>>();
    marks.sort_by_key(|e| e.day);
    let any = r.read.any() || r.totals.iter().any(|t| t.1 > 0);
    out["board"] = if any && x.v["card"] == true {
        boards::picture(
            x,
            f,
            p,
            r.met.is_empty() && r.looked.is_empty(),
            &image::THEMES.map(|t| t.0),
        )
    } else {
        boards::recap(x, s, f, &r, p, &data, marks.len())
    };
    rows.push(head(p.name()));
    if p.running() {
        rows.push(line(format!(
            "Preview of the first {}. It is compared with the first {} of {}.",
            plural((p.until - p.from + 1) as usize, "day"),
            plural((p.before.1 - p.before.0 + 1) as usize, "day"),
            Period::at(yearly, p.before.0, x.today).name()
        )))
    }
    rows.push(steps(x, (p.from, p.to), f.first()));
    if !r.read.any() && r.totals.iter().all(|t| t.1 == 0) {
        rows.push(line("Nothing recorded in this period."));
        rows.extend(r.notes.iter().map(line));
        return Ok(());
    }
    if r.books.is_empty() {
        rows.push(line("No book in your Library was read in this period."))
    } else if x.v["recap_all"] == true && x.v["card"] != true {
        rows.push(buttons(vec![button(
            "Fewer books",
            json!({"recap_all":null,"page":0}),
            true,
        )]));
        paginate(
            rows,
            x.v,
            r.books
                .iter()
                .map(|(id, ms)| {
                    let label = format!(
                        "{}\n{}",
                        title(x, s, id).unwrap_or_else(|| "Removed book".into()),
                        duration(*ms)
                    );
                    if s.live(id).is_some() {
                        book(id, label, vec![open(id)])
                    } else {
                        line(label)
                    }
                })
                .collect(),
        );
        return Ok(());
    } else {
        let ids = r
            .books
            .iter()
            .filter(|(id, _)| s.live(id).is_some())
            .take(SHOWN)
            .map(|b| &b.0)
            .collect::<Vec<_>>();
        let mut row = json!({"covers":ids,"label":plural(r.books.len(), "book") + " read"});
        row["buttons"] = json!([button(
            "All books",
            json!({"recap_all":true,"page":0}),
            false
        )]);
        rows.push(row)
    }
    rows.push(head("In numbers"));
    if r.read.any() {
        let mut t = format!("{} with reading", plural(r.days, "day"));
        if !f.daily.is_empty() {
            t += &format!(" · daily goal met on {}", plural(r.goal_days, "day"))
        }
        rows.push(line(t))
    }
    for &(m, n, old) in &r.totals {
        let mut t = match m {
            Measure::Time | Measure::Volume | Measure::Listening => {
                format!("{} · {}", m.name(), f.text(m, n))
            }
            _ => format!("{} · {}", m.name(), count(n as u64)),
        };
        if let Some(o) = old {
            t += &format!("\n{}", change(f, m, n, o))
        }
        let mut row = line(t);
        row["patch"] = chart(m, p);
        rows.push(row)
    }
    if let Some((b, old, new)) = r.pace {
        let unit = x.l.spec().count_unit.speed_short();
        let mut row = line(format!(
            "Pace at {} · {} {unit}\n{} {unit} before ({:+.0}%), silent reading",
            reading::BANDS[b].2,
            count(new.round() as u64),
            count(old.round() as u64),
            100. * (new / old - 1.)
        ));
        row["patch"] = json!({"tab":"Pace","end":p.until,"days":p.until-p.from+1,"page":0});
        rows.push(row)
    }
    let list = |v: &[(String, i64)]| {
        v.iter()
            .map(|(n, ms)| format!("{n} · {}", duration(*ms)))
            .collect::<Vec<_>>()
            .join("\n")
    };
    if !r.authors.is_empty() || !r.genres.is_empty() || r.hardest.is_some() {
        rows.push(head("Books"))
    }
    if let Some((i, d)) = r.hardest {
        let info = &s.books[i].info;
        rows.push(book(
            &info.id,
            format!(
                "Hardest finished book\n{}\n{d:.0} unknown words per 1,000 when you began",
                info.title
            ),
            vec![open(&info.id)],
        ))
    }
    if !r.authors.is_empty() {
        rows.push(line(format!("Most read authors\n{}", list(&r.authors))))
    }
    if !r.genres.is_empty() {
        rows.push(line(format!("Most read genres\n{}", list(&r.genres))))
    }
    if !r.met.is_empty() || !r.looked.is_empty() {
        rows.push(head("Words"));
        if !r.met.is_empty() {
            rows.push(words("New words you met most", &r.met))
        }
        if !r.looked.is_empty() {
            rows.push(words("Looked up most", &r.looked))
        }
    }
    if !marks.is_empty() {
        rows.push(head("Milestones"));
        for e in marks.iter().take(12) {
            let mut row = e.row.clone();
            row["label"] = json!(format!(
                "{} · {}",
                date(e.day),
                row["label"].as_str().unwrap_or_default()
            ));
            rows.push(row)
        }
        if marks.len() > 12 {
            rows.push(json!({"label":format!("{} more",marks.len()-12),"buttons":[button("Timeline",json!({"tab":"Timeline","shown":p.until,"line_zoom":if yearly{"Year"}else{"Month"},"page":0}),false)]}))
        }
    }
    if !r.notes.is_empty() {
        rows.push(head("What is missing"));
        rows.extend(r.notes.iter().map(line))
    }
    image::show(x, s, f, &r, p, rows);
    Ok(())
}

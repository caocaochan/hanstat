use super::*;
use reviews::{Active, Card, Review};

#[derive(Default)]
pub(super) struct Study {
    pub scoped: bool,
    pub changes: Vec<Change>,
    pub sources: Map<String, Active>,
    pub decks: Set<String>,
    pub counts: Map<i32, usize>,
    pub entries: Vec<(i32, String, String)>,
    pub activity: Vec<(i32, String, String)>,
    cards: Map<String, Track>,
    words: Map<String, Track>,
    pub refreshed: i32,
    /// Cards waiting for review when last read. `None` in older imports.
    pub due: Option<usize>,
    /// The latest scan, unseen and mature cards in it.
    pub scanned: i64,
    pub waiting: usize,
    pub mature: usize,
    /// Time spent and cards begun by day. Only for the page of reviews.
    pub spent: Map<i32, i64>,
    pub begun: Map<i32, usize>,
}
#[derive(Default)]
pub(super) struct Track {
    pub until: i32,
    pub word: String,
    pub points: Vec<(i32, u8)>,
    /// Its study began before the recorded reviews.
    pub partial: bool,
}
pub(super) const OUTCOMES: [&str; 5] = [
    "Still mature",
    "Ever mature",
    "Lapsed",
    "Recovered",
    "Learning",
];
/// Whether one of [`OUTCOMES`] holds `age` days after the first study.
pub(super) fn fate(t: &Track, age: i32, outcome: &str) -> bool {
    let end = t.points[0].0 + age;
    let (mut ever, mut lapse, mut recovered, mut still) = (false, false, false, false);
    for &(_, n) in t.points.iter().take_while(|x| x.0 <= end) {
        still = n == 3;
        ever |= still;
        lapse |= ever && !still;
        recovered |= lapse && still;
    }
    match outcome {
        "Still mature" => still,
        "Lapsed" => lapse,
        "Recovered" => recovered,
        "Learning" => !ever,
        _ => ever,
    }
}
fn status(n: u8) -> &'static str {
    match n {
        3 => "Mature",
        2 => "Young",
        1 => "Learning",
        _ => "New",
    }
}
pub(super) fn next(r: &Review) -> u8 {
    if r.rating == 1 || r.interval <= 0 {
        1
    } else if r.interval >= 21 {
        3
    } else {
        2
    }
}
pub(super) fn selected(c: &Card, v: &Value) -> bool {
    v["deck"]
        .as_str()
        .is_none_or(|d| d.is_empty() || c.deck == d)
}
impl Study {
    /// The collections to look at, once there are several.
    pub fn collections(&self, v: &Value) -> Value {
        let now = field(v, "source", "");
        let pick = |label: &str, id: &str| {
            button(label, json!({"source":id,"deck":"","page":0}), id == now)
        };
        let mut b = vec![pick("All collections", "")];
        if self.sources.len() > 1 {
            b.extend(
                self.sources
                    .iter()
                    .map(|(id, a)| pick(&anki::name(&a.batch), id)),
            )
        }
        json!({"buttons":b})
    }
    /// The decks to look at, once there are several.
    pub fn deck_choice(&self, v: &Value) -> Value {
        let now = field(v, "deck", "");
        let pick = |label: &str, id: &str| button(label, json!({"deck":id,"page":0}), id == now);
        let mut b = vec![pick("All decks", "")];
        if self.decks.len() > 1 {
            b.extend(self.decks.iter().map(|d| pick(d, d)))
        }
        json!({"buttons":b})
    }
    pub fn load(c: &Connection, lang: &str, today: i32, v: &Value) -> Result<Self> {
        let mut s = Self {
            sources: reviews::active(c, lang)?,
            scoped: !field(v, "deck", "").is_empty() || !field(v, "source", "").is_empty(),
            ..Default::default()
        };
        let tab = field(v, "tab", "Vocabulary");
        let detailed = v["word"].as_str().is_some_and(|x| !x.is_empty());
        // Whole tracks are only drawn there, and are most of the work.
        let tracking = tab == "Cohorts" || detailed;
        let mut until = Map::<&str, i32>::new();
        if tab == "Import" {
            return Ok(s);
        }
        let mut events = vec![];
        // Deduplicate cards present in both Anki and 夜读 (same `guid`) across
        // sources so waiting/mature/due counts and totals count each card once.
        // Sort newest scan first (preferring 夜读 Review on tie) so fresher
        // schedules never lose to an older source based on hash ordering.
        let mut ordered: Vec<(&String, &Active)> = s.sources.iter().collect();
        ordered.sort_by(|(id_a, a), (id_b, b)| {
            b.batch
                .scanned
                .cmp(&a.batch.scanned)
                .then_with(|| {
                    (b.batch.source_name.as_deref() == Some("夜读 Review"))
                        .cmp(&(a.batch.source_name.as_deref() == Some("夜读 Review")))
                })
                .then_with(|| id_a.cmp(id_b))
        });
        let mut seen_guids = Set::<&str>::new();
        let mut seen_reviews = Set::<(String, i64)>::new();
        for (id, a) in ordered {
            if v["source"]
                .as_str()
                .is_some_and(|x| !x.is_empty() && x != id)
            {
                continue;
            }
            let b = &a.batch;
            let sday = a.scanned_day;
            s.refreshed = s.refreshed.max(sday);
            s.scanned = s.scanned.max(b.scanned);
            until.insert(id, sday);
            let mut cards = Map::new();
            for card in &b.cards {
                s.decks.insert(card.deck.clone());
                if selected(card, v) && (b.suspended || !card.suspended) {
                    cards.insert(card.id, card);
                    let fresh_card = card
                        .guid
                        .as_deref()
                        .filter(|g| !g.is_empty())
                        .is_none_or(|g| seen_guids.insert(g));
                    if fresh_card {
                        s.waiting += usize::from(card.status == "New" && !card.suspended);
                        s.mature += usize::from(card.status == "Mature");
                        if let Some(d) = card.due.filter(|_| !card.suspended) {
                            *s.due.get_or_insert(0) +=
                                usize::from(card.status != "New" && d <= sday)
                        }
                    }
                }
            }
            for r in &b.reviews {
                if r.day <= today
                    && let Some(&card) = cards.get(&r.card)
                {
                    if let Some(g) = card.guid.as_deref().filter(|g| !g.is_empty())
                        && !seen_reviews.insert((g.to_owned(), r.id))
                    {
                        continue;
                    }
                    events.push((r.id, id, card, Some(r), r.day));
                }
            }
            if sday <= today {
                for card in cards.values() {
                    events.push((b.scanned, id, *card, None, sday));
                }
            }
        }
        events.sort_by_key(|e| e.0);
        #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
        enum CardKey<'a> {
            Guid(&'a str),
            Local(&'a str, i64),
        }
        let mut states = Map::<&str, Map<CardKey<'_>, u8>>::new();
        let mut success = Set::new();
        let mut begun = Map::<CardKey<'_>, bool>::new();
        for (at, id, card, review, day) in events {
            let key = match card.guid.as_deref().filter(|g| !g.is_empty()) {
                Some(g) => CardKey::Guid(g),
                None => CardKey::Local(id.as_str(), card.id),
            };
            let mut partial = false;
            let n = if let Some(r) = review {
                let manual = r.rating == 0 || r.kind >= 4;
                if (tab == "Anki Today" && day == num(v, "end", today).min(today)) || detailed {
                    let diff = r
                        .anki_day
                        .filter(|&d| d != day)
                        .map(|d| format!(" · Anki {}", date(d)))
                        .unwrap_or_default();
                    let kind = if manual {
                        "Scheduling"
                    } else if r.kind == 3 {
                        "Filtered"
                    } else {
                        "Review"
                    };

                    s.activity.push((
                        day,
                        format!(
                            "{} · {} · {kind} {} · {}s{diff}",
                            date(day),
                            card.deck,
                            r.rating,
                            r.duration / 1000
                        ),
                        card.words.keys().next().cloned().unwrap_or_default(),
                    ));
                    if detailed && let Some((_, label, _)) = s.activity.last() {
                        for word in card.words.keys() {
                            s.entries.push((day, label.clone(), word.clone()));
                        }
                    }
                }
                if manual {
                    continue;
                }
                *s.counts.entry(day).or_default() += 1;
                if tab == "Anki Today" {
                    *s.spent.entry(day).or_default() += i64::from(r.duration);
                    if begun.insert(key, true).is_none() && r.kind == 0 && r.previous <= 0 {
                        *s.begun.entry(day).or_default() += 1
                    }
                    continue;
                }
                let n = next(r);
                partial = *begun.entry(key).or_insert(r.previous > 0 || r.kind != 0);
                if tracking {
                    let track_id = match key {
                        CardKey::Guid(g) => format!("guid:{g}"),
                        CardKey::Local(src, cid) => format!("{src}:{cid}"),
                    };
                    let t = s.cards.entry(track_id).or_default();
                    if t.points.is_empty() {
                        t.partial = partial;
                        t.word = card.words.keys().next().cloned().unwrap_or_default();
                    }
                    t.until = t.until.max(until[id.as_str()]);
                    t.points.push((day, n));
                }
                n
            } else {
                match card.status.as_str() {
                    "Mature" => 3,
                    "Young" => 2,
                    "Learning" => 1,
                    _ => 0,
                }
            };
            for (w, form) in &card.words {
                let map = states.entry(w).or_default();
                let old = map.values().copied().max();
                map.insert(key, n);
                let best = *map.values().max().unwrap();
                if tracking && review.is_some() {
                    let t = s.words.entry(w.clone()).or_default();
                    if t.points.is_empty() {
                        t.partial = partial;
                        t.word = w.clone();
                    }
                    let until = until[id.as_str()];
                    t.until = if t.until == 0 {
                        until
                    } else {
                        t.until.min(until)
                    };
                    t.points.push((day, best));
                }
                if detailed && review.is_some() && old != Some(best) {
                    let t = &s.words[w];
                    let label = if t.points.len() == 1 {
                        "First observed study"
                    } else if best == 3 && t.points[..t.points.len() - 1].iter().any(|x| x.1 == 3) {
                        "Recovery"
                    } else if best == 3 {
                        "First observed maturity"
                    } else if old == Some(3) {
                        "Maturity lost"
                    } else {
                        ""
                    };
                    if !label.is_empty() {
                        s.entries.push((
                            day,
                            format!("{} · {label} · {form}", date(day)),
                            w.clone(),
                        ))
                    }
                }
                let first = review.is_some_and(|r| r.rating > 1) && success.insert(w);
                if old == Some(best) && !first {
                    continue;
                }
                let reason = if review.is_none() {
                    "Current card snapshot"
                } else if partial && old.is_none() {
                    "Partial history"
                } else {
                    ""
                };
                s.changes.push(Change {
                    day,
                    at,
                    source: "review:interval".into(),
                    word: w.clone(),
                    form: form.clone(),
                    status: status(best).into(),
                    reason: reason.into(),
                });
                if detailed && first {
                    s.entries.push((
                        day,
                        format!("{} · first observed success · {form}", date(day)),
                        w.clone(),
                    ))
                }
            }
        }
        Ok(s)
    }
    pub fn tracks(&self, cards: bool) -> impl Iterator<Item = &Track> {
        if cards { &self.cards } else { &self.words }.values()
    }
    pub fn cohorts(
        &self,
        c: &Connection,
        lang: &str,
        v: &Value,
        today: i32,
        rows: &mut Vec<Value>,
    ) -> Result<()> {
        rows.push(choices(v, "scope", &["Words", "Cards"]));
        let tracks = if v["scope"] == "Cards" {
            &self.cards
        } else {
            &self.words
        };
        let mut months = Map::<String, Vec<&Track>>::new();
        let mut gaps = 0;
        for t in tracks.values() {
            if t.partial {
                gaps += 1;
                continue;
            }
            months
                .entry(date(t.points[0].0)[..7].into())
                .or_default()
                .push(t);
        }
        rows.push(line(format!("First study · {gaps} incomplete starts excluded. Each column includes only members old enough at last refresh. Interval reconstruction.")));
        let mut notes = Map::<String, Set<String>>::new();
        let mut stmt=c.prepare("SELECT day,json_extract(payload,'$.extra.after') FROM events WHERE lang=? AND kind='goal' AND day<=?")?;
        for r in stmt.query_map(params![lang, today], |r| {
            Ok((r.get::<_, i32>(0)?, r.get::<_, String>(1)?))
        })? {
            let (d, raw) = r?;
            if let Ok(o) = serde_json::from_str::<Value>(&raw)
                && matches!(o["action"].as_str(), Some("edit" | "pause" | "resume"))
            {
                notes
                    .entry(date(d)[..7].into())
                    .or_default()
                    .insert(format!(
                        "{} goal {}",
                        date(d),
                        o["action"].as_str().unwrap()
                    ));
            }
        }
        let mut items = vec![];
        rows.push(choices(v, "outcome", &OUTCOMES));
        let outcome = field(v, "outcome", OUTCOMES[0]);
        let mut selected = false;
        for (month, group) in months.iter().rev() {
            let mut cells = vec![];
            for age in [7, 30, 90] {
                let mut denom = 0;
                let mut hits = 0;
                let on = v["month"] == *month && v["age"] == age;
                selected |= on;
                for t in group {
                    let end = t.points[0].0 + age;
                    if end > today.min(t.until) {
                        continue;
                    }
                    denom += 1;
                    if fate(t, age, outcome) {
                        hits += 1;
                        if on {
                            items.push(item(
                                format!("{} · {}", t.word, date(t.points[0].0)),
                                &t.word,
                            ))
                        }
                    }
                }
                let count = if denom == 0 {
                    "—".to_string()
                } else {
                    format!("{hits}/{denom}")
                };
                cells.push(button(
                    format!("{age}d {count}"),
                    json!({"month":month,"age":age,"page":0}),
                    on,
                ))
            }
            let note = notes
                .get(month)
                .map(|a| {
                    format!(
                        " · {} (context only)",
                        a.iter().cloned().collect::<Vec<_>>().join(", ")
                    )
                })
                .unwrap_or_default();
            rows.push(json!({"label":format!("{month} · {}{note}",group.len()),"buttons":cells}))
        }
        if selected {
            paginate(rows, v, items)
        }
        Ok(())
    }
}

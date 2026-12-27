//! Normalized interchange v1. Never transmit note fields, collection paths or raw card data.
//! Receipt of a commit alone cannot activate a partially synchronized snapshot.
use super::*;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Card {
    pub id: i64,
    pub note: i64,
    pub deck: String,
    pub words: BTreeMap<String, String>,
    pub status: String,
    pub suspended: bool,
    pub filtered: bool,
    /// The scheduled day. Absent for a new card, and when the source has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub due: Option<i32>,
    /// Stable cross-source card identity (`<note.guid>:<card.ord>`) so a card
    /// present in both Anki and 夜读 counts once in forecasts and totals.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub guid: Option<String>,
}
/// Daily limits of one selected deck. `None` is unknown, never zero.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Limit {
    pub deck: String,
    pub new: Option<u32>,
    pub reviews: Option<u32>,
}
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Review {
    pub id: i64,
    pub card: i64,
    pub rating: u8,
    pub interval: i32,
    pub previous: i32,
    pub kind: u8,
    pub duration: u32,
    pub day: i32,
    pub anki_day: Option<i32>,
}
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Batch {
    pub version: u8,
    pub lang: String,
    pub identity: String,
    pub fingerprint: String,
    pub scanned: i64,
    pub threshold: Option<f64>,
    pub suspended: bool,
    pub cards: Vec<Card>,
    pub reviews: Vec<Review>,
    /// Empty when the source supplies no deck limits.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub limits: Vec<Limit>,
    /// Optional human-readable source name (e.g. `"夜读 Review"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_name: Option<String>,
}
/// Local-only restart state. It contains normalized rows and stable IDs, never
/// note fields. No feed entry exists until the user accepts a complete batch.
#[derive(Default, Serialize, Deserialize)]
pub struct Cursor {
    pub hash: String,
    pub cards: Vec<Card>,
    pub reviews: Vec<Review>,
    pub last_card: i64,
    pub last_review: i64,
    pub done: usize,
}
impl Store {
    pub fn resume_reviews(&self, lang: &str, hash: String) -> Result<Cursor> {
        if meta(&self.0, "paused")? == "1" {
            return Err("Resume Progress recording first".into());
        }
        let k = format!("review_cursor:{lang}");
        let raw = meta(&self.0, &k)?;
        if let Ok(cursor) = serde_json::from_str::<Cursor>(&raw)
            && cursor.hash == hash
        {
            return Ok(cursor);
        }
        if !raw.is_empty() {
            self.0.execute("DELETE FROM meta WHERE key=?", [k])?;
        }
        Ok(Cursor {
            hash,
            ..Default::default()
        })
    }
    pub fn checkpoint_reviews(&mut self, lang: &str, cursor: &Cursor) -> Result<()> {
        let raw = serde_json::to_string(cursor)?;
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        if meta(&tx, "paused")? == "1" {
            return Err("Progress recording paused".into());
        }
        set(&tx, &format!("review_cursor:{lang}"), raw)?;
        tx.commit()?;
        Ok(())
    }
}

impl Batch {
    pub fn validate(&self, lang: &str) -> Result<()> {
        if self.version == 1 && self.lang != lang {
            return Err(
                "This file has the reviews of another language. Choose that language first.".into(),
            );
        }
        let hash = |s: &str| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit());
        if self.version != 1
            || self.lang != lang
            || !hash(&self.identity)
            || !hash(&self.fingerprint)
            || !(1..=253402300799999).contains(&self.scanned)
            || self.threshold.is_some_and(|x| !x.is_finite() || x <= 0.)
        {
            return Err("Invalid review snapshot version, language or identity".into());
        }
        let mut ids = BTreeSet::new();
        for card in &self.cards {
            if card.id <= 0
                || card.note <= 0
                || !ids.insert(card.id)
                || card.deck.len() > 512
                || card.due.is_some_and(|d| !(-25567..=2932896).contains(&d))
                || card.guid.as_ref().is_some_and(|g| g.len() > 256)
                || !matches!(
                    card.status.as_str(),
                    "New" | "Learning" | "Young" | "Mature"
                )
                || card
                    .words
                    .iter()
                    .any(|(k, v)| k.is_empty() || k.len() > 4096 || v.len() > 4096)
            {
                return Err("Invalid or duplicate study card".into());
            }
        }
        let mut decks = BTreeSet::new();
        if self
            .limits
            .iter()
            .any(|l| l.deck.len() > 512 || !decks.insert(&l.deck))
        {
            return Err("Invalid or duplicate deck limit".into());
        }
        let mut last = 0;
        for r in &self.reviews {
            if r.id <= last
                || r.id > 253402300799999
                || !ids.contains(&r.card)
                || r.rating > 4
                || (i64::from(r.day) - r.id / 86400000).abs() > 2
                || r.anki_day
                    .is_some_and(|d| (d as i64 - r.day as i64).abs() > 3)
            {
                return Err("Invalid, unsorted or orphaned review".into());
            }
            last = r.id;
        }
        Ok(())
    }
    pub fn summary(&self) -> Value {
        let decks = self.cards.iter().map(|x| &x.deck).collect::<BTreeSet<_>>();
        let notes = self.cards.iter().map(|x| x.note).collect::<BTreeSet<_>>();
        let words = self
            .cards
            .iter()
            .flat_map(|x| x.words.keys())
            .collect::<BTreeSet<_>>();
        json!({"identity":self.identity,"scanned":self.scanned,"notes":notes.len(),"cards":self.cards.len(),
            "suspended":self.cards.iter().filter(|x|x.suspended).count(),"words":words.len(),"decks":decks,
            "reviews":self.reviews.len(),"first":self.reviews.first().map(|r|r.day),"last":self.reviews.last().map(|r|r.day),"threshold":self.threshold})
    }
}
pub(super) struct Active {
    pub batch: std::sync::Arc<Batch>,
    pub key: String,
    /// Local study day corresponding to `batch.scanned`.
    pub scanned_day: i32,
}
/// Decoded batches by content hash and refresh time. A long log takes much
/// longer to decode than to use, and every page and goal reads it.
#[cfg(target_os = "android")]
const DECODED_CAP: usize = 1;
#[cfg(not(target_os = "android"))]
const DECODED_CAP: usize = 4;
static DECODED: std::sync::Mutex<Vec<(String, i64, std::sync::Arc<Batch>)>> =
    std::sync::Mutex::new(Vec::new());
pub(super) fn trim_memory() {
    DECODED.lock().unwrap_or_else(|e| e.into_inner()).clear();
}
fn decode(
    f: &str,
    at: i64,
    lang: &str,
    id: &str,
    body: impl FnOnce() -> Result<String>,
) -> Result<Option<std::sync::Arc<Batch>>> {
    let mut kept = DECODED.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(i) = kept
        .iter()
        .position(|k| k.0 == f && k.1 == at && k.2.lang == lang)
    {
        let hit = kept.remove(i);
        let batch = hit.2.clone();
        kept.push(hit);
        return Ok(Some(batch).filter(|b| b.identity == id));
    }
    let body = body()?;
    if digest(&body) != f {
        return Ok(None);
    }
    let Ok(mut batch) = serde_json::from_str::<Batch>(&body) else {
        return Ok(None);
    };
    if batch.identity != id || batch.validate(lang).is_err() {
        return Ok(None);
    }
    batch.scanned = batch.scanned.max(at);
    let batch = std::sync::Arc::new(batch);
    while kept.len() >= DECODED_CAP {
        kept.remove(0);
    }
    kept.push((f.to_owned(), at, batch.clone()));
    Ok(Some(batch))
}
pub(super) fn active(c: &Connection, lang: &str) -> Result<BTreeMap<String, Active>> {
    let mut stmt = c.prepare(&format!(
        "SELECT payload FROM events WHERE {} ORDER BY at_ms DESC,origin DESC,id DESC",
        rare("'review_commit','review_undo','review_refresh'")
    ))?;
    let mut undone = BTreeSet::new();
    let mut out = BTreeMap::new();
    let facts = stmt
        .query_map([lang], |r| r.get::<_, String>(0))?
        .map(|s| Ok(serde_json::from_str::<events::Fact>(&s?)?))
        .collect::<Result<Vec<_>>>()?;
    let mut refresh = BTreeMap::<String, (i64, i32, i32)>::new();
    for f in &facts {
        if f.kind == "review_refresh"
            && let Ok(at) = f.extra.after.parse::<i64>()
            && (1..=253402300799999).contains(&at)
        {
            let entry = refresh
                .entry(f.extra.occurrence.clone())
                .or_insert((0, f.offset, f.hour));
            if at >= entry.0 {
                *entry = (at, f.offset, f.hour);
            }
        }
        if f.kind == "review_undo" {
            undone.insert(f.extra.occurrence.clone());
        }
    }
    let mut pages=c.prepare("SELECT payload FROM events WHERE origin=? AND lang=? AND kind='review_page' AND id>=? AND id<? ORDER BY id")?;
    let mut whole=c.prepare("SELECT count(*) FROM events WHERE origin=? AND lang=? AND kind='review_page' AND id>=? AND id<?")?;
    for f in facts {
        let id = f.extra.revision;
        let key = f.extra.occurrence;
        if f.kind != "review_commit" || undone.contains(&key) || out.contains_key(&id) {
            continue;
        }
        let range = params![f.origin, lang, f.id - i64::from(f.extra.units), f.id];
        // Pages can still be on their way from another device.
        if whole.query_row(range, |r| r.get::<_, u32>(0))? < f.extra.units {
            continue;
        }
        let (at, ref_off, ref_hr) = refresh
            .get(&key)
            .copied()
            .unwrap_or((0, f.offset, f.hour));
        if let Some(batch) = decode(&f.extra.after, at, lang, &id, || {
            let mut body = String::new();
            for row in pages.query_map(range, |r| r.get::<_, String>(0))? {
                let part: events::Fact = serde_json::from_str(&row?)?;
                if part.extra.occurrence == key {
                    body.push_str(&part.extra.after)
                }
            }
            Ok(body)
        })? {
            let (off, hr) = if at >= batch.scanned {
                (ref_off, ref_hr)
            } else {
                (f.offset, f.hour)
            };
            let scanned_day = events::study_day(batch.scanned, off, hr);
            out.insert(
                id,
                Active {
                    batch,
                    key,
                    scanned_day,
                },
            );
        }
    }
    Ok(out)
}

/// Daily review counts and latest scan day up to `today`, backed by the local
/// `review_days` summary table so Calendar/Facts don't deserialize full Anki
/// `Batch` JSON into native RAM on every visit.
pub(super) fn daily_counts(
    c: &Connection,
    lang: &str,
    today: i32,
) -> Result<(BTreeMap<i32, i64>, i32)> {
    let rev = c.query_row(
        &format!(
            "SELECT count(*),coalesce(max(seq),0),coalesce(sum(seq),0) FROM events WHERE {}",
            rare("'review_commit','review_undo','review_refresh','review_page'")
        ),
        [lang],
        |r| {
            Ok(format!(
                "{}/{}/{}",
                r.get::<_, i64>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, i64>(2)?
            ))
        },
    )?;
    let prefix = format!("{rev}/{}/", meta(c, "device")?);
    let stored = meta(c, &format!("review_days_rev:{lang}"))?;
    if let Some(rest) = stored.strip_prefix(&prefix)
        && let Ok(until) = rest.parse::<i32>()
    {
        let mut out = BTreeMap::new();
        let mut stmt = c.prepare("SELECT day,n FROM review_days WHERE lang=?1 AND day<=?2")?;
        for row in stmt.query_map(params![lang, today], |r| {
            Ok((r.get::<_, i32>(0)?, r.get::<_, i64>(1)?))
        })? {
            let (d, n) = row?;
            out.insert(d, n);
        }
        return Ok((out, until));
    }
    let mut all = BTreeMap::<i32, i64>::new();
    let mut until = 0i32;
    let sources = active(c, lang)?;
    let mut ordered: Vec<_> = sources.iter().collect();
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
    let mut seen_reviews = BTreeSet::<(String, i64)>::new();
    for (_, a) in ordered {
        until = until.max(a.scanned_day);
        let cards: BTreeMap<i64, Option<&str>> = a
            .batch
            .cards
            .iter()
            .filter(|c| a.batch.suspended || !c.suspended)
            .map(|c| (c.id, c.guid.as_deref().filter(|g| !g.is_empty())))
            .collect();
        for r in a
            .batch
            .reviews
            .iter()
            .filter(|r| r.rating > 0 && r.kind < 4)
        {
            let Some(&guid) = cards.get(&r.card) else {
                continue;
            };
            if let Some(g) = guid
                && !seen_reviews.insert((g.to_owned(), r.id))
            {
                continue;
            }
            *all.entry(r.day).or_default() += 1;
        }
    }
    queue_summary(SummaryWrite::ReviewDays {
        lang: lang.to_owned(),
        rev: format!("{prefix}{until}"),
        rows: all.iter().map(|(&d, &n)| (d, n)).collect(),
    });
    all.retain(|&d, _| d <= today);
    Ok((all, until))
}

pub(super) fn command(c: &Connection, v: &Value) -> Result<Value> {
    let lang = required(v, "lang")?;
    let k = format!("review_stage:{lang}");
    let action = required(v, "action")?;
    if action == "sources" {
        let ids: Vec<String> = active(c, lang)?.into_keys().collect();
        return Ok(json!({"sources": ids}));
    }
    if action == "export" {
        let mut all = active(c, lang)?;
        let a = all
            .remove(required(v, "identity")?)
            .ok_or("Select an imported source")?;
        return Ok(json!({"file":serde_json::to_string(&*a.batch)?}));
    }
    if action == "drop_cursor" {
        c.execute(
            "DELETE FROM meta WHERE key=?",
            [format!("review_cursor:{lang}")],
        )?;
        return Ok(json!({}));
    }
    if action == "discard" {
        c.execute("DELETE FROM meta WHERE key=?", [k])?;
        return Ok(json!({}));
    }
    if meta(c, "paused")? == "1" {
        return Err("Resume Progress recording first".into());
    }
    if action == "undo" {
        let id = required(v, "identity")?;
        let a = active(c, lang)?.remove(id).ok_or("No batch")?;
        if v["batch"] != a.key {
            return Err("Batch changed, refresh before undo".into());
        }
        let mut f = events::Fact::local(c, v, &format!("anki:{id}"), "review_undo")?;
        f.extra.occurrence = a.key;
        f.insert(c, true)?;
        return Ok(json!({"undone":true}));
    }
    let raw = if action == "stage" {
        v["file"]
            .as_str()
            .ok_or("Missing Progress file")?
            .to_owned()
    } else {
        meta(c, &k)?
    };
    if raw.is_empty() && action == "preview" {
        return Ok(Value::Null);
    }
    let mut b: Batch = serde_json::from_str(&raw)
        .map_err(|_| "This is not a Progress file, or it is damaged. Nothing was changed.")?;
    b.validate(lang)?;
    let token = digest(&raw);
    if action == "stage" || action == "preview" {
        if action == "stage" {
            if v["scan"] == true {
                c.execute(
                    "DELETE FROM meta WHERE key=?",
                    [format!("review_cursor:{lang}")],
                )?;
            }
            set(c, &k, raw)?
        }
        let mut out = b.summary();
        out["token"] = json!(token);
        return Ok(out);
    }
    if action != "commit" || v["token"] != token {
        return Err("Preview this snapshot again".into());
    }
    let current = active(c, lang)?;
    let alias = format!("review_link:{lang}:{}", b.identity);
    if let Some(id) = v["link"].as_str().filter(|s| !s.is_empty()) {
        if !current.contains_key(id) {
            return Err("Unknown collection".into());
        }
        set(c, &alias, id)?;
        b.identity = id.into();
    } else if let Some(id) = current.get_key_value(&meta(c, &alias)?).map(|p| p.0) {
        b.identity = id.clone();
    }
    c.execute("DELETE FROM meta WHERE key=?", [k])?;
    if let Some(old) = current.get(&b.identity) {
        // The serialized rows are authoritative, including corrections before a cursor.
        if old.batch.cards == b.cards
            && old.batch.reviews == b.reviews
            && old.batch.threshold == b.threshold
            && old.batch.limits == b.limits
            && old.batch.suspended == b.suspended
        {
            if b.scanned > old.batch.scanned {
                let mut f =
                    events::Fact::local(c, v, &format!("anki:{}", b.identity), "review_refresh")?;
                f.extra.occurrence = old.key.clone();
                f.extra.after = b.scanned.to_string();
                f.insert(c, true)?;
            }
            return Ok(json!({"duplicate":true}));
        }
        if old.batch.scanned > b.scanned {
            return Err("Older snapshot. Undo the latest import first.".into());
        }
    }
    let mut f = events::Fact::local(c, v, &format!("anki:{}", b.identity), "review_page")?;
    f.extra.occurrence = digest(format!("{}/{}/{}", f.origin, f.id, token));
    f.extra.revision = b.identity.clone();
    let raw = serde_json::to_string(&b)?;
    let mut rest = raw.as_str();
    while !rest.is_empty() {
        let mut end = rest.len().min(24000);
        while !rest.is_char_boundary(end) {
            end -= 1
        }
        f.extra.after = rest[..end].into();
        f.insert(c, true)?;
        f.id += 1;
        f.extra.units += 1;
        rest = &rest[end..];
    }
    f.kind = "review_commit".into();
    f.extra.after = digest(&raw);
    f.insert(c, true)?;
    Ok(json!({"batch":f.extra.occurrence}))
}

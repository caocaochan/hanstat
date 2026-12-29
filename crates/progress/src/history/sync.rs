//! Immutable, category-specific pages. Keep deletion watermarks indefinitely,
//! even after all currently connected peers acknowledge a page.
use super::{events::Fact, *};

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Erase {
    category: u8,
    lang: String,
    scope: String,
    origin: String,
    through: i64,
    #[serde(default)]
    day: Option<i32>,
}
impl Erase {
    fn apply(&self, c: &Connection) -> Result<()> {
        let d = self;
        if d.origin.len() != 32
            || d.through <= 0
            || d.lang.is_empty()
            || d.lang.len() > 12
            || (!d.scope.is_empty() && d.scope.len() != 64)
        {
            return Err("Invalid deletion".into());
        }
        if let Some(day) = d.day
            && d.scope != digest(format!("day:{day}"))
        {
            return Err("Invalid day deletion".into());
        }
        let n=c.execute("INSERT INTO erasures VALUES(?,?,?,?,?) ON CONFLICT DO UPDATE SET through=excluded.through WHERE through<excluded.through",params![d.category,d.lang,d.scope,d.origin,d.through])?;
        if n == 0 {
            return Ok(());
        }
        let mut select=c.prepare("SELECT seq,payload,source,kind FROM events WHERE category=? AND lang=? AND origin=? AND id<=? AND (? IS NULL OR day=?)")?;
        let mut rows = select.query(params![
            d.category, d.lang, d.origin, d.through, d.day, d.day
        ])?;
        let mut touched_sources = std::collections::BTreeSet::<String>::new();
        while let Some(row) = rows.next()? {
            if d.scope.is_empty()
                || serde_json::from_str::<Fact>(&row.get::<_, String>(1)?)?
                    .scopes()
                    .contains(&d.scope)
            {
                let kind: String = row.get(3)?;
                if matches!(kind.as_str(), "baseline" | "change" | "normalize") {
                    touched_sources.insert(row.get(2)?);
                }
                c.prepare("DELETE FROM events WHERE seq=?")?
                    .execute([row.get::<_, i64>(0)?])?;
            }
        }
        if d.scope.is_empty() {
            if matches!(d.category, 4 | 8) {
                c.execute(
                    "DELETE FROM meta WHERE key GLOB ?",
                    [format!("stock:{}:*", d.lang)],
                )?;
                let pred = if d.category == 8 {
                    "source LIKE 'anki:%'"
                } else {
                    "source NOT LIKE 'anki:%'"
                };
                for table in ["membership", "scans", "checkpoints"] {
                    c.execute(
                        &format!("DELETE FROM {table} WHERE lang=? AND {pred}"),
                        [&d.lang],
                    )?;
                }
            }
        } else if d.day.is_some() {
            for src in &touched_sources {
                c.execute(
                    "DELETE FROM membership WHERE lang=? AND source=?",
                    params![d.lang, src],
                )?;
                c.execute(
                    "DELETE FROM scans WHERE lang=? AND source=?",
                    params![d.lang, src],
                )?;
            }
        }
        c.execute(
            "INSERT OR IGNORE INTO feed(category,lang,deletion) VALUES(?,?,?)",
            params![d.category, d.lang, serde_json::to_string(self)?],
        )?;
        Ok(())
    }
}
fn erase(c: &Connection, v: &Value) -> Result<()> {
    let lang = v["lang"].as_str().unwrap_or("");
    let scope = if let Some(word) = v["word"].as_str() {
        digest(format!("lookup:{}", events::norm_word(lang, word)))
    } else if let Some(session) = v["session"].as_str() {
        digest(format!("session:{session}"))
    } else if v["confirm"].is_string() && !lang.is_empty() {
        if v["confirm"] != queries::preview(c, v)?["token"] {
            return Err("History changed. Review the deletion again.".into());
        }
        String::new()
    } else {
        return Err("Select a language and confirm deletion".into());
    };
    if scope.is_empty() && v["before_day"].is_null() {
        c.execute(
            "DELETE FROM meta WHERE key IN (?,?)",
            [
                format!("review_stage:{lang}"),
                format!("review_cursor:{lang}"),
            ],
        )?;
        c.execute(
            "DELETE FROM meta WHERE instr(key,?)=1",
            [format!("review_link:{lang}:")],
        )?;
    }
    if let Some(day) = v["before_day"].as_i64() {
        if !scope.is_empty() {
            return Err("Invalid retention scope".into());
        }
        let mut stmt=c.prepare("SELECT category,origin,day,max(id) FROM events WHERE lang=? AND category!=1 AND day<? GROUP BY category,origin,day")?;
        let groups = stmt
            .query_map(params![lang, day], |r| {
                Ok(Erase {
                    category: r.get(0)?,
                    lang: lang.into(),
                    day: Some(r.get(2)?),
                    scope: digest(format!("day:{}", r.get::<_, i64>(2)?)),
                    origin: r.get(1)?,
                    through: r.get(3)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for d in groups {
            d.apply(c)?;
        }
        c.execute(
            "DELETE FROM meta WHERE key GLOB ? AND CAST(substr(key,?) AS INTEGER)<?",
            params![format!("stock:{lang}:*"), lang.len() as i64 + 8, day],
        )?;
        c.execute(
            "DELETE FROM checkpoints WHERE lang=? AND day<?",
            params![lang, day],
        )?;
        return Ok(());
    }
    let until = i64::MAX;
    let mut stmt=c.prepare("SELECT category,lang,origin,max(id) FROM events WHERE (?1='' OR lang=?1) AND category!=1 AND at_ms<?2 GROUP BY category,lang,origin")?;
    let groups = stmt
        .query_map(params![lang, until], |r| {
            Ok(Erase {
                category: r.get(0)?,
                lang: r.get(1)?,
                day: None,
                scope: scope.clone(),
                origin: r.get(2)?,
                through: r.get(3)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for d in groups {
        if scope.is_empty()
            || (v["word"].is_string() && d.category == 4)
            || (v["session"].is_string() && matches!(d.category, 2 | 4))
        {
            d.apply(c)?;
        }
    }
    if scope.is_empty() {
        c.execute(
            "DELETE FROM meta WHERE key GLOB ?",
            [format!("stock:{lang}:*")],
        )?;
        for table in ["membership", "scans", "checkpoints"] {
            c.execute(&format!("DELETE FROM {table} WHERE lang=?"), [lang])?;
        }
    }
    Ok(())
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Page {
    version: u8,
    capability: String,
    origin: String,
    category: u8,
    cursor: i64,
    records: Vec<String>,
    deletions: Vec<Erase>,
}
pub(super) fn page(c: &Connection, v: &Value, category: u8) -> Result<Value> {
    let lang = v["lang"].as_str().unwrap_or_default();
    let mut skip = std::collections::BTreeSet::<String>::new();
    if let Some(o) = v["skip_origin"].as_str().filter(|s| !s.is_empty()) {
        skip.insert(o.to_owned());
    }
    for o in v["skip_origins"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
    {
        if !o.is_empty() {
            skip.insert(o.to_owned());
        }
    }
    let mut p = Page {
        version: 1,
        capability: "progress".into(),
        origin: meta(c, "device")?,
        category,
        cursor: v["cursor"].as_i64().unwrap_or(0),
        records: vec![],
        deletions: vec![],
    };
    let after = p.cursor;
    let (from, to) = given(c, v["skip_origin"].as_str().unwrap_or_default(), category)?;
    let mut stmt=c.prepare_cached("SELECT f.seq,e.payload,f.deletion,e.origin FROM feed f LEFT JOIN events e ON e.seq=f.event WHERE f.category=?1 AND f.seq>?2 AND (?3='' OR f.lang=?3) AND NOT (f.seq>?4 AND f.seq<=?5) ORDER BY f.seq LIMIT 256")?;
    let mut size = 0;
    loop {
        let mut rows = stmt.query(params![category, p.cursor, lang, from, to])?;
        let mut saw = false;
        while let Some(row) = rows.next()? {
            saw = true;
            p.cursor = row.get(0)?;
            if let Some(payload) = row.get::<_, Option<String>>(1)? {
                let origin: String = row.get(3)?;
                if !skip.is_empty() && skip.contains(&origin) {
                    continue;
                }
                size += payload.len();
                p.records.push(payload)
            } else {
                let raw: String = row.get(2)?;
                let del: Erase = serde_json::from_str(&raw)?;
                if !skip.is_empty() && skip.contains(&del.origin) {
                    continue;
                }
                size += raw.len();
                p.deletions.push(del);
            }
            if size >= 128 * 1024 || p.records.len() + p.deletions.len() >= 256 {
                break;
            }
        }
        if size > 0 || !saw {
            break;
        }
    }
    if size == 0 {
        return Ok(json!({"done":true}));
    }
    let data = serde_json::to_string(&p)?;
    let entries = p.records.len() + p.deletions.len();
    let mut chunk =
        json!({"data":data,"checksum":digest(&data),"cursor":p.cursor,"entries":entries});
    // Only a page that leaves out nothing but what the receiver has made or
    // given, and is of all languages, lets it say that it has everything up to
    // the cursor.
    if v["skip_origins"].is_null() && lang.is_empty() {
        chunk["after"] = json!(after);
        chunk["mark"] = json!(mark(c, p.cursor)?);
    }
    Ok(chunk)
}
fn held_key(origin: &str, category: u8) -> String {
    format!("held:{origin}:{category}")
}
/// The last place that was given out in the feed.
fn feed_top(c: &Connection) -> Result<i64> {
    Ok(
        c.prepare_cached("SELECT seq FROM sqlite_sequence WHERE name='feed'")?
            .query_row([], |r| r.get(0))
            .optional()?
            .unwrap_or(0),
    )
}
fn given_key(origin: &str, category: u8) -> String {
    format!("given:{origin}:{category}")
}
/// The entries of this feed after the first place and up to the second came from
/// `origin`, whoever made them. So they don't go back to it.
fn given(c: &Connection, origin: &str, category: u8) -> Result<(i64, i64)> {
    let value = meta(c, &given_key(origin, category))?;
    let ends = value.split_once('-');
    Ok(ends
        .and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?)))
        .unwrap_or((0, 0)))
}
/// Entries from `origin` were added after `from`. Only the last run of them is
/// kept, as nearly all come in one.
fn give(c: &Connection, origin: &str, category: u8, from: i64) -> Result<()> {
    let to = feed_top(c)?;
    if to == from {
        return Ok(());
    }
    let (start, end) = given(c, origin, category)?;
    let others = c
        .prepare_cached("SELECT 1 FROM feed WHERE category=? AND seq>? AND seq<=?")?
        .exists(params![category, end, from])?;
    let start = if others { from } else { start };
    set(c, &given_key(origin, category), format!("{start}-{to}"))
}
/// What is at a place of the feed. An old copy of the file that was put back
/// counts on from there, and so has other entries at the same places.
fn mark(c: &Connection, seq: i64) -> Result<String> {
    let entry: Option<String> = c
        .prepare_cached("SELECT coalesce(e.payload,f.deletion) FROM feed f LEFT JOIN events e ON e.seq=f.event WHERE f.seq=?")?
        .query_row([seq], |r| r.get(0))
        .optional()?;
    Ok(entry
        .map(|e| digest(e)[..16].to_owned())
        .unwrap_or_default())
}
/// `cursor:mark`
fn held_at(value: &str) -> Option<(i64, &str)> {
    let (cursor, mark) = value.split_once(':')?;
    Some((cursor.parse().ok()?, mark))
}
/// Everything of `origin`'s feed up to `cursor` is here, if it was up to `after`.
/// One that begins again at 0 has another feed than before, or none of the old marks.
fn hold(
    c: &Connection,
    origin: &str,
    category: u8,
    after: i64,
    cursor: i64,
    mark: &str,
) -> Result<()> {
    let key = held_key(origin, category);
    let value = meta(c, &key)?;
    let held = held_at(&value).map_or(0, |(n, _)| n);
    if after == 0 || (after <= held && cursor > held) {
        set(c, &key, format!("{cursor}:{mark}"))?;
    }
    Ok(())
}
/// How far this device has the history of each other one, for the sender to go
/// on from. A restored or renewed history has a new name, so it starts anew.
fn held(c: &Connection) -> Result<Value> {
    let mut at =
        std::collections::BTreeMap::<String, std::collections::BTreeMap<String, String>>::new();
    let mut stmt = c.prepare("SELECT key,value FROM meta WHERE key GLOB 'held:*'")?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let (key, value): (String, String) = (row.get(0)?, row.get(1)?);
        let mut parts = key.split(':').skip(1);
        if let (Some(origin), Some(category)) = (parts.next(), parts.next()) {
            at.entry(origin.into())
                .or_default()
                .insert(category.into(), value);
        }
    }
    Ok(json!({"device":meta(c,"device")?,"at":at}))
}
/// Where to go on for a device that says what it has, and how many entries that
/// makes. `held` comes from it, and is null for an older version.
fn resume(c: &Connection, v: &Value) -> Result<Value> {
    let me = meta(c, "device")?;
    let peer = v["held"]["device"].as_str().unwrap_or_default();
    let mask = v["mask"].as_i64().unwrap_or(15);
    let mut total = 0;
    let mut cursor = serde_json::Map::new();
    for category in ["1", "2", "4", "8"] {
        // If something else is there now, or nothing, everything goes again.
        let n = match v["held"]["at"][&me][category].as_str().and_then(held_at) {
            Some((n, was)) if !was.is_empty() && mark(c, n)? == was => n,
            _ => 0,
        };
        cursor.insert(category.into(), n.into());
        let number: u8 = category.parse()?;
        if mask & i64::from(number) != 0 {
            let (from, to) = given(c, peer, number)?;
            total += c
                .prepare_cached("SELECT count(*) FROM feed f LEFT JOIN events e ON e.seq=f.event WHERE f.category=? AND f.seq>?
 AND NOT (f.seq>? AND f.seq<=?) AND coalesce(e.origin,json_extract(f.deletion,'$.origin'))!=?")?
                .query_row(params![number, n, from, to, peer], |r| r.get::<_, i64>(0))?;
        }
    }
    Ok(json!({"cursor":cursor,"total":total}))
}
/// How far apart the two halves of a rapid false change can be.
const FALSE_CHANGE_MS: i64 = 10_000;
/// How far apart a whole-source empty wipe and its reload can be during a slow
/// startup on a phone or e-reader.
const EMPTY_WIPE_MS: i64 = 120_000;
/// Bump when `tidy` learns to clean a new class of false entries, so databases
/// that already finished an earlier pass re-scan once from the start.
const TIDY_VERSION: &str = "2";

/// Content digests of empty `groups` payloads written by `events::scan_one`.
fn empty_group_hashes() -> &'static [String; 4] {
    static HASHES: std::sync::OnceLock<[String; 4]> = std::sync::OnceLock::new();
    HASHES.get_or_init(|| {
        [
            json!([]),
            json!([{"status":"Listed","words":[]},{"status":"Unknown","words":[]}]),
            json!([{"status":"Listed","words":[]}]),
            json!([{"status":"Excluded","words":[]}]),
        ]
        .map(|v| digest(serde_json::to_vec(&v).unwrap_or_default()))
    })
}

fn is_empty_revision(rev: &str) -> bool {
    rev.rsplit_once(':')
        .is_some_and(|(_, hash)| empty_group_hashes().iter().any(|h| h == hash))
}

fn source_family(source: &str) -> &str {
    if source.starts_with("anki:") || source == "anki" {
        "anki"
    } else if let Some((head, _)) = source.split_once('/') {
        head
    } else {
        source
    }
}

/// Whether `(origin, at_ms)` is a simultaneous empty-source startup wipe:
/// either two or more distinct source families (`manual`, `levels`, `lists`,
/// `books`, `across`, `taken_back`, `anki`) were wiped to empty at that exact
/// millisecond, or `manual`/`across` had more than one word wiped to empty at
/// once. Neither can happen through normal user edits.
fn is_startup_wipe(c: &Connection, origin: &str, day: i32, at_ms: i64) -> Result<bool> {
    let key = format!("wipe:{origin}:{at_ms}");
    if meta(c, &key)? == "1" {
        return Ok(true);
    }
    let langs: Vec<String> = c
        .prepare_cached("SELECT DISTINCT lang FROM sources WHERE origin=?")?
        .query_map([origin], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let mut families = std::collections::BTreeSet::<String>::new();
    let mut multi_bulk = false;
    let mut asc = c.prepare_cached(
        "SELECT source,json_extract(payload,'$.extra.after'),json_extract(payload,'$.extra.revision')
         FROM events INDEXED BY by_lang_kind_day_at
         WHERE lang=?1 AND kind=?2 AND day=?3 AND at_ms=?4 AND origin=?5
         ORDER BY id ASC LIMIT 2",
    )?;
    let mut desc = c.prepare_cached(
        "SELECT source,json_extract(payload,'$.extra.after'),json_extract(payload,'$.extra.revision')
         FROM events INDEXED BY by_lang_kind_day_at
         WHERE lang=?1 AND kind=?2 AND day=?3 AND at_ms=?4 AND origin=?5
         ORDER BY id DESC LIMIT 2",
    )?;
    'scan: for lang in &langs {
        for kind in ["change", "normalize"] {
            for stmt in [&mut asc, &mut desc] {
                let rows: Vec<(String, Option<String>, Option<String>)> = stmt
                    .query_map(params![lang, kind, day, at_ms, origin], |r| {
                        Ok((r.get(0)?, r.get(1)?, r.get(2)?))
                    })?
                    .collect::<rusqlite::Result<_>>()?;
                let mut bulk_rows = 0usize;
                for (source, after, rev) in rows {
                    if after.as_deref() == Some("") && rev.as_deref().is_some_and(is_empty_revision)
                    {
                        let fam = source_family(&source);
                        families.insert(fam.to_owned());
                        if matches!(fam, "manual" | "across") {
                            bulk_rows += 1;
                        }
                    }
                }
                if bulk_rows >= 2 {
                    multi_bulk = true;
                }
                if families.len() >= 2 || multi_bulk {
                    break 'scan;
                }
            }
        }
    }
    if families.len() >= 2 || multi_bulk {
        set(c, &key, "1")?;
        return Ok(true);
    }
    Ok(false)
}

/// Until 2026.12.28.01 the phone could record its word lists and AnkiDroid
/// snapshot before they were loaded: every word as gone, and moments later
/// (or at the next start if closed in between) as back. Such a pair says
/// nothing, but there were 50,000+ entries of them for each such start.
/// Removes matching cancelling pairs in small batches and tells if there are
/// `more`. It goes on from where it was, as an older version of another device
/// can send them again.
fn tidy(c: &Connection) -> Result<Value> {
    const BATCH: i64 = 4096;
    let from = if meta(c, "tidy_version")? == TIDY_VERSION {
        meta(c, "tidied")?.parse::<i64>().unwrap_or(0)
    } else {
        set(c, "tidy_version", TIDY_VERSION)?;
        set(c, "tidied", 0)?;
        0
    };
    let newest: i64 = c.query_row("SELECT coalesce(max(seq),0) FROM events", [], |r| r.get(0))?;
    if from >= newest {
        return Ok(json!({"more":false,"removed":0,"percent":100}));
    }
    let end: i64 = c.query_row(
        "SELECT max(seq) FROM (SELECT seq FROM events WHERE seq>? ORDER BY seq LIMIT ?)",
        [from, BATCH],
        |r| r.get(0),
    )?;
    // By the few entries of a word: SQLite would walk back through all of the device.
    type Candidate = (i64, i64, String, i64, String, i32, i64, String, String);
    let candidates: Vec<Candidate> = c
        .prepare_cached(
            "SELECT b.seq,b.at_ms,b.kind,g.seq,g.origin,g.day,g.at_ms,g.kind,
  coalesce(json_extract(g.payload,'$.extra.revision'),'')
 FROM events b
 JOIN events g ON g.seq=(
  SELECT g2.seq FROM events g2 INDEXED BY by_word
  WHERE g2.lang=b.lang AND g2.word=b.word AND g2.at_ms BETWEEN 0 AND b.at_ms
   AND g2.origin=b.origin AND g2.source=b.source AND g2.id<b.id
   AND g2.kind IN ('baseline','change','normalize')
  ORDER BY g2.id DESC LIMIT 1)
 WHERE b.seq>?1 AND b.seq<=?2 AND b.category IN (4,8) AND b.kind IN ('change','normalize') AND b.word!=''
  AND json_extract(b.payload,'$.extra.before')='' AND json_extract(b.payload,'$.extra.after')!=''
  AND json_extract(g.payload,'$.extra.after')=''
  AND json_extract(g.payload,'$.extra.before')=json_extract(b.payload,'$.extra.after')
  AND json_extract(g.payload,'$.extra.display')=json_extract(b.payload,'$.extra.display')",
        )?
        .query_map(params![from, end], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
                r.get(6)?,
                r.get(7)?,
                r.get(8)?,
            ))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut wipe_cache = std::collections::BTreeMap::<(String, i64), bool>::new();
    let mut pairs = Vec::with_capacity(candidates.len());
    for (b_seq, b_at, b_kind, g_seq, g_origin, g_day, g_at, g_kind, g_rev) in candidates {
        let gap = b_at.saturating_sub(g_at);
        let empty = is_empty_revision(&g_rev);
        let is_false = if b_at >= g_at && gap <= FALSE_CHANGE_MS {
            true
        } else if b_kind == "normalize" && g_kind == "normalize" {
            if empty {
                let key = (g_origin.clone(), g_at);
                if wipe_cache.insert(key, true).is_none() {
                    set(c, &format!("wipe:{g_origin}:{g_at}"), "1")?;
                }
            }
            true
        } else if empty && b_at >= g_at && gap <= EMPTY_WIPE_MS {
            true
        } else if empty {
            let key = (g_origin.clone(), g_at);
            if let Some(&cached) = wipe_cache.get(&key) {
                cached
            } else {
                let confirmed = is_startup_wipe(c, &g_origin, g_day, g_at)?;
                wipe_cache.insert(key, confirmed);
                confirmed
            }
        } else {
            false
        };
        if is_false {
            pairs.push((b_seq, g_seq));
        }
    }
    let mut remove = c.prepare_cached("DELETE FROM events WHERE seq=?")?;
    for (back, gone) in &pairs {
        remove.execute([back])?;
        remove.execute([gone])?;
    }
    set(c, "tidied", end)?;
    Ok(json!({"more":end<newest,"removed":pairs.len()*2,"percent":end*100/newest}))
}
pub(super) fn receive(c: &Connection, v: &Value, category: u8) -> Result<Value> {
    let chunk = &v["chunk"];
    let data = chunk["data"].as_str().ok_or("Missing Progress chunk")?;
    let hash = required(chunk, "checksum")?;
    if data.len() > 512 * 1024 || digest(data) != hash {
        return Err("Corrupt Progress chunk".into());
    }
    let p: Page = serde_json::from_str(data)?;
    if p.version != 1
        || p.capability != "progress"
        || p.category != category
        || p.origin.len() != 32
        || p.cursor <= 0
        || p.records.len() + p.deletions.len() > 256
        || Some(p.cursor) != chunk["cursor"].as_i64()
    {
        return Err("Incompatible Progress chunk".into());
    }
    let entries = p.records.len() + p.deletions.len();
    if chunk["after"] == 0 {
        // It begins anew, so it may have lost what it gave.
        c.execute(
            "DELETE FROM meta WHERE key=?",
            [given_key(&p.origin, category)],
        )?;
    }
    let top = feed_top(c)?;
    let mut skipped = Skipped::default();
    if c.execute(
        "INSERT OR IGNORE INTO receipts VALUES(?,?,?)",
        params![hash, p.cursor, p.origin],
    )? != 0
    {
        for deletion in p.deletions {
            skipped.each(c, || {
                if deletion.category != category {
                    return Err("Unselected deletion".into());
                }
                deletion.apply(c)
            })?;
        }
        for raw in p.records {
            skipped.each(c, || {
                let f: Fact = serde_json::from_str(&raw)?;
                if f.category != category {
                    return Err("Unselected history".into());
                }
                f.insert(c, false).map(drop)
            })?;
        }
        if skipped.count > 0 {
            // Read it again next time: a later version may know all of it.
            c.execute("DELETE FROM receipts WHERE checksum=?", [hash])?;
        }
    }
    give(c, &p.origin, category, top)?;
    if skipped.count == 0
        && let Some(after) = chunk["after"].as_i64()
    {
        let mark = chunk["mark"].as_str().unwrap_or_default();
        hold(c, &p.origin, category, after, p.cursor, mark)?;
    }
    let mut ack = json!({"ack":hash,"cursor":p.cursor,"origin":p.origin,"entries":entries});
    if skipped.count > 0 {
        ack["skipped"] = json!(skipped.count);
        ack["problem"] = json!(skipped.first);
    }
    Ok(ack)
}

/// The entries of a page that are damaged, or that this version doesn't know.
/// The others are kept.
#[derive(Default)]
struct Skipped {
    count: usize,
    first: String,
}
impl Skipped {
    /// An error of the database itself still ends the page.
    fn each(&mut self, c: &Connection, apply: impl FnOnce() -> Result<()>) -> Result<()> {
        let run = |sql: &str| c.prepare_cached(sql)?.execute([]).map(drop);
        run("SAVEPOINT entry")?;
        match apply() {
            Ok(()) => run("RELEASE entry")?,
            Err(e) if e.is::<rusqlite::Error>() => return Err(e),
            Err(e) => {
                c.execute_batch("ROLLBACK TO entry; RELEASE entry")?;
                if self.count == 0 {
                    // What the parser says can quote a word.
                    self.first = if e.is::<serde_json::Error>() {
                        "An entry is damaged or from a newer version.".into()
                    } else {
                        e.to_string()
                    };
                }
                self.count += 1;
            }
        }
        Ok(())
    }
}

static STATUS_KEPT: std::sync::Mutex<Option<(String, Value)>> = std::sync::Mutex::new(None);
pub(super) fn trim_memory() {
    *STATUS_KEPT.lock().unwrap_or_else(|e| e.into_inner()) = None;
}
pub(super) fn command(c: &Connection, v: &Value) -> Result<Value> {
    match required(v, "op")? {
        "cloud" => {
            // The provider's complete, paginated listing is the manifest. Each immutable
            // page has one writer. No shared head or expiring provider cursor is needed.
            let device = meta(c, "device")?;
            let mask = v["mask"].as_u64().unwrap_or(0);
            let mut cursor = std::collections::BTreeMap::<u64, i64>::new();
            let mut download: Vec<(u64, String, i64, String, &str)> = Vec::new();
            let mut remote_writers = std::collections::BTreeSet::<String>::new();
            let mut seen = c.prepare("SELECT 1 FROM receipts WHERE checksum=?")?;
            for name in v["names"]
                .as_array()
                .ok_or("Missing page list")?
                .iter()
                .filter_map(Value::as_str)
            {
                let Some(stem) = name.strip_suffix(".json") else {
                    continue;
                };
                let fields: Vec<_> = stem.split('-').collect();
                let [cat, writer, pos, hash] = fields.as_slice() else {
                    continue;
                };
                let (Ok(cat), Ok(pos)) = (cat.parse::<u64>(), pos.parse::<i64>()) else {
                    continue;
                };
                if !matches!(cat, 1 | 2 | 4 | 8)
                    || cat & mask == 0
                    || writer.len() != 32
                    || hash.len() != 64
                    || !writer
                        .bytes()
                        .chain(hash.bytes())
                        .all(|b| b.is_ascii_hexdigit())
                    || pos <= 0
                {
                    continue;
                }
                if *writer == device {
                    let entry = cursor.entry(cat).or_default();
                    *entry = (*entry).max(pos);
                } else {
                    remote_writers.insert((*writer).to_owned());
                    if !seen.exists([hash])? {
                        download.push((cat, (*writer).to_owned(), pos, (*hash).to_owned(), name));
                    }
                }
            }
            download.sort_unstable();
            let download: Vec<&str> = download.into_iter().map(|d| d.4).collect();
            return Ok(
                json!({"cursor":cursor,"download":download,"device":device,"skip_origins":remote_writers}),
            );
        }
        "held" => return held(c),
        "resume" => return resume(c, v),
        "tidy" => return tidy(c),
        "erase" => erase(c, v)?,
        "settings" => {
            // Sessions running now are no longer observed from start to end.
            if v["paused"] == true && meta(c, "paused")? != "1" {
                events::unwatch(c)?
            }
            for k in ["paused", "detail"] {
                if let Some(b) = v[k].as_bool() {
                    set(c, k, if b { "1" } else { "0" })?;
                }
            }
        }
        "status" => {
            // Asked at every start: recording waits for it, so nothing is counted.
            if v["brief"] == true {
                return Ok(
                    json!({"paused":meta(c,"paused")?=="1","detail":meta(c,"detail")?=="1"}),
                );
            }
            let lang = required(v, "lang")?;
            // Some of these read every page of text ever recorded.
            let key = format!("{}/{lang}/{}", stamp(c)?, v["postings"]);
            if let Some((k, v)) = STATUS_KEPT
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .as_ref()
                && *k == key
            {
                return Ok(v.clone());
            }
            let n = |q: &str| c.query_row(q, [lang], |r| r.get::<_, i64>(0));
            let bytes = c.query_row(
                // Space that a removal freed is kept for new events and is not history.
                "SELECT page_size*(page_count-freelist_count) FROM pragma_page_size,pragma_page_count,pragma_freelist_count",
                [],
                |r| r.get::<_, i64>(0),
            )?;
            let mut out = json!({"device":meta(c,"device")?,"paused":meta(c,"paused")?=="1","detail":meta(c,"detail")?=="1","bytes":bytes,
 "events":n("SELECT coalesce(sum(n),0) FROM daily WHERE lang=?")?,"sessions":n("SELECT count(DISTINCT session) FROM native WHERE lang=? AND session!=''")?,
 "ms":n("SELECT coalesce(sum(ms),0) FROM native_days WHERE lang=?")?,
 "listening":n("SELECT coalesce(sum(listening),0) FROM native_days WHERE lang=?")?,
 "aggregate_days":n("SELECT count(*) FROM native_days WHERE lang=? AND covered=0")?,
 "covered_days":n("SELECT count(*) FROM native_days WHERE lang=? AND covered=1")?,
 "lookups":n("SELECT coalesce(sum(n),0) FROM daily WHERE lang=? AND kind='lookup'")?,
 "changes":n("SELECT coalesce(sum(n),0) FROM daily WHERE lang=? AND kind='change'")?,
 "unlinked":n("SELECT count(*) FROM (SELECT book,session FROM (SELECT DISTINCT book,session FROM events) d
   WHERE NOT EXISTS(SELECT 1 FROM native n WHERE n.session=d.session)) u
  CROSS JOIN events e ON e.book=u.book AND e.session=u.session WHERE e.lang=? AND e.kind='span'")?,
 "failed":n("SELECT coalesce(sum(n),0) FROM daily WHERE lang=? AND kind='failed'")?,
 "unsegmented":n("SELECT count(*) FROM events WHERE lang=? AND kind='span' AND json_extract(payload,'$.extra.reason')='unsegmented'")?,
 "repair":meta(c,"repair")?,"sync_error":meta(c,"sync_error")?});
            if v["postings"] == true {
                out["postings"] = json!(n("SELECT count(*) FROM encounters WHERE lang=?")?)
            }
            *STATUS_KEPT.lock().unwrap_or_else(|e| e.into_inner()) = Some((key, out.clone()));
            return Ok(out);
        }
        "page" | "receive" => {
            let cat = v["category"]
                .as_u64()
                .ok_or("Missing category")?
                .try_into()?;
            if !matches!(cat, 1 | 2 | 4 | 8) {
                return Err("Invalid category".into());
            }
            return if v["op"] == "page" {
                page(c, v, cat)
            } else {
                receive(c, v, cat)
            };
        }
        "seen" => {
            return Ok(
                json!({"seen":c.prepare("SELECT 1 FROM receipts WHERE checksum=?")?.exists([required(v,"checksum")?])?}),
            );
        }
        "rebuild" => {
            let cursor = meta(c, "repair")?.parse::<i64>().ok();
            if cursor.is_none() {
                check(c)?;
                c.execute_batch("DELETE FROM staging_days; DELETE FROM staging_words;")?;
            }
            let start = cursor.unwrap_or_default();
            let end:i64=c.query_row("SELECT coalesce(max(seq),0) FROM (SELECT seq FROM events WHERE seq>? ORDER BY seq LIMIT 1024)",[start],|r|r.get(0))?;
            if end > 0 {
                c.execute("INSERT INTO staging_days SELECT lang,day,kind,count(*) FROM events WHERE seq>? AND seq<=? GROUP BY lang,day,kind ON CONFLICT DO UPDATE SET n=n+excluded.n",[start,end])?;
                c.execute("INSERT INTO staging_words SELECT lang,word,kind,count(*) FROM events WHERE seq>? AND seq<=? AND word!='' GROUP BY lang,word,kind ON CONFLICT DO UPDATE SET n=n+excluded.n",[start,end])?;
                set(c, "repair", end)?;
                if c.prepare("SELECT 1 FROM events WHERE seq>?")?
                    .exists([end])?
                {
                    return Ok(json!({"more":true,"cursor":end}));
                }
            }
            c.execute_batch(
                "DELETE FROM daily; DELETE FROM words;
 INSERT INTO daily SELECT * FROM staging_days; INSERT INTO words SELECT * FROM staging_words;
 DELETE FROM staging_days; DELETE FROM staging_words; DELETE FROM meta WHERE key='repair';",
            )?;
            return Ok(json!({"more":false}));
        }
        _ => return Err("Unknown history operation".into()),
    }
    Ok(Value::Null)
}

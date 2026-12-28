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
    let mut stmt=c.prepare("SELECT f.seq,e.payload,f.deletion,e.origin FROM feed f LEFT JOIN events e ON e.seq=f.event WHERE f.category=?1 AND f.seq>?2 AND (?3='' OR f.lang=?3) ORDER BY f.seq LIMIT 256")?;
    let mut size = 0;
    loop {
        let mut rows = stmt.query(params![category, p.cursor, lang])?;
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
    Ok(json!({"data":data,"checksum":digest(&data),"cursor":p.cursor}))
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
    let mut ack = json!({"ack":hash,"cursor":p.cursor,"origin":p.origin});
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
        c.execute_batch("SAVEPOINT entry")?;
        match apply() {
            Ok(()) => c.execute_batch("RELEASE entry")?,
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

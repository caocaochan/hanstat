//! Snapshot queries. Cursors refer to local, never-reused SQLite row numbers.
use super::*;

pub(super) fn preview(c: &Connection, v: &Value) -> Result<Value> {
    let lang = required(v, "lang")?;
    let cutoff = v["before_day"].as_i64().unwrap_or(i64::MAX);
    let (n,last,words,spans):(i64,i64,i64,i64)=c.query_row(
        "SELECT count(*),coalesce(max(seq),0),coalesce(sum(category IN (4,8)),0),coalesce(sum(category=2),0)
         FROM events WHERE lang=? AND category<>1 AND day<?",params![lang,cutoff],
        |r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?)))?;
    Ok(
        json!({"count":n,"words":words,"spans":spans,"token":digest(format!("{lang}/{cutoff}/{n}/{last}"))}),
    )
}

/// Each exported line is an event, never a tracker setting, note or credential.
pub(super) fn inspect(c: &Connection, v: &Value) -> Result<Value> {
    let lang = required(v, "lang")?;
    let mut cursor = v["cursor"].as_i64().unwrap_or_default();
    let high = match v["through"].as_i64() {
        Some(n) => n,
        None => c.query_row("SELECT coalesce(max(seq),0) FROM events", [], |r| r.get(0))?,
    };
    let mut stmt=c.prepare("SELECT seq,payload FROM events WHERE lang=? AND seq>? AND seq<=? AND category!=1 ORDER BY seq LIMIT 128")?;
    let mut rows = stmt.query(params![lang, cursor, high])?;
    let mut lines = String::new();
    while let Some(row) = rows.next()? {
        cursor = row.get(0)?;
        lines.push_str(&row.get::<_, String>(1)?);
        lines.push('\n');
        if lines.len() >= 128 * 1024 {
            break;
        }
    }
    Ok(json!({"cursor":cursor,"through":high,"done":lines.is_empty(),"lines":lines}))
}

/// Reconstruct a word at the end of a recorded study day. Independent sources
/// are returned separately. The origin counter breaks ties within a day.
pub(super) fn membership(c: &Connection, v: &Value) -> Result<Value> {
    let lang = required(v, "lang")?;
    let word = required(v, "word")?;
    let day = v["day"].as_i64().unwrap_or(i64::MAX);
    let mut stmt=c.prepare("WITH ranked AS (
        SELECT origin,source,day,kind,payload,
        row_number() OVER(PARTITION BY origin,source ORDER BY day DESC,id DESC) AS position
        FROM events WHERE lang=? AND word=? AND day<=? AND kind IN ('baseline','change','normalize'))
        SELECT origin,source,day,kind,json_extract(payload,'$.extra.after') FROM ranked
        WHERE position=1 ORDER BY origin,source")?;
    let states=stmt.query_map(params![lang,word,day],|r|{
        Ok(json!({"origin":r.get::<_,String>(0)?,"source":r.get::<_,String>(1)?,"day":r.get::<_,i64>(2)?,
                  "kind":r.get::<_,String>(3)?,"status":r.get::<_,String>(4)?}))
    })?.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(json!({"observed":!states.is_empty(),"sources":states}))
}

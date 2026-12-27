//! The history inside a .yedubak backup: the pages of sync, one per line, after a
//! header. A restore therefore follows the same rules as sync, deletions included.
use super::*;
use std::io::{BufRead, BufReader, BufWriter, Read, Write};

/// A page holds at most 512 KiB, which quoting can at most double.
const LINE: u64 = 1024 * 1024 + 4096;

#[derive(Default, Serialize, Deserialize)]
struct Header {
    progress: u8,
    detail: bool,
    paused: bool,
    /// Goals that were already celebrated.
    seen: Vec<String>,
    aliases: std::collections::BTreeMap<String, String>,
}

pub(super) fn write(c: &Connection, v: &Value) -> Result<Value> {
    let file = std::fs::File::create_new(required(v, "path")?)?;
    let mut out = BufWriter::new(file);
    let seen = c
        .prepare("SELECT key FROM meta WHERE key GLOB 'celebrated:*' ORDER BY key")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let aliases = c
        .prepare("SELECT old,book FROM aliases")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let header = Header {
        progress: 1,
        detail: meta(c, "detail")? == "1",
        paused: meta(c, "paused")? == "1",
        seen,
        aliases,
    };
    serde_json::to_writer(&mut out, &header)?;
    for category in [1, 2, 4, 8] {
        let mut cursor = json!(0);
        loop {
            let mut page = sync::page(c, &json!({ "cursor": cursor }), category)?;
            if page["done"] == true {
                break;
            }
            cursor = page["cursor"].clone();
            page["category"] = json!(category);
            out.write_all(b"\n")?;
            serde_json::to_writer(&mut out, &page)?;
        }
    }
    out.into_inner().map_err(|e| e.into_error())?.sync_all()?;
    Ok(Value::Null)
}

/// Everything happens in the caller's transaction, so a damaged file changes nothing.
pub(super) fn read(c: &Connection, v: &Value) -> Result<Value> {
    let mut from = BufReader::new(std::fs::File::open(required(v, "path")?)?);
    let mut line = String::new();
    let mut next = |line: &mut String| -> Result<bool> {
        line.clear();
        let n = from.by_ref().take(LINE).read_line(line)?;
        if n as u64 == LINE {
            return Err("Damaged Progress backup".into());
        }
        Ok(n > 0)
    };
    next(&mut line)?;
    let header: Header = serde_json::from_str(&line)?;
    if header.progress != 1 {
        return Err("Newer Progress backup. Update 夜读.".into());
    }
    if v["replace"] == true {
        clear(c)?;
        for (key, on) in [("detail", header.detail), ("paused", header.paused)] {
            set(c, key, u8::from(on))?;
        }
    }
    for key in header.seen.iter().filter(|k| k.starts_with("celebrated:")) {
        set(c, key, 1)?;
    }
    for (old, book) in &header.aliases {
        if old == book {
            continue;
        }
        c.execute("INSERT OR REPLACE INTO aliases VALUES(?,?)", [old, book])?;
        c.execute("UPDATE aliases SET book=? WHERE book=?", [book, old])?;
    }
    while next(&mut line)? {
        let page: Value = serde_json::from_str(&line)?;
        let category = page["category"].as_u64().unwrap_or_default().try_into()?;
        sync::receive(c, &json!({ "chunk": page }), category)?;
    }
    if v["replace"] == true {
        rebuild_membership(c)?;
    }
    Ok(Value::Null)
}

/// Reconstruct `membership` and `scans` from restored vocabulary events so
/// `Sources and sync` works immediately and subsequent local scans do not emit
/// duplicate baselines.
fn rebuild_membership(c: &Connection) -> Result<()> {
    use std::collections::BTreeMap;
    let mut stmt = c.prepare(
        "SELECT payload FROM events WHERE kind IN ('baseline','change','normalize') ORDER BY day,at_ms,origin,id",
    )?;
    let mut members: BTreeMap<(String, String), BTreeMap<String, (String, String)>> =
        BTreeMap::new();
    let mut scans: BTreeMap<(String, String), (String, i32)> = BTreeMap::new();
    for raw in stmt.query_map([], |r| r.get::<_, String>(0))? {
        let f: events::Fact = serde_json::from_str(&raw?)?;
        let key = (f.lang, f.source);
        if !f.extra.revision.is_empty() {
            scans.insert(key.clone(), (f.extra.revision, f.day));
        }
        if !f.word.is_empty() {
            let map = members.entry(key).or_default();
            if f.extra.after.is_empty() {
                map.remove(&f.word);
            } else {
                map.insert(f.word, (f.extra.after, f.extra.display));
            }
        }
    }
    let mut ins_m = c.prepare("INSERT OR REPLACE INTO membership VALUES(?,?,?,?,?)")?;
    for ((lang, source), words) in members {
        for (word, (status, display)) in words {
            ins_m.execute(params![lang, source, word, status, display])?;
        }
    }
    let mut ins_s = c.prepare("INSERT OR REPLACE INTO scans VALUES(?,?,?,?)")?;
    for ((lang, source), (rev, day)) in scans {
        ins_s.execute(params![lang, source, rev, day])?;
    }
    Ok(())
}

/// The tracker owns `native` and what `meta` says about it. The word lists in `ranks`
/// stay on this device. A new device name keeps later events apart from restored ones.
fn clear(c: &Connection) -> Result<()> {
    c.execute_batch(
        "DELETE FROM feed; DELETE FROM events;
 DELETE FROM sources; DELETE FROM receipts; DELETE FROM erasures; DELETE FROM goals;
 DELETE FROM aliases;
 DELETE FROM membership; DELETE FROM scans; DELETE FROM checkpoints; DELETE FROM daily; DELETE FROM words;
 DELETE FROM staging_days; DELETE FROM staging_words; DELETE FROM vocab_daily; DELETE FROM review_days;
 DELETE FROM meta WHERE key NOT GLOB 'native:*' AND key NOT GLOB 'title:*';
 INSERT INTO meta VALUES('device',lower(hex(randomblob(16))));",
    )?;
    Ok(())
}

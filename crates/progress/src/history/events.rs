use super::*;
use hanstat_reading_core::knowledge::fold;
use hanstat_reading_core::vocab::{self, Curriculum};
use std::collections::BTreeMap;

#[derive(Serialize, Deserialize, Default, Debug, Clone)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Detail {
    pub display: String,
    pub before: String,
    pub after: String,
    pub reason: String,
    pub revision: String,
    pub start: u32,
    pub end: u32,
    pub chapter: u32,
    pub units: u32,
    pub duration: u32,
    pub occurrence: String,
    pub paragraph: u32,
    pub postings: BTreeMap<String, Vec<u32>>,
    /// The dictionary the meaning came from.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub dict: String,
    /// The Anki note, when Anki said which.
    #[serde(skip_serializing_if = "none")]
    pub note: i64,
}
fn none(n: &i64) -> bool {
    *n == 0
}
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub(super) struct Fact {
    pub origin: String,
    pub id: i64,
    pub category: u8,
    pub lang: String,
    pub source: String,
    pub kind: String,
    pub at: i64,
    pub observed: i64,
    pub offset: i32,
    pub hour: i32,
    pub day: i32,
    pub book: String,
    pub session: String,
    pub word: String,
    pub extra: Detail,
}
fn category(kind: &str, source: &str) -> Result<u8> {
    Ok(match kind {
        "goal" => 1,
        "span" => 2,
        "encounter" | "lookup" | "close" | "save" | "edit" | "remove" | "mining" | "watch"
        | "unwatch" => 4,
        // An attempt made no note, because one exists or Anki refused.
        "card" | "attempt" | "review_page" | "review_commit" | "review_refresh" | "review_undo" => {
            8
        }
        "baseline" | "change" | "failed" | "normalize" => {
            if source.starts_with("anki:") {
                8
            } else {
                4
            }
        }
        _ => return Err("Unknown evidence type".into()),
    })
}
fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}
pub(super) fn study_day(at: i64, offset: i32, hour: i32) -> i32 {
    (at / 1000 + offset as i64 - hour as i64 * 3600).div_euclid(86400) as i32
}
pub(super) fn norm_word(lang: &str, word: &str) -> String {
    match hanstat_reading_core::lang::Lang::from_code(lang) {
        Some(l) if l.is_latin() => vocab::normalize_european_list_entry(l, word),
        _ => fold(word, lang == "zh"),
    }
}
fn day(at: i64, offset: i32, hour: i32) -> Result<i32> {
    if !(0..=253402300799999).contains(&at)
        || !(-86400..=86400).contains(&offset)
        || !(0..24).contains(&hour)
    {
        return Err("Invalid study clock".into());
    }
    Ok(study_day(at, offset, hour))
}
impl Fact {
    pub(super) fn local(c: &Connection, v: &Value, source: &str, kind: &str) -> Result<Self> {
        let clock = &v["clock"];
        let at = clock["at"].as_i64().ok_or("Missing timestamp")?;
        let offset = clock["offset"].as_i64().unwrap_or(0).try_into()?;
        let hour = clock["hour"].as_i64().unwrap_or(0).try_into()?;
        let string = |key: &str| v[key].as_str().unwrap_or_default().to_owned();
        Ok(Self {
            origin: meta(c, "device")?,
            id: meta(c, "sequence")?.parse::<i64>().unwrap_or(0) + 1,
            category: category(kind, source)?,
            source: source.into(),
            lang: required(v, "lang")?.into(),
            kind: kind.into(),
            at,
            observed: now(),
            offset,
            hour,
            day: day(at, offset, hour)?,
            book: string("book"),
            session: string("session"),
            word: string("word"),
            extra: if v["extra"].is_null() {
                Detail::default()
            } else {
                serde_json::from_value(v["extra"].clone())?
            },
        })
    }
    pub fn scopes(&self) -> Vec<String> {
        let mut keys = vec![String::new(), digest(format!("day:{}", self.day))];
        if matches!(self.kind.as_str(), "lookup" | "close") {
            keys.push(digest(format!(
                "lookup:{}",
                norm_word(&self.lang, &self.word)
            )));
        }
        if matches!(self.kind.as_str(), "span" | "encounter") {
            keys.push(digest(format!("session:{}", self.session)));
        }
        keys
    }
    pub fn insert(&self, c: &Connection, local: bool) -> Result<bool> {
        let f = self;
        if f.id <= 0
            || f.id == i64::MAX
            || f.origin.len() != 32
            || !f.origin.bytes().all(|x| x.is_ascii_hexdigit())
            || f.lang.is_empty()
            || f.lang.len() > 12
            || f.word.len() > 4096
            || f.book.len() > 512
            || f.session.len() > 512
            || f.source.len() > 512
            || f.category != category(&f.kind, &f.source)?
            || f.day != day(f.at, f.offset, f.hour)?
            || f.extra.postings.len() > 4096
        {
            return Err("Invalid Progress fact".into());
        }
        if !local {
            for scope in f.scopes() {
                if c.prepare_cached("SELECT 1 FROM erasures WHERE category=? AND lang=? AND scope=? AND origin=? AND through>=?")?.exists(params![f.category,f.lang,scope,f.origin,f.id])?{return Ok(false)}
            }
        }
        c.prepare_cached("INSERT OR IGNORE INTO sources VALUES(?,?,?)")?
            .execute(params![f.origin, f.lang, f.source])?;
        let payload = serde_json::to_string(f)?;
        let n=c.prepare_cached("INSERT INTO events(origin,id,category,lang,source,kind,at_ms,observed,day,book,session,word,payload)
 VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?) ON CONFLICT(origin,id) DO NOTHING")?.execute(params![f.origin,f.id,f.category,f.lang,f.source,f.kind,f.at,f.observed,f.day,f.book,f.session,f.word,payload])?;
        if n != 0 && f.kind == "encounter" {
            let seq = c.last_insert_rowid();
            let mut post = c.prepare_cached("INSERT INTO postings VALUES(?,?,?)")?;
            for (word, offsets) in &f.extra.postings {
                if offsets.windows(2).any(|p| p[1] < p[0]) || word.len() > 4096 {
                    return Err("Invalid postings".into());
                }
                post.execute(params![seq, word, serde_json::to_string(offsets)?])?;
            }
        }
        if n == 0 {
            let existing: String = c.query_row(
                "SELECT payload FROM events WHERE origin=? AND id=?",
                params![f.origin, f.id],
                |r| r.get(0),
            )?;
            if existing != payload {
                return Err("Conflicting event identity".into());
            }
        }
        if f.category == 1 {
            let revision = f.extra.revision.parse::<i64>()?;
            let previous: Option<String> = c
                .query_row(
                    "SELECT definition FROM goals WHERE id=? AND revision=?",
                    params![f.word, revision],
                    |r| r.get(0),
                )
                .optional()?;
            if previous.is_some_and(|s| s != f.extra.after) {
                return Err("Conflicting goal edits. Resolve before retrying.".into());
            }
            c.execute(
                "INSERT OR IGNORE INTO goals VALUES(?,?,?,?,NULL)",
                params![f.word, revision, f.extra.after, f.day],
            )?;
        }
        if local {
            set(c, "sequence", f.id)?;
        }
        Ok(n != 0)
    }
}
/// Recording stops here. A session of the last day may still be running, and
/// must not look like one without lookups.
pub(super) fn unwatch(c: &Connection) -> Result<()> {
    let at = now();
    let running = c
        .prepare("SELECT DISTINCT lang,book,session FROM events WHERE kind='watch' AND origin=? AND at_ms>=?")?
        .query_map(params![meta(c, "device")?, at - 86_400_000], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (lang, book, session) in running {
        event(
            c,
            &json!({"kind":"unwatch","lang":lang,"book":book,"session":session,"clock":{"at":at}}),
        )?;
    }
    Ok(())
}
pub(super) fn event(c: &Connection, v: &Value) -> Result<()> {
    let kind = required(v, "kind")?;
    if kind != "goal" && meta(c, "paused")? == "1" {
        return Ok(());
    }
    if matches!(kind, "span" | "encounter") && meta(c, "detail")? != "1" {
        return Ok(());
    }
    let f = Fact::local(c, v, "reader", kind)?;
    if kind == "span" && (f.extra.end <= f.extra.start || f.session.is_empty()) {
        return Ok(());
    }
    f.insert(c, true)?;
    Ok(())
}
/// The curriculum a client names in its word lists.
fn curriculum(code: &str) -> Result<Curriculum> {
    Ok(match code {
        "hsk" => Curriculum::Hsk2025,
        "2021" => Curriculum::Hsk2021,
        "hsk2" => Curriculum::Hsk2,
        "tocfl" => Curriculum::Tocfl,
        "ko" => Curriculum::Korean,
        "ja" => Curriculum::Jlpt,
        "en" => Curriculum::CefrEn,
        "de" => Curriculum::CefrDe,
        "fr" => Curriculum::CefrFr,
        "es" => Curriculum::CefrEs,
        "id" => Curriculum::CefrId,
        _ => return Err("Invalid curriculum".into()),
    })
}
pub(super) fn scan(c: &Connection, v: &Value) -> Result<()> {
    if meta(c, "paused")? == "1" {
        return Ok(());
    }
    let lang = required(v, "lang")?;
    let source = required(v, "source")?;
    // Each list, curriculum level and credited book is independently removable.
    // The full set is reconciled in one transaction, including vanished sources.
    if matches!(source, "lists" | "books" | "levels") && v["failed"] != true {
        let mut groups = BTreeMap::new();
        for group in v["groups"].as_array().ok_or("Missing source snapshot")? {
            if source == "levels" {
                let code = required(group, "curriculum")?;
                for level in group["levels"].as_array().ok_or("Missing levels")? {
                    groups.insert(
                        format!("levels/{code}/{level}"),
                        json!([{"status":"Listed","curriculum":code,"levels":[level]}]),
                    );
                }
            } else {
                let id = digest(required(group, "id")?);
                groups.insert(format!("{source}/{id}"), json!([group]));
            }
        }
        let mut old = c.prepare(
            "SELECT source FROM scans WHERE lang=?1 AND (source=?2 OR source LIKE ?2||'/%')",
        )?;
        for key in old.query_map([lang, source], |r| r.get::<_, String>(0))? {
            groups.entry(key?).or_insert_with(|| json!([]));
        }
        for (key, items) in groups {
            // Migrate earlier aggregate snapshots once without recursing.
            scan_one(
                c,
                &json!({"source":key,"lang":lang,"clock":v["clock"],"fold":v["fold"],"groups":items}),
            )?;
        }
        return Ok(());
    }
    if source == "anki" && v["failed"] != true {
        let mut old =
            c.prepare("SELECT source FROM scans WHERE lang=?1 AND source LIKE 'anki:%'")?;
        let keys = old
            .query_map([lang], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for key in keys {
            scan_one(
                c,
                &json!({"source":key,"lang":lang,"clock":v["clock"],"fold":v["fold"],"groups":[]}),
            )?;
        }
        return Ok(());
    }
    if source.starts_with("anki:") && v["clear_other_anki"] == true && v["failed"] != true {
        let mut old = c.prepare(
            "SELECT source FROM scans WHERE lang=?1 AND source LIKE 'anki:%' AND source!=?2",
        )?;
        let keys = old
            .query_map([lang, source], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for key in keys {
            scan_one(
                c,
                &json!({"source":key,"lang":lang,"clock":v["clock"],"fold":v["fold"],"groups":[]}),
            )?;
        }
    }
    scan_one(c, v)
}
fn scan_one(c: &Connection, v: &Value) -> Result<()> {
    let lang = required(v, "lang")?;
    let source = required(v, "source")?;
    let mut f = Fact::local(c, v, source, "baseline")?;
    if v["failed"] == true {
        f.kind = "failed".into();
        f.extra.reason = "unavailable".into();
        let failed_key = format!("failed:{lang}:{source}");
        if meta(c, &failed_key)? != f.day.to_string() {
            f.insert(c, true)?;
            set(c, &failed_key, f.day)?;
        }
        return Ok(());
    }
    c.execute(
        "DELETE FROM meta WHERE key=?",
        [format!("failed:{lang}:{source}")],
    )?;
    // Policy changes are evidence corrections even when a status changes.
    let mut reason = source.to_owned();
    for key in ["selection", "segmentation", "threshold"] {
        if let Some(policy) = v.get(key) {
            let hash = digest(serde_json::to_vec(policy)?);
            let name = format!("policy:{lang}:{source}:{key}");
            let old = meta(c, &name)?;
            if !old.is_empty() && old != hash {
                reason = key.to_owned();
            }
            set(c, &name, hash)?;
        }
    }
    let folding = v["fold"] == true && lang == "zh";
    let rev = format!(
        "1:{}:{}",
        folding,
        digest(serde_json::to_vec(&v["groups"])?)
    );
    let prev: Option<(String, i32)> = c
        .query_row(
            "SELECT revision,day FROM scans WHERE lang=? AND source=?",
            [lang, source],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    if prev.as_ref().is_some_and(|p| p.0 == rev) {
        return Ok(());
    }
    let mut next = BTreeMap::new();
    for g in v["groups"].as_array().ok_or("Missing source snapshot")? {
        let status = required(g, "status")?;
        let mut add = |w: &str| {
            if !w.trim().is_empty() && w.len() <= 4096 {
                let key = match hanstat_reading_core::lang::Lang::from_code(lang) {
                    Some(l) if l.is_latin() => vocab::normalize_european_list_entry(l, w),
                    _ => fold(w.trim(), folding),
                };
                if !key.is_empty() {
                    next.insert(key, (status.to_owned(), w.to_owned()));
                }
            }
        };
        if let Some(code) = g["curriculum"].as_str() {
            for l in g["levels"].as_array().ok_or("Missing levels")? {
                for w in vocab::curriculum_words(
                    curriculum(code)?,
                    l.as_u64().ok_or("Invalid level")?.try_into()?,
                ) {
                    add(w)
                }
            }
        } else {
            for w in g["words"].as_array().ok_or("Missing words")? {
                add(w.as_str().ok_or("Invalid word")?)
            }
        }
    }
    let mut stmt =
        c.prepare("SELECT word,status,display FROM membership WHERE lang=? AND source=?")?;
    let mut old = stmt
        .query_map([lang, source], |r| {
            Ok((
                r.get::<_, String>(0)?,
                (r.get::<_, String>(1)?, r.get::<_, String>(2)?),
            ))
        })?
        .collect::<rusqlite::Result<BTreeMap<_, _>>>()?;
    let count = next.len() as i64;
    let normalized = prev
        .as_ref()
        .is_some_and(|p| p.0.split(':').take(2).ne(rev.split(':').take(2)));
    if normalized {
        f.kind = "normalize".into()
    } else if prev.is_some() {
        f.kind = "change".into()
    }
    f.extra.revision = rev.clone();
    f.extra.reason = reason;
    if prev.is_none() && next.is_empty() && (source == "manual" || source.starts_with("anki:")) {
        f.insert(c, true)?;
        f.id += 1;
    }
    for (word, (status, display)) in next {
        let before = old.remove(&word);
        if before
            .as_ref()
            .is_some_and(|(s, d)| s == &status && d == &display)
        {
            continue;
        }
        c.prepare("INSERT OR REPLACE INTO membership VALUES(?,?,?,?,?)")?
            .execute(params![lang, source, word, status, display])?;
        f.word = word;
        f.extra.before = before.map(|s| s.0).unwrap_or_default();
        f.extra.after = status;
        f.extra.display = display;
        f.insert(c, true)?;
        f.id += 1;
    }
    for (word, (status, display)) in old {
        c.prepare("DELETE FROM membership WHERE lang=? AND source=? AND word=?")?
            .execute([lang, source, &word])?;
        f.word = word;
        f.extra.before = status;
        f.extra.after.clear();
        f.extra.display = display;
        f.insert(c, true)?;
        f.id += 1;
    }
    c.execute(
        "INSERT OR REPLACE INTO scans VALUES(?,?,?,?)",
        params![lang, source, rev, f.day],
    )?;
    c.execute("INSERT OR REPLACE INTO checkpoints VALUES(?,?,?,(SELECT coalesce(max(seq),0) FROM events),?)",params![lang,source,f.day,count])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use hanstat_reading_core::lang::Lang;

    #[test]
    fn every_european_language_has_its_curriculum() {
        for lang in Lang::ALL {
            if lang.is_latin() {
                assert_eq!(
                    curriculum(lang.tag()).ok(),
                    Curriculum::for_european(lang),
                    "{lang:?}"
                );
            }
        }
    }
}

//! Private evidence store. Every writer takes an immediate transaction. Readers
//! see the last committed version, including during native reconciliation.
mod events;
mod goal_chart;
#[cfg(test)]
mod goal_tests;
mod lexicon;
pub use lexicon::shelf;
/// Whether a pace or lookup goal understands this rule.
pub(super) fn window(rule: &str) -> bool {
    lexicon::reading::Window::parse(rule).is_some()
}
/// Whether a goal on characters or a word list understands this rule.
pub(super) fn listed(
    metric: super::MetricId,
    lang: hanstat_reading_core::lang::Lang,
    rule: &str,
) -> bool {
    if metric == super::MetricId::Characters {
        lexicon::chars::applies(lang) && lexicon::chars::Rule::parse(rule).is_some()
    } else {
        lexicon::levels::Rule::parse(lang, rule).is_some()
    }
}
/// The rules an editor offers for them, as (rule, name).
pub(super) fn listings(
    metric: super::MetricId,
    lang: hanstat_reading_core::lang::Lang,
) -> Vec<(String, String)> {
    match metric {
        super::MetricId::Characters if lexicon::chars::applies(lang) => lexicon::chars::rules(),
        super::MetricId::Curriculum => lexicon::levels::rules(lang),
        _ => vec![],
    }
}
mod portable;
mod queries;
mod records;
pub mod reviews;
mod sync;
mod targets;
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::cell::RefCell;
use std::path::Path;
use std::sync::{
    Mutex,
    atomic::{AtomicBool, Ordering},
};

/// Derived local summary updates queued during a read transaction and flushed
/// best-effort after commit (never upgrading a deferred reader or bumping `revision`).
pub(super) enum SummaryWrite {
    VocabDaily {
        lang: String,
        rev: String,
        rows: Vec<(i32, i64, i64, i64, i64, bool)>,
    },
    ReviewDays {
        lang: String,
        rev: String,
        rows: Vec<(i32, i64)>,
    },
}

thread_local! {
    static PENDING_SUMMARIES: RefCell<Vec<SummaryWrite>> = const { RefCell::new(Vec::new()) };
}

pub(super) fn queue_summary(w: SummaryWrite) {
    PENDING_SUMMARIES.with(|slot| slot.borrow_mut().push(w));
}

fn flush_summaries(c: &Connection) {
    let pending: Vec<SummaryWrite> =
        PENDING_SUMMARIES.with(|slot| std::mem::take(&mut *slot.borrow_mut()));
    if pending.is_empty() {
        return;
    }
    let Ok(tx) = c.unchecked_transaction() else {
        return;
    };
    for item in pending {
        match item {
            SummaryWrite::VocabDaily { lang, rev, rows } => {
                if tx
                    .execute("DELETE FROM vocab_daily WHERE lang=?", [&lang])
                    .is_err()
                {
                    return;
                }
                let Ok(mut ins) = tx.prepare("INSERT INTO vocab_daily VALUES(?,?,?,?,?,?,?)")
                else {
                    return;
                };
                for (day, mature, net, fresh, matured, bulk) in rows {
                    if ins
                        .execute(params![
                            lang,
                            day,
                            mature,
                            net,
                            fresh,
                            matured,
                            i64::from(bulk)
                        ])
                        .is_err()
                    {
                        return;
                    }
                }
                if set(&tx, &format!("vocab_daily_rev:{lang}"), rev).is_err() {
                    return;
                }
            }
            SummaryWrite::ReviewDays { lang, rev, rows } => {
                if tx
                    .execute("DELETE FROM review_days WHERE lang=?", [&lang])
                    .is_err()
                {
                    return;
                }
                let Ok(mut ins) = tx.prepare("INSERT INTO review_days VALUES(?,?,?)") else {
                    return;
                };
                for (day, n) in rows {
                    if ins.execute(params![lang, day, n]).is_err() {
                        return;
                    }
                }
                if set(&tx, &format!("review_days_rev:{lang}"), rev).is_err() {
                    return;
                }
            }
        }
    }
    let _ = tx.commit();
}
pub use targets::boards::lead;
pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
const MIGRATIONS: [&str; 4] = [
    include_str!("schema.sql"),
    include_str!("projections.sql"),
    include_str!("ranks.sql"),
    include_str!("perf.sql"),
];
const APP: i64 = 0x59445052;
/// Release all in-memory Progress caches (decoded Anki batches, vocabulary
/// replays, reading sessions, frequency/curriculum lists, status cache).
pub fn trim_memory() {
    reviews::trim_memory();
    lexicon::trim_memory();
    sync::trim_memory();
}

pub fn digest(bytes: impl AsRef<[u8]>) -> String {
    Sha256::digest(bytes.as_ref())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn migrate(db: &mut Connection, sql: &[&str]) -> Result<()> {
    db.busy_timeout(std::time::Duration::from_secs(5))?;
    // Keep SQLite temp B-trees on disk rather than native heap, and bound
    // page cache + mmap on mobile so large queries never trigger SQLITE_NOMEM.
    // On Android WAL mode, synchronous=NORMAL avoids full fsync stalls per
    // commit and skipping secure_delete avoids double-writing freed flash pages.
    #[cfg(target_os = "android")]
    db.execute_batch(
        "PRAGMA foreign_keys=ON;PRAGMA trusted_schema=OFF;PRAGMA synchronous=NORMAL;\
         PRAGMA temp_store=FILE;PRAGMA cache_size=-4000;PRAGMA mmap_size=0;",
    )?;
    #[cfg(not(target_os = "android"))]
    db.execute_batch(
        "PRAGMA foreign_keys=ON;PRAGMA trusted_schema=OFF;PRAGMA secure_delete=ON;\
         PRAGMA synchronous=NORMAL;PRAGMA temp_store=FILE;PRAGMA cache_size=-16000;",
    )?;
    // A second connection may be serving a snapshot while the writer is busy.
    if db.query_row("PRAGMA application_id", [], |r| r.get::<_, i64>(0))? == APP
        && db.query_row("PRAGMA user_version", [], |r| r.get::<_, u32>(0))? as usize == sql.len()
    {
        return Ok(());
    }
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let v = tx.query_row("PRAGMA user_version", [], |r| r.get::<_, u32>(0))? as usize;
    let app: i64 = tx.query_row("PRAGMA application_id", [], |r| r.get(0))?;
    if v > sql.len() {
        return Err("Newer Progress database. Update 夜读.".into());
    }
    if app != APP
        && (v != 0
            || app != 0
            || tx.query_row("SELECT count(*) FROM sqlite_master", [], |r| {
                r.get::<_, u32>(0)
            })? != 0)
    {
        return Err("Unrecognized Progress database".into());
    }
    if v < sql.len() {
        for script in &sql[v..] {
            tx.execute_batch(script)?;
        }
        tx.pragma_update(None, "application_id", APP)?;
        tx.pragma_update(None, "user_version", sql.len() as u32)?;
        check(&tx)?;
    }
    tx.commit()?;
    Ok(())
}
fn check(c: &Connection) -> Result<()> {
    let integrity: String = c.query_row("PRAGMA quick_check", [], |r| r.get(0))?;
    if integrity != "ok" || c.prepare("PRAGMA foreign_key_check")?.exists([])? {
        return Err("Progress integrity check failed".into());
    }
    Ok(())
}
fn meta(c: &Connection, k: &str) -> Result<String> {
    Ok(
        c.query_row("SELECT value FROM meta WHERE key=?", [k], |r| r.get(0))
            .optional()?
            .unwrap_or_default(),
    )
}
fn set(c: &Connection, k: &str, v: impl ToString) -> Result<()> {
    c.execute(
        "INSERT OR REPLACE INTO meta VALUES(?,?)",
        [k, &v.to_string()],
    )?;
    Ok(())
}

/// Events of rare kinds, `?1` being the language. Without the days SQLite may
/// walk a whole history through the word index to find a handful of rows.
fn rare(kinds: &str) -> String {
    format!(
        "lang=?1 AND day IN (SELECT day FROM daily WHERE lang=?1 AND kind IN ({kinds})) AND kind IN ({kinds})"
    )
}
fn writes(c: &Connection) -> Result<i64> {
    Ok(c.query_row("SELECT total_changes()", [], |r| r.get(0))?)
}
/// Counts the writes of this history, so a kept answer knows when it is old.
fn count_write(c: &Connection) -> Result<()> {
    set(
        c,
        "revision",
        meta(c, "revision")?.parse::<i64>().unwrap_or(0) + 1,
    )
}
/// The same as long as nothing was written, for answers kept in memory.
fn stamp(c: &Connection) -> Result<String> {
    Ok(format!("{}/{}", meta(c, "device")?, meta(c, "revision")?))
}
/// A query met a damaged page, so the next [`Store::open`] checks the whole file.
static SUSPECT: AtomicBool = AtomicBool::new(false);
/// Damage, unlike a full disk, a missing permission or a newer version.
fn damaged(e: &(dyn std::error::Error + Send + Sync + 'static)) -> bool {
    use rusqlite::ErrorCode::{DatabaseCorrupt, NotADatabase};
    let e = e.downcast_ref::<rusqlite::Error>();
    matches!(
        e.and_then(|e| e.sqlite_error_code()),
        Some(DatabaseCorrupt | NotADatabase)
    )
}

pub struct Store(Connection);
impl Store {
    /// A damaged file is kept beside a new one, as every other unreadable file is.
    pub fn open(path: &Path) -> Result<Self> {
        let suspect = SUSPECT.load(Ordering::Relaxed);
        match Self::connect(path, suspect) {
            Err(e) if damaged(&*e) && path.is_file() => Self::start_over(path),
            Err(e) => Err(e),
            store => {
                if suspect {
                    SUSPECT.store(false, Ordering::Relaxed)
                }
                store
            }
        }
    }
    fn start_over(path: &Path) -> Result<Self> {
        static ONE: Mutex<()> = Mutex::new(());
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        // Another thread may have been first.
        match Self::connect(path, true) {
            Err(e) if damaged(&*e) => {}
            other => return other,
        }
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let kept = (0..)
            .map(|n| match n {
                0 => format!("{name}.unreadable-{secs}"),
                n => format!("{name}.unreadable-{secs}-{n}"),
            })
            .find(|k| !path.with_file_name(k).exists())
            .unwrap_or_default();
        std::fs::rename(path, path.with_file_name(&kept))?;
        for part in ["-wal", "-shm"] {
            let from = path.with_file_name(format!("{name}{part}"));
            if from.exists() {
                std::fs::rename(from, path.with_file_name(format!("{kept}{part}")))?
            }
        }
        let store = Self::connect(path, false)?;
        set(&store.0, "aside", kept)?;
        Ok(store)
    }
    fn connect(path: &Path, whole: bool) -> Result<Self> {
        let mut db = Connection::open(path)?;
        if whole && db.query_row("PRAGMA quick_check(1)", [], |r| r.get::<_, String>(0))? != "ok" {
            let code = rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_CORRUPT);
            return Err(rusqlite::Error::SqliteFailure(code, None).into());
        }
        migrate(&mut db, &MIGRATIONS)?;
        let mode: String = db.query_row("PRAGMA journal_mode", [], |r| r.get(0))?;
        if mode != "wal" && mode != "memory" {
            db.pragma_update(None, "journal_mode", "WAL")?;
        }
        Ok(Self(db))
    }
    pub fn backup(&self, path: &Path) -> Result<()> {
        std::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(path)?;
        self.0.backup(
            rusqlite::MAIN_DB,
            path,
            None::<fn(rusqlite::backup::Progress)>,
        )?;
        let copy = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        check(&copy)?;
        if meta(&copy, "device")? != meta(&self.0, "device")? {
            return Err("Backup device mismatch".into());
        }
        Ok(())
    }
    /// Restore into a fresh path only. Never replace a live database.
    pub fn restore(backup: &Path, destination: &Path) -> Result<Self> {
        let copy = Connection::open_with_flags(backup, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        check(&copy)?;
        if copy.query_row("PRAGMA application_id", [], |r| r.get::<_, i64>(0))? != APP
            || copy.query_row("PRAGMA user_version", [], |r| r.get::<_, u32>(0))?
                > MIGRATIONS.len() as u32
        {
            return Err("Incompatible Progress backup".into());
        }
        Self(copy).backup(destination)?;
        Self::open(destination)
    }
    pub fn detail(&self) -> Result<bool> {
        Ok(meta(&self.0, "detail")? == "1" && meta(&self.0, "paused")? != "1")
    }
    /// Release unused SQLite page-cache memory on this connection.
    pub fn shrink_memory(&self) {
        let _ = self.0.execute_batch("PRAGMA shrink_memory;");
    }
    /// Only offsets and dictionary keys cross the persistence boundary.
    pub fn span(
        &mut self,
        v: Value,
        text: &str,
        segment: impl Fn(&str) -> Option<Vec<(String, u32)>>,
    ) -> Result<()> {
        self.spans(vec![(v, text.to_owned())], segment)
    }
    /// Batch multiple paragraph spans (e.g., one page turn) into a single
    /// transaction to avoid per-paragraph SQLite open/fsync overhead.
    pub fn spans(
        &mut self,
        items: Vec<(Value, String)>,
        segment: impl Fn(&str) -> Option<Vec<(String, u32)>>,
    ) -> Result<()> {
        if items.is_empty() || !self.detail()? {
            return Ok(());
        }
        let mut prepared = Vec::new();
        for (v, text) in items {
            if text.is_empty() {
                continue;
            }
            let units = v["extra"]["units"].as_u64().unwrap_or_default();
            if units == 0 || v["session"].as_str().is_none_or(str::is_empty) {
                continue;
            }
            let rev = digest(&text);
            let duration = v["extra"]["duration"].as_u64().unwrap_or_default();
            let share = |amount: u64, pos: usize| {
                (amount as u128 * pos as u128 / text.len() as u128) as u64
            };
            let mut base = 0;
            while base < text.len() {
                let mut end = (base + 4096).min(text.len());
                while !text.is_char_boundary(end) {
                    end -= 1
                }
                let slice = &text[base..end];
                let words = segment(slice);
                let mut event = v.clone();
                let start = v["extra"]["start"].as_u64().unwrap_or_default();
                event["extra"]["start"] = json!(start + base as u64);
                event["extra"]["end"] = json!(start + end as u64);
                event["extra"]["revision"] = json!(rev);
                event["extra"]["units"] = json!(share(units, end) - share(units, base));
                event["extra"]["duration"] = json!(share(duration, end) - share(duration, base));
                event["extra"]["occurrence"] =
                    json!(format!("{}-{base}", digest(serde_json::to_vec(&v)?)));
                let mut postings = std::collections::BTreeMap::new();
                if let Some(words) = words {
                    for (w, offset) in words {
                        if w.len() <= 1024 {
                            postings.entry(w).or_insert_with(Vec::new).push(offset);
                        }
                    }
                } else {
                    event["extra"]["reason"] = json!("unsegmented");
                }
                prepared.push((event, postings));
                base = end;
            }
        }
        if prepared.is_empty() {
            return Ok(());
        }
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        for (mut event, postings) in prepared {
            events::event(&tx, &event)?;
            if !postings.is_empty() {
                event["kind"] = json!("encounter");
                event["extra"]["postings"] = json!(postings);
                events::event(&tx, &event)?;
            }
        }
        count_write(&tx)?;
        tx.commit()?;
        Ok(())
    }
    pub fn apply(&mut self, request: Value) -> Result<Value> {
        self.view(request, None)
    }
    /// The same request with the Library analysis some sections and goals need.
    /// Without it, their answer carries `need` and the client asks again.
    pub fn view(&mut self, request: Value, shelf: Option<&shelf::Shelf>) -> Result<Value> {
        // These change one entry after the other, and SQLite keeps for each what
        // it needs to undo it: a few pages, which took most of the time as files.
        // Everything else can need much more, so its temporary data stays there.
        let small = matches!(
            request["op"].as_str(),
            Some("receive" | "tidy" | "scan" | "event")
        );
        if !small {
            return self.run(request, shelf);
        }
        self.0.execute_batch("PRAGMA temp_store=MEMORY")?;
        let result = self.run(request, shelf);
        self.0.execute_batch("PRAGMA temp_store=FILE")?;
        result
    }
    fn run(&mut self, request: Value, shelf: Option<&shelf::Shelf>) -> Result<Value> {
        let behavior = match request["op"].as_str() {
            Some("lexicon")
                if request["command"].is_object() || request["tab"] == "Achievements" =>
            {
                TransactionBehavior::Immediate
            }
            Some(
                "lexicon" | "status" | "page" | "seen" | "cloud" | "inspect" | "membership"
                | "preview" | "backup_write" | "held" | "resume",
            ) => TransactionBehavior::Deferred,
            _ => TransactionBehavior::Immediate,
        };
        PENDING_SUMMARIES.with(|slot| slot.borrow_mut().clear());
        let tx = self.0.transaction_with_behavior(behavior)?;
        let receiving = request["op"] == "receive";
        let before = writes(&tx)?;
        let mut result = match run(&tx, request, shelf) {
            Ok(value) => value,
            Err(error) if damaged(&*error) => {
                PENDING_SUMMARIES.with(|slot| slot.borrow_mut().clear());
                SUSPECT.store(true, Ordering::Relaxed);
                return Err(error);
            }
            Err(error) if receiving => {
                PENDING_SUMMARIES.with(|slot| slot.borrow_mut().clear());
                tx.rollback()?;
                // Never log the payload or an incoming word.
                let _ = set(
                    &self.0,
                    "sync_error",
                    "A sync page failed validation or could not be saved. Retry sync.",
                );
                return Err(error);
            }
            Err(error) => {
                PENDING_SUMMARIES.with(|slot| slot.borrow_mut().clear());
                return Err(error);
            }
        };
        if receiving {
            let problem = result["problem"].as_str().unwrap_or_default();
            if meta(&tx, "sync_error")? != problem {
                set(&tx, "sync_error", problem)?;
            }
        }
        if writes(&tx)? != before {
            count_write(&tx)?
        }
        tx.commit()?;
        flush_summaries(&self.0);
        if let Some(chosen) = result.as_object_mut().and_then(|r| r.remove("remember")) {
            // A busy writer only costs the remembered filters.
            let _ = set(
                &self.0,
                chosen[0].as_str().unwrap_or_default(),
                chosen[1].as_str().unwrap_or_default(),
            );
        }
        Ok(result)
    }
}
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Native {
    pub session: String,
    pub day: i32,
    pub started: i64,
    pub ended: i64,
    pub ms: i64,
    pub listening: i64,
    pub units: i64,
    pub heard: i64,
}

fn native(c: &Connection, v: &Value) -> Result<()> {
    let book = required(v, "book")?;
    let lang = required(v, "lang")?;
    let key = format!("native:{book}");
    let title_key = format!("title:{book}");
    let rows = v["rows"].as_array().ok_or("Missing rows")?;
    if rows.is_empty() {
        c.execute("DELETE FROM native WHERE book=?", [book])?;
        c.execute("DELETE FROM meta WHERE key IN (?,?)", [&key, &title_key])?;
        return Ok(());
    }
    let rev = digest(serde_json::to_vec(v)?);
    if meta(c, &key)? == rev {
        return Ok(());
    }
    c.execute("DELETE FROM native WHERE book=?", [book])?;
    if let Some(title) = v["title"].as_str().map(str::trim) {
        if title.is_empty() {
            c.execute("DELETE FROM meta WHERE key=?", [&title_key])?;
        } else {
            set(c, &title_key, title)?;
        }
    }
    let mut insert = c.prepare("INSERT INTO native VALUES(?,?,?,?,?,?,?,?,?,?)")?;
    for row in rows {
        let r: Native = serde_json::from_value(row.clone())?;
        insert.execute(params![
            book,
            lang,
            r.day,
            r.session,
            r.started,
            r.ended,
            r.ms,
            r.listening,
            r.units,
            r.heard
        ])?;
    }
    set(c, &key, rev)
}
fn required<'a>(v: &'a Value, k: &str) -> Result<&'a str> {
    v[k].as_str()
        .filter(|s| !s.is_empty() && s.len() <= 1024)
        .ok_or_else(|| format!("Invalid {k}").into())
}
fn run(c: &Connection, v: Value, shelf: Option<&shelf::Shelf>) -> Result<Value> {
    match required(&v, "op")? {
        "goals" if v["page"].is_object() => return targets::boards::answer(c, &v, shelf),
        "goals" => return targets::command(c, &v, shelf),
        "lexicon" => return lexicon::command(c, &v, shelf),
        "reviews" => return reviews::command(c, &v),
        "goal_seen" => {
            if let Some(receipts) = v["receipts"].as_array() {
                for id in receipts.iter().filter_map(Value::as_str) {
                    set(c, &format!("celebrated:{id}"), 1)?;
                }
            } else {
                set(c, &format!("celebrated:{}", required(&v, "id")?), 1)?;
            }
        }
        "preview" => return queries::preview(c, &v),
        "inspect" => return queries::inspect(c, &v),
        "membership" => return queries::membership(c, &v),
        "scan" => events::scan(c, &v)?,
        "event" => events::event(c, &v)?,
        "mining" => lexicon::time::record(c, &v)?,
        "awards" => return lexicon::journal::awards::check(c, &v, shelf),
        "known_at" => return lexicon::reading::known_at(c, &v),
        "native" => native(c, &v)?,
        "retain" => {
            let mut stmt = c.prepare("SELECT DISTINCT book FROM native")?;
            let books = stmt
                .query_map([], |r| r.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            let keep: std::collections::HashSet<String> =
                serde_json::from_value(v["books"].clone())?;
            for b in books {
                if !keep.contains(&b) {
                    c.execute("DELETE FROM native WHERE book=?", [&b])?;
                    c.execute(
                        "DELETE FROM meta WHERE key IN (?,?)",
                        [format!("native:{b}"), format!("title:{b}")],
                    )?;
                }
            }
            let mut tstmt = c.prepare("SELECT key FROM meta WHERE key GLOB 'title:*'")?;
            let titles = tstmt
                .query_map([], |r| r.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            for tk in titles {
                if let Some(b) = tk.strip_prefix("title:")
                    && !keep.contains(b)
                {
                    c.execute("DELETE FROM meta WHERE key=?", [&tk])?;
                }
            }
        }
        "backup_write" => return portable::write(c, &v),
        "backup_read" => return portable::read(c, &v),
        "alias" => {
            let old = required(&v, "old")?;
            let book = required(&v, "book")?;
            c.execute("UPDATE aliases SET book=? WHERE book=?", [book, old])?;
            c.execute("INSERT OR REPLACE INTO aliases VALUES(?,?)", [old, book])?;
        }
        _ => return sync::command(c, &v),
    }
    Ok(Value::Null)
}
/// Retain raw inputs separately, including overlaps and explicit exclusions.
pub fn vocabulary(lang: &str, fold: bool, clock: Value, sources: Vec<(&str, Value)>) -> Vec<Value> {
    sources.into_iter().map(|(source,groups)|json!({"op":"scan","source":source,"lang":lang,"clock":clock,"fold":fold,"failed":groups.is_null(),"groups":groups})).collect()
}
pub fn anki_groups<'a>(
    words: impl Iterator<Item = (&'a String, &'a hanstat_reading_core::knowledge::Status)>,
) -> Value {
    let mut groups = std::collections::BTreeMap::new();
    for (word, status) in words {
        groups.entry(*status).or_insert_with(Vec::new).push(word);
    }
    Value::Array(
        groups
            .into_iter()
            .map(|(status, mut words)| {
                words.sort();
                json!({"status":status,"words":words})
            })
            .collect(),
    )
}
#[cfg(test)]
mod failure_tests;
#[cfg(test)]
mod large_tests;
#[cfg(test)]
mod sync_tests;
#[cfg(test)]
mod tests;

//! Undo. While [`crate::Store::act`] runs, triggers copy each row as it was
//! before its first change into `undo_<table>`. Undoing writes those rows back,
//! so no action needs undo code of its own.
//!
//! The tables are made again whenever the format of the database changes: the
//! actions kept until then are lost, but no migration has to know about them.

use crate::Result;
use crate::store::{Card, Note, now_ms, parts, restamp};
use rusqlite::{Connection, OptionalExtension, Transaction, params};

/// How many actions can be undone.
pub const KEPT: i64 = 50;
/// What undo covers. A table before the ones that refer to it.
const TABLES: [&str; 5] = ["decks", "kinds", "notes", "cards", "reviews"];

/// An action that was undone, or can be.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Action {
    pub step: i64,
    /// What the user did, for "Undo: …".
    pub label: String,
    pub at: i64,
}

#[derive(Debug)]
pub struct Undone {
    pub action: Action,
    /// Cards that were brought back or changed. One, if it was an answer.
    pub cards: Vec<Card>,
}

fn columns(db: &Connection, table: &str) -> Result<Vec<String>> {
    let mut q = db.prepare("SELECT name FROM pragma_table_info(?1) ORDER BY cid")?;
    let names = q.query_map([table], |r| r.get(0))?;
    Ok(names.collect::<rusqlite::Result<_>>()?)
}

/// Called by a migration, after the tables themselves were changed.
pub(crate) fn create(db: &Connection) -> Result<()> {
    db.execute_batch(
        "DROP TABLE IF EXISTS undo;
         CREATE TABLE undo(step INTEGER PRIMARY KEY AUTOINCREMENT, label TEXT NOT NULL, at INTEGER NOT NULL) STRICT;",
    )?;
    for t in TABLES {
        let cols = columns(db, t)?.join(",");
        // `fresh`: the row did not exist. Without types every value is kept
        // exactly as it was.
        db.execute_batch(&format!(
            "DROP TABLE IF EXISTS undo_{t};
             CREATE TABLE undo_{t}(step, fresh, {cols}, PRIMARY KEY(step, id)) WITHOUT ROWID;"
        ))?;
    }
    Ok(())
}

/// Called on every connection that writes: temporary triggers see only its
/// own changes.
pub(crate) fn listen(db: &Connection) -> Result<()> {
    db.execute_batch("CREATE TEMP TABLE IF NOT EXISTS acting(step INTEGER);")?;
    for t in TABLES {
        let cols = columns(db, t)?;
        let names = cols.join(",");
        let old = cols
            .iter()
            .map(|c| format!("old.{c}"))
            .collect::<Vec<_>>()
            .join(",");
        let on = "WHEN (SELECT step FROM acting) IS NOT NULL BEGIN INSERT OR IGNORE INTO";
        db.execute_batch(&format!(
            "CREATE TEMP TRIGGER {t}_new AFTER INSERT ON main.{t} {on} undo_{t}(step,fresh,id)
              VALUES((SELECT step FROM acting),1,new.id); END;
             CREATE TEMP TRIGGER {t}_was AFTER UPDATE ON main.{t} {on} undo_{t}(step,fresh,{names})
              VALUES((SELECT step FROM acting),0,{old}); END;
             CREATE TEMP TRIGGER {t}_del AFTER DELETE ON main.{t} {on} undo_{t}(step,fresh,{names})
              VALUES((SELECT step FROM acting),0,{old}); END;"
        ))?;
    }
    Ok(())
}

/// Before the tables themselves are replaced. Followed by [`listen`].
pub(crate) fn stop_listening(db: &Connection) -> Result<()> {
    for t in TABLES {
        db.execute_batch(&format!(
            "DROP TRIGGER IF EXISTS temp.{t}_new; DROP TRIGGER IF EXISTS temp.{t}_was;
             DROP TRIGGER IF EXISTS temp.{t}_del;"
        ))?;
    }
    Ok(())
}

pub(crate) fn begin(tx: &Transaction, label: &str) -> Result<()> {
    tx.execute(
        "INSERT INTO undo(label,at) VALUES(?1,?2)",
        params![label, now_ms()],
    )?;
    let step = tx.last_insert_rowid();
    tx.execute("INSERT INTO acting VALUES(?1)", [step])?;
    Ok(())
}

/// Ends the action. One that changed nothing isn't kept, and doesn't push out
/// an older one.
pub(crate) fn end(tx: &Transaction) -> Result<()> {
    let step: i64 = tx.query_row("SELECT step FROM acting", [], |r| r.get(0))?;
    tx.execute("DELETE FROM acting", [])?;
    for t in TABLES {
        if tx
            .prepare_cached(&format!("SELECT 1 FROM undo_{t} WHERE step=?1"))?
            .exists([step])?
        {
            return forget_old(tx);
        }
    }
    tx.execute("DELETE FROM undo WHERE step=?1", [step])?;
    Ok(())
}

fn forget_old(tx: &Transaction) -> Result<()> {
    let sql = "SELECT step FROM undo ORDER BY step DESC LIMIT 1 OFFSET ?1";
    let first: Option<i64> = tx.query_row(sql, [KEPT - 1], |r| r.get(0)).optional()?;
    if let Some(first) = first
        && tx.execute("DELETE FROM undo WHERE step<?1", [first])? > 0
    {
        for t in TABLES {
            tx.execute(&format!("DELETE FROM undo_{t} WHERE step<?1"), [first])?;
        }
    }
    Ok(())
}

pub(crate) fn last(db: &Connection) -> Result<Option<Action>> {
    let sql = "SELECT step,label,at FROM undo ORDER BY step DESC LIMIT 1";
    let read = |r: &rusqlite::Row| {
        Ok(Action {
            step: r.get(0)?,
            label: r.get(1)?,
            at: r.get(2)?,
        })
    };
    Ok(db.prepare_cached(sql)?.query_row([], read).optional()?)
}

/// An import, not an answer.
pub(crate) fn is_large(db: &Connection) -> Result<bool> {
    let sql =
        "SELECT 1 FROM undo_cards WHERE step=(SELECT max(step) FROM undo) LIMIT 1 OFFSET 1000";
    Ok(db.prepare_cached(sql)?.exists([])?)
}

pub(crate) fn undo(tx: &Transaction) -> Result<Option<Undone>> {
    let Some(action) = last(tx)? else {
        return Ok(None);
    };
    let step = action.step;
    let ids = |table: &str| -> Result<Vec<i64>> {
        let mut q = tx.prepare(&format!("SELECT id FROM undo_{table} WHERE step=?1"))?;
        let ids = q.query_map([step], |r| r.get(0))?;
        Ok(ids.collect::<rusqlite::Result<_>>()?)
    };
    let (decks_ids, kinds_ids, notes, cards) =
        (ids("decks")?, ids("kinds")?, ids("notes")?, ids("cards")?);
    let was_decks: Vec<Option<crate::store::Deck>> = decks_ids
        .iter()
        .map(|&d| crate::store::Deck::read(tx, d))
        .collect::<Result<_>>()?;
    let was_kinds: Vec<Option<crate::store::Kind>> = kinds_ids
        .iter()
        .map(|&k| crate::store::Kind::read(tx, k))
        .collect::<Result<_>>()?;
    let was: Vec<Option<Note>> = notes
        .iter()
        .map(|&n| Note::read(tx, n))
        .collect::<Result<_>>()?;
    // Rows come back in any order.
    tx.pragma_update(None, "defer_foreign_keys", true)?;
    // Another device has seen the later state: ours must be the newer one.
    let now = now_ms();
    let first: Option<i32> = tx.query_row(
        "SELECT min(coalesce(u.day,r.day)) FROM undo_reviews u LEFT JOIN reviews r ON r.id=u.id
         WHERE u.step=?1",
        [step],
        |r| r.get(0),
    )?;
    if let Some(first) = first {
        crate::today::recount(tx, first)?;
    }
    // The user didn't delete these: another import may bring them again.
    for (t, what) in [("notes", "note"), ("cards", "card")] {
        tx.execute(
            &format!("INSERT OR IGNORE INTO gone SELECT id,'{what} undone',?2,NULL FROM undo_{t} WHERE step=?1 AND fresh"),
            [step, now],
        )?;
    }
    for t in TABLES.iter().rev() {
        tx.execute(
            &format!(
                "DELETE FROM {t} WHERE id IN (SELECT id FROM undo_{t} WHERE step=?1 AND fresh)"
            ),
            [step],
        )?;
    }
    for t in TABLES {
        let cols = columns(tx, t)?;
        let stamped = cols.iter().any(|c| c == "changed");
        let set = |c: &String| match c.as_str() {
            "changed" => "changed=max(changed+1,?2)".to_owned(),
            c => format!("{c}=excluded.{c}"),
        };
        let names = cols.join(",");
        let values = names.replace("changed", "max(changed+1,?2)");
        let sql = format!(
            "INSERT INTO {t}({names}) SELECT {values} FROM undo_{t} WHERE step=?1 AND NOT fresh
             ON CONFLICT(id) DO UPDATE SET {}",
            cols.iter().skip(1).map(set).collect::<Vec<_>>().join(",")
        );
        if stamped {
            tx.execute(&sql, [step, now])?;
        } else {
            tx.execute(&sql, [step])?;
        }
    }
    for (id, was) in decks_ids.into_iter().zip(was_decks) {
        let is = crate::store::Deck::read(tx, id)?;
        if let (Some(was), Some(is)) = (was, &is) {
            let mut times = was.times.clone();
            restamp(&was.parts(), &is.parts(), &mut times, now);
            tx.execute(
                "UPDATE decks SET times=?2 WHERE id=?1",
                params![id, serde_json::to_string(&times)?],
            )?;
        }
    }
    for (id, was) in kinds_ids.into_iter().zip(was_kinds) {
        let is = crate::store::Kind::read(tx, id)?;
        if let (Some(was), Some(is)) = (was, &is)
            && was.roles != is.roles
        {
            crate::search::rebuild(tx, Some(id))?;
        }
    }
    for (id, was) in notes.into_iter().zip(was) {
        let is = Note::read(tx, id)?;
        if let (Some(was), Some(is)) = (was, &is) {
            let mut times = was.times.clone();
            restamp(&parts(&was)?, &parts(is)?, &mut times, now);
            tx.execute(
                "UPDATE notes SET times=?2 WHERE id=?1",
                params![id, serde_json::to_string(&times)?],
            )?;
        }
        crate::search::index(tx, id, is.as_ref())?;
    }
    for t in TABLES {
        tx.execute(&format!("DELETE FROM undo_{t} WHERE step=?1"), [step])?;
    }
    tx.execute("DELETE FROM undo WHERE step=?1", [step])?;
    if action.label == crate::catchup::LABEL {
        crate::catchup::undone(tx)?;
    }
    let cards = cards
        .into_iter()
        .filter_map(|c| Card::read(tx, c).transpose());
    Ok(Some(Undone {
        action,
        cards: cards.collect::<Result<_>>()?,
    }))
}

/// Forget all actions: before a copy leaves this device.
pub(crate) fn clear(db: &Connection) -> Result<()> {
    db.execute("DELETE FROM undo", [])?;
    for t in TABLES {
        db.execute(&format!("DELETE FROM undo_{t}"), [])?;
    }
    Ok(())
}

/// Drops any undo step that touches any of these rows, so Undo can never bring
/// back an older state of a row changed by sync.
pub(crate) fn drop_touching(db: &Connection, touched: &[(&str, &[i64])]) -> Result<usize> {
    let mut steps = std::collections::BTreeSet::<i64>::new();
    db.execute_batch(
        "CREATE TEMP TABLE IF NOT EXISTS sync_touched(id INTEGER PRIMARY KEY);
         DELETE FROM temp.sync_touched;",
    )?;
    for &(table, ids) in touched {
        if ids.is_empty() || !TABLES.contains(&table) {
            continue;
        }
        db.execute("DELETE FROM temp.sync_touched", [])?;
        {
            let mut ins =
                db.prepare_cached("INSERT OR IGNORE INTO temp.sync_touched VALUES(?1)")?;
            for &id in ids {
                ins.execute([id])?;
            }
        }
        let mut q = db.prepare(&format!(
            "SELECT DISTINCT step FROM undo_{table} WHERE id IN (SELECT id FROM temp.sync_touched)"
        ))?;
        for row in q.query_map([], |r| r.get::<_, i64>(0))? {
            steps.insert(row?);
        }
    }
    db.execute("DELETE FROM temp.sync_touched", [])?;
    if steps.is_empty() {
        return Ok(0);
    }
    for &step in &steps {
        db.execute("DELETE FROM undo WHERE step=?1", [step])?;
        for t in TABLES {
            db.execute(&format!("DELETE FROM undo_{t} WHERE step=?1"), [step])?;
        }
    }
    Ok(steps.len())
}

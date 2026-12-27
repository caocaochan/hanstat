//! What is in a collection of Anki, in one form for all versions: note types
//! and decks were JSON up to version 14 and have tables since.

use super::wire::{self, Value as Wire};
use crate::day::{DAY, Today};
use crate::store::Template;
use crate::{Error, Result};
use rusqlite::{Connection, Row};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

/// Between the names of a deck and the one it is in.
const INSIDE: char = '\u{1f}';

#[derive(Clone, Debug)]
pub struct Deck {
    pub id: i64,
    /// From the outside in.
    pub path: Vec<String>,
    /// Made from a search; its cards belong to other decks.
    pub filtered: bool,
}

#[derive(Clone, Debug)]
pub struct Kind {
    pub id: i64,
    pub name: String,
    pub cloze: bool,
    /// Seconds.
    pub changed: i64,
    pub fields: Vec<String>,
    pub templates: Vec<Template>,
    pub css: String,
    /// All else, in the form of the older files.
    pub original: Value,
}

pub struct Collection {
    pub kinds: BTreeMap<i64, Kind>,
    pub decks: BTreeMap<i64, Deck>,
    /// The day on which Anki's day 0 was, counted from 1970.
    pub day_zero: i32,
    /// The scheduler until 2018 numbered the answers to new cards differently.
    pub old_answers: bool,
    /// Minutes after midnight when Anki starts a new day (`rollover` hour * 60),
    /// if configured in `config` or `col.conf`.
    pub rollover: Option<u16>,
}

/// Text, also if it isn't quite valid.
pub(crate) fn text(r: &Row, i: usize) -> rusqlite::Result<String> {
    use rusqlite::types::ValueRef::{Blob, Integer, Null, Real, Text};
    Ok(match r.get_ref(i)? {
        Text(b) | Blob(b) => String::from_utf8_lossy(b).into_owned(),
        Integer(n) => n.to_string(),
        Real(n) => n.to_string(),
        Null => String::new(),
    })
}

/// A whole number, whatever an add-on wrote there.
pub(super) fn whole(r: &Row, i: usize) -> rusqlite::Result<i64> {
    use rusqlite::types::ValueRef::{Integer, Real};
    Ok(match r.get_ref(i)? {
        Integer(n) => n,
        Real(n) => n as i64,
        _ => 0,
    })
}

fn has_table(db: &Connection, name: &str) -> Result<bool> {
    let mut q = db.prepare("SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1")?;
    Ok(q.exists([name])?)
}

impl Collection {
    /// `offset`: minutes ahead of UTC at a moment.
    pub fn read(db: &Connection, offset: &dyn Fn(i64) -> i32) -> Result<Self> {
        let (created, conf, models, decks) =
            db.query_row("SELECT crt,conf,models,decks FROM col", [], |r| {
                Ok((whole(r, 0)?, text(r, 1)?, text(r, 2)?, text(r, 3)?))
            })?;
        let tables = has_table(db, "notetypes")?;
        let config: Map<String, Value> = if has_table(db, "config")? {
            let mut q = db.prepare(
                "SELECT KEY,val FROM config WHERE KEY IN ('creationOffset','schedVer','rollover')",
            )?;
            let rows = q.query_map([], |r| Ok((text(r, 0)?, text(r, 1)?)))?;
            rows.filter_map(|r| match r {
                Ok((k, v)) => serde_json::from_str(&v).ok().map(|v| Ok((k, v))),
                Err(e) => Some(Err(e)),
            })
            .collect::<rusqlite::Result<_>>()?
        } else {
            serde_json::from_str(&conf).unwrap_or_default()
        };
        let west = config.get("creationOffset").and_then(Value::as_i64);
        let created_ms = created.saturating_mul(1000);
        let ahead = west.map_or_else(|| offset(created_ms), |w| -w.clamp(-1440, 1440) as i32);
        Ok(Self {
            kinds: if tables {
                kinds(db)?
            } else {
                old_kinds(&models)?
            },
            decks: if tables {
                deck_table(db)?
            } else {
                old_decks(&decks)?
            },
            day_zero: (created_ms
                .saturating_add(i64::from(ahead) * 60_000)
                .div_euclid(DAY)) as i32,
            old_answers: config.get("schedVer").and_then(Value::as_i64) == Some(1),
            rollover: config
                .get("rollover")
                .and_then(|v| v.as_i64().or_else(|| v.as_f64().map(|f| f as i64)))
                .filter(|h| (0..=23).contains(h))
                .map(|h| (h * 60) as u16),
        })
    }

    /// The day a due number stands for: days, or seconds for one soon.
    pub(super) fn due(
        &self,
        due: i64,
        starts: u16,
        offset: &dyn Fn(i64) -> i32,
    ) -> (i32, Option<i64>) {
        if due > 1_000_000_000 {
            let ms = due.min(i64::MAX / 2000) * 1000;
            (Today::day_at(ms, starts, offset), Some(ms))
        } else {
            let due = due.clamp(-100_000, 100_000) as i32;
            (self.day_zero + due, None)
        }
    }
}

fn path(name: &str, between: &str) -> Vec<String> {
    let parts = name.split(between).map(str::trim);
    let path: Vec<String> = parts.filter(|p| !p.is_empty()).map(str::to_owned).collect();
    if path.is_empty() {
        vec!["Deck".into()]
    } else {
        path
    }
}

fn objects(json: &str) -> Result<Vec<Map<String, Value>>> {
    let all: Map<String, Value> = serde_json::from_str(json)?;
    let objects = all.into_values().filter_map(|v| match v {
        Value::Object(o) => Some(o),
        _ => None,
    });
    Ok(objects.collect())
}

/// Some old files have ids as text.
fn number(v: Option<&Value>) -> i64 {
    match v {
        Some(Value::String(s)) => s.parse().unwrap_or(0),
        Some(v) => v
            .as_i64()
            .or_else(|| v.as_f64().map(|f| f as i64))
            .unwrap_or(0),
        None => 0,
    }
}

fn old_decks(json: &str) -> Result<BTreeMap<i64, Deck>> {
    let deck = |d: Map<String, Value>| {
        let name = d.get("name").and_then(Value::as_str).unwrap_or_default();
        Deck {
            id: number(d.get("id")),
            path: path(name, "::"),
            filtered: number(d.get("dyn")) != 0,
        }
    };
    Ok(objects(json)?
        .into_iter()
        .map(deck)
        .map(|d| (d.id, d))
        .collect())
}

fn deck_table(db: &Connection) -> Result<BTreeMap<i64, Deck>> {
    let mut q = db.prepare("SELECT id,name,kind FROM decks")?;
    let mut rows = q.query([])?;
    let mut out = BTreeMap::new();
    while let Some(r) = rows.next()? {
        let id = whole(r, 0)?;
        let deck = Deck {
            id,
            path: path(&text(r, 1)?, &INSIDE.to_string()),
            filtered: wire::fields(r.get_ref(2)?.as_blob().unwrap_or_default())?
                .iter()
                .any(|f| f.0 == 2),
        };
        out.insert(id, deck);
    }
    Ok(out)
}

fn take(o: &mut Map<String, Value>, key: &str) -> String {
    match o.remove(key) {
        Some(Value::String(s)) => s,
        _ => String::new(),
    }
}

fn parts(o: &mut Map<String, Value>, key: &str) -> Vec<Map<String, Value>> {
    let Some(Value::Array(list)) = o.remove(key) else {
        return vec![];
    };
    let mut list: Vec<_> = list
        .into_iter()
        .filter_map(|v| match v {
            Value::Object(o) => Some(o),
            _ => None,
        })
        .collect();
    list.sort_by_key(|o| number(o.get("ord")));
    list
}

fn old_kinds(json: &str) -> Result<BTreeMap<i64, Kind>> {
    Ok(objects(json)?
        .into_iter()
        .map(kind)
        .map(|k| (k.id, k))
        .collect())
}

/// Takes apart what older files hold. What is left stays for export.
fn kind(mut o: Map<String, Value>) -> Kind {
    let flds = parts(&mut o, "flds");
    let mut tmpls = parts(&mut o, "tmpls");
    let name = |o: &Map<String, Value>| {
        o.get("name")
            .and_then(Value::as_str)
            .unwrap_or("?")
            .to_owned()
    };
    let templates = tmpls
        .iter_mut()
        .map(|t| Template {
            name: name(t),
            question: take(t, "qfmt"),
            answer: take(t, "afmt"),
        })
        .collect();
    let mut kind = Kind {
        id: number(o.get("id")),
        name: name(&o),
        cloze: number(o.get("type")) == 1,
        changed: number(o.get("mod")),
        fields: flds.iter().map(name).collect(),
        templates,
        css: take(&mut o, "css"),
        original: Value::Null,
    };
    o.insert("id".into(), kind.id.into());
    o.insert("flds".into(), flds.into());
    o.insert("tmpls".into(), tmpls.into());
    kind.original = o.into();
    kind
}

/// How a field of a message is called in the older files, and its type.
#[derive(Clone, Copy)]
enum As {
    Text,
    Bool,
    Int,
    /// 0 stands for none.
    Id,
}

fn translate(message: &[u8], names: &[(u64, &str, As)]) -> Result<Map<String, Value>> {
    let message = wire::fields(message)?;
    let mut out = Map::new();
    for &(n, name, kind) in names {
        let v = message.iter().rfind(|f| f.0 == n).map(|f| f.1);
        let value = match kind {
            As::Text => v.map(Wire::text).unwrap_or_default().into(),
            As::Bool => (v.map_or(0, Wire::number) != 0).into(),
            As::Int => v.map_or(0, Wire::number).into(),
            As::Id => match v.map_or(0, Wire::number) {
                0 => Value::Null,
                id => id.into(),
            },
        };
        out.insert(name.into(), value);
    }
    // What a newer version or an add-on keeps there, as JSON.
    if let Some(more) = message.iter().find(|f| f.0 == 255)
        && let Ok(Value::Object(more)) = serde_json::from_slice(more.1.bytes())
    {
        for (k, v) in more {
            out.entry(k).or_insert(v);
        }
    }
    Ok(out)
}

const FIELD: [(u64, &str, As); 11] = [
    (1, "sticky", As::Bool),
    (2, "rtl", As::Bool),
    (3, "font", As::Text),
    (4, "size", As::Int),
    (5, "description", As::Text),
    (6, "plainText", As::Bool),
    (7, "collapsed", As::Bool),
    (8, "excludeFromSearch", As::Bool),
    (9, "id", As::Id),
    (10, "tag", As::Id),
    (11, "preventDeletion", As::Bool),
];
const TEMPLATE: [(u64, &str, As); 8] = [
    (1, "qfmt", As::Text),
    (2, "afmt", As::Text),
    (3, "bqfmt", As::Text),
    (4, "bafmt", As::Text),
    (5, "did", As::Id),
    (6, "bfont", As::Text),
    (7, "bsize", As::Int),
    (8, "id", As::Id),
];
const KIND: [(u64, &str, As); 8] = [
    (1, "type", As::Int),
    (2, "sortf", As::Int),
    (3, "css", As::Text),
    (5, "latexPre", As::Text),
    (6, "latexPost", As::Text),
    (7, "latexsvg", As::Bool),
    (9, "originalStockKind", As::Int),
    (10, "originalId", As::Id),
];

fn kinds(db: &Connection) -> Result<BTreeMap<i64, Kind>> {
    let part = |sql: &str, names: &[(u64, &str, As)]| -> Result<BTreeMap<i64, Vec<Value>>> {
        let mut q = db.prepare(sql)?;
        let mut rows = q.query([])?;
        let mut out: BTreeMap<i64, Vec<Value>> = BTreeMap::new();
        while let Some(r) = rows.next()? {
            let mut o = translate(r.get_ref(3)?.as_blob().unwrap_or_default(), names)?;
            o.insert("name".into(), text(r, 2)?.into());
            o.insert("ord".into(), whole(r, 1)?.into());
            // An image occlusion field may be number 0.
            if names.len() == FIELD.len() {
                let config = wire::fields(r.get_ref(3)?.as_blob().unwrap_or_default())?;
                if let Some(tag) = config.iter().find(|f| f.0 == 10) {
                    o.insert("tag".into(), tag.1.number().into());
                }
            }
            out.entry(whole(r, 0)?).or_default().push(o.into());
        }
        Ok(out)
    };
    let mut fields = part(
        "SELECT ntid,ord,name,config FROM fields ORDER BY ntid,ord",
        &FIELD,
    )?;
    let mut templates = part(
        "SELECT ntid,ord,name,config FROM templates ORDER BY ntid,ord",
        &TEMPLATE,
    )?;
    let mut q = db.prepare("SELECT id,name,mtime_secs,config FROM notetypes")?;
    let mut rows = q.query([])?;
    let mut out = BTreeMap::new();
    while let Some(r) = rows.next()? {
        let id = whole(r, 0)?;
        let mut o = translate(r.get_ref(3)?.as_blob().map_err(|_| Error::Damaged)?, &KIND)?;
        o.insert("id".into(), id.into());
        o.insert("name".into(), text(r, 1)?.into());
        o.insert("mod".into(), whole(r, 2)?.into());
        o.insert("flds".into(), fields.remove(&id).unwrap_or_default().into());
        o.insert(
            "tmpls".into(),
            templates.remove(&id).unwrap_or_default().into(),
        );
        o.entry("did").or_insert(json!(null));
        out.insert(id, kind(o));
    }
    Ok(out)
}

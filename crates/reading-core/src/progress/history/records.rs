//! Small decisions that follow a goal: a frozen shelf, a book kept for later,
//! a saved scenario, an earned achievement. They travel with the goals category
//! under their own key, so an older goal reader never parses one. The last
//! writer wins by logical clock, then identity.
use super::*;
use std::collections::BTreeMap;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Record {
    pub key: String,
    pub order: u64,
    pub kind: String,
    pub id: String,
    pub day: i32,
    /// Null removes the record.
    pub value: Value,
}
const LIMIT: usize = 45000;

fn log(c: &Connection, lang: &str, kind: &str) -> Result<Vec<Record>> {
    let mut stmt = c.prepare("SELECT definition FROM goals WHERE id GLOB ?")?;
    let mut out = vec![];
    for raw in stmt.query_map([format!("x1/{lang}/{kind}/*")], |r| r.get::<_, String>(0))? {
        // A later version may store a shape this one cannot read.
        if let Ok(r) = serde_json::from_str::<Record>(&raw?)
            && r.order < i64::MAX as u64
        {
            out.push(r)
        }
    }
    out.sort_by(|a, b| (a.order, &a.key).cmp(&(b.order, &b.key)));
    Ok(out)
}
/// Current records of one kind, by id.
pub(super) fn all(c: &Connection, lang: &str, kind: &str) -> Result<BTreeMap<String, Record>> {
    let mut out = BTreeMap::new();
    for r in log(c, lang, kind)? {
        if r.value.is_null() {
            out.remove(&r.id);
        } else {
            out.insert(r.id.clone(), r);
        }
    }
    Ok(out)
}
pub(super) fn put(
    c: &Connection,
    lang: &str,
    clock: &Value,
    day: i32,
    kind: &str,
    id: &str,
    value: Value,
) -> Result<()> {
    let order = log(c, lang, kind)?.last().map_or(0, |r| r.order) + 1;
    let device = meta(c, "device")?;
    let key = digest(format!("{device}/{lang}/{kind}/{id}/{order}"))[..32].to_owned();
    let raw = serde_json::to_string(&Record {
        key: key.clone(),
        order,
        kind: kind.into(),
        id: id.into(),
        day,
        value,
    })?;
    if raw.len() > LIMIT {
        return Err("Selection too large to keep. Choose fewer books.".into());
    }
    events::event(
        c,
        &json!({"kind":"goal","lang":lang,"clock":clock,"word":format!("x1/{lang}/{kind}/{key}"),
            "extra":{"after":raw,"revision":"1"}}),
    )
}

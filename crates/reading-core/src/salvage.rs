//! Read JSON from another device, or another version of the app, as far as it
//! can be read. One entry that is damaged or that this version doesn't know is
//! left out. It doesn't make the rest unreadable.

use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

/// Whether a value can be read where it is, or serde's reason why not.
type Reads<'a> = dyn FnMut(&Value) -> Result<(), String> + 'a;

/// The value, and how many entries were left out of it. An error if nothing of
/// it can be read.
pub fn read<T: DeserializeOwned>(json: &[u8]) -> serde_json::Result<(T, usize)> {
    let strict = match serde_json::from_slice(json) {
        Ok(value) => return Ok((value, 0)),
        Err(e) => e,
    };
    let Ok(mut value) = serde_json::from_slice::<Value>(json) else {
        return Err(strict);
    };
    whole_numbers(&mut value);
    let mut left_out = 0;
    let mut reads = |v: &Value| T::deserialize(v).map(drop).map_err(|e| e.to_string());
    if !prune(&mut value, &mut reads, &mut left_out) {
        return Err(strict);
    }
    Ok((T::deserialize(&value)?, left_out))
}

/// `5.0` is `5`: some JSON libraries write whole numbers like that.
fn whole_numbers(value: &mut Value) {
    const EXACT: f64 = (1u64 << 53) as f64;
    match value {
        Value::Number(n) if n.is_f64() => {
            if let Some(x) = n.as_f64().filter(|x| x.fract() == 0.0 && x.abs() <= EXACT) {
                *n = (x as i64).into();
            }
        }
        Value::Array(items) => items.iter_mut().for_each(whole_numbers),
        Value::Object(map) => map.values_mut().for_each(whole_numbers),
        _ => {}
    }
}

/// Take out of `value` what can't be read. False if that doesn't help.
fn prune(value: &mut Value, reads: &mut Reads, left_out: &mut usize) -> bool {
    if reads(value).is_ok() {
        return true;
    }
    match value {
        Value::Array(items) => {
            if reads(&Value::Array(Vec::new())).is_err() {
                return false;
            }
            *items = prune_list(std::mem::take(items), reads, left_out);
        }
        Value::Object(map) => {
            if !prune_object(map, reads, left_out) {
                return false;
            }
        }
        _ => return false,
    }
    reads(value).is_ok()
}

/// Halves the list until the bad entries are found: there are few of them.
fn prune_list(items: Vec<Value>, reads: &mut Reads, left_out: &mut usize) -> Vec<Value> {
    let list = Value::Array(items);
    if reads(&list).is_ok() {
        let Value::Array(items) = list else {
            unreachable!()
        };
        return items;
    }
    let Value::Array(mut items) = list else {
        unreachable!()
    };
    if items.len() > 1 {
        let second = items.split_off(items.len() / 2);
        let mut kept = prune_list(items, reads, left_out);
        kept.extend(prune_list(second, reads, left_out));
        return kept;
    }
    let before = *left_out;
    items.retain_mut(|item| {
        prune(
            item,
            &mut |v| reads(&Value::Array(vec![v.clone()])),
            left_out,
        )
    });
    if items.is_empty() {
        *left_out = before + 1;
    }
    items
}

fn prune_object(map: &mut Map<String, Value>, reads: &mut Reads, left_out: &mut usize) -> bool {
    let Some(base) = base(map, reads) else {
        return false;
    };
    let keys: Vec<String> = map.keys().cloned().collect();
    for key in keys {
        let Some(value) = map.get_mut(&key) else {
            continue;
        };
        let before = *left_out;
        let mut alone = |v: &Value| {
            let mut object = base.clone();
            object.insert(key.clone(), v.clone());
            reads(&Value::Object(object))
        };
        if prune(value, &mut alone, left_out) {
            continue;
        }
        *left_out = before + 1;
        match base.get(&key) {
            Some(empty) => *value = empty.clone(),
            None => {
                map.remove(&key);
            }
        }
    }
    true
}

/// As little of an object as can be read, to try its other values with: the
/// fields that it must have, empty if possible.
fn base(map: &Map<String, Value>, reads: &mut Reads) -> Option<Map<String, Value>> {
    let mut base = Map::new();
    let mut last = None;
    loop {
        let Err(why) = reads(&Value::Object(base.clone())) else {
            return Some(base);
        };
        let missing = why
            .split_once("missing field `")
            .and_then(|(_, rest)| rest.split_once('`'))
            .map(|(key, _)| key)
            .filter(|key| !base.contains_key(*key))
            .and_then(|key| map.get_key_value(key));
        if let Some((key, value)) = missing {
            let empty = match value {
                Value::Array(_) => Value::Array(Vec::new()),
                Value::Object(_) => Value::Object(Map::new()),
                plain => plain.clone(),
            };
            base.insert(key.clone(), empty);
            last = Some((key, value));
        } else {
            // The last one may not be empty.
            let (key, value) = last.take()?;
            base.insert(key.clone(), value.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::{Deserialize, Serialize};
    use serde_json::json;
    use std::collections::BTreeMap;

    #[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
    #[serde(rename_all = "lowercase")]
    enum Kind {
        Epub,
        Txt,
    }

    #[derive(Debug, Deserialize, PartialEq)]
    struct Place {
        at: Spot,
        base: Option<String>,
    }

    #[derive(Debug, Deserialize, PartialEq)]
    struct Spot {
        chapter: u32,
    }

    #[derive(Debug, Deserialize, PartialEq)]
    struct Book {
        id: String,
        kind: Kind,
        place: Option<Place>,
        #[serde(default)]
        notes: Vec<u64>,
        tags: Vec<String>,
        style: Option<Kind>,
    }

    #[derive(Debug, Default, Deserialize, PartialEq)]
    #[serde(default)]
    struct List {
        books: Vec<Book>,
        by_id: BTreeMap<String, Book>,
        times: BTreeMap<String, u64>,
        at: u64,
        name: String,
    }

    fn book(id: &str) -> Value {
        json!({"id": id, "kind": "epub", "tags": ["a"], "notes": [1, 2],
            "place": {"at": {"chapter": 3}, "base": "x"}})
    }

    fn list(value: Value) -> (List, usize) {
        read(&serde_json::to_vec(&value).unwrap()).unwrap()
    }

    #[test]
    fn what_can_be_read_is_not_touched() {
        let (l, out) = list(json!({"books": [book("a")], "at": 5, "new": {"x": 1}}));
        assert_eq!((l.books.len(), l.at, out), (1, 5, 0));
    }

    #[test]
    fn only_the_bad_part_is_left_out() {
        let mut books: Vec<Value> = (0..100).map(|n| book(&n.to_string())).collect();
        books[7]["kind"] = json!("pdf"); // Not known here: the whole book.
        books[8]["place"]["at"]["chapter"] = json!(-1); // Only its place.
        books[9]["notes"] = json!([1, 1.757595773650582e19, 3]); // One note.
        books[10]["style"] = json!("scroll"); // One value.
        books[11]["tags"] = json!(null); // It must have some: the whole book.
        books[12]["tags"] = json!(["a", 5]);
        let (l, out) = list(json!({
            "books": books,
            "by_id": {"a": book("a"), "b": {"id": "b"}},
            "times": {"x": 1, "y": "no", "z": -3},
            "at": "soon",
            "name": "phone",
        }));
        assert_eq!(l.books.len(), 98);
        let find = |id: &str| l.books.iter().find(|b| b.id == id).unwrap();
        assert!(find("6").place.is_some());
        assert!(find("8").place.is_none());
        assert_eq!(find("8").notes, [1, 2]);
        assert_eq!(find("9").notes, [1, 3]);
        assert!(find("9").place.is_some());
        assert_eq!((find("10").style, find("10").notes.len()), (None, 2));
        assert_eq!(find("12").tags, ["a"]);
        assert_eq!(l.by_id.keys().collect::<Vec<_>>(), ["a"]);
        assert_eq!(l.times.keys().collect::<Vec<_>>(), ["x"]);
        assert_eq!((l.at, l.name.as_str()), (0, "phone"));
        // 7, 8, 9, 10, 11 and 12, b, y, z and at.
        assert_eq!(out, 10);
    }

    #[test]
    fn whole_numbers_may_be_written_as_fractions() {
        let (l, out) = list(json!({"at": 5.0, "times": {"x": 1e3, "y": -0.0}}));
        assert_eq!((l.at, l.times["x"], l.times["y"], out), (5, 1000, 0, 0));
    }

    #[test]
    fn what_is_no_json_or_something_else_is_an_error() {
        assert!(read::<List>(b"{\"at\": 5").is_err());
        assert!(read::<List>(b"").is_err());
        assert!(read::<List>(b"5").is_err());
        assert!(read::<Book>(b"{\"id\": \"a\"}").is_err());
    }
}

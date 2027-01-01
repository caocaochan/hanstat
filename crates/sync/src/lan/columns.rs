//! Custom Library columns.

use super::*;

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct CustomColumnDefSync {
    pub id: String,
    pub name: String,
    /// One of: "text", "number", "bool", "rating", "date".
    pub kind: String,
    /// Unix milliseconds when this column was created (0 = legacy).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub created_at: u64,
    /// Stable cross-device UUID so renames update in-place instead of duplicating.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub uid: String,
    /// Unix milliseconds when `name` was last renamed (0 = never renamed).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub renamed_at: u64,
}

/// Canonical cross-device identifier for a custom column (`"<kind>|<lowercase_name>"`).
pub fn canonical_column_key(kind: &str, name: &str) -> String {
    let norm_kind = match kind.trim().to_ascii_lowercase().as_str() {
        "yesno" | "bool" => "bool",
        "number" => "number",
        "rating" => "rating",
        "date" => "date",
        _ => "text",
    };
    format!("{norm_kind}|{}", name.trim().to_lowercase())
}

type Cells<V> = BTreeMap<String, BTreeMap<String, V>>;

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(from = "CustomColumnsWire", into = "CustomColumnsWire")]
pub struct CustomColumnsSync {
    pub columns: Vec<CustomColumnDefSync>,
    /// Book SHA-256 id -> (column id -> serialized string value).
    pub values: Cells<String>,
    /// Book SHA-256 id -> (column id -> Unix milliseconds when that cell was last edited or cleared).
    /// A timestamp present here with no matching entry in `values` represents a cleared cell.
    pub updated: Cells<u64>,
    /// Canonical column key (`canonical_column_key`) -> Unix milliseconds when deleted.
    pub deleted_columns: BTreeMap<String, u64>,
}

#[derive(Default, Deserialize, Serialize)]
#[serde(default)]
struct CustomColumnsWire {
    columns: Vec<CustomColumnDefSync>,
    values: Cells<String>,
    /// The rest of long values.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    value_rests: Cells<String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    updated: Cells<u64>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    deleted_columns: BTreeMap<String, u64>,
}

impl From<CustomColumnsWire> for CustomColumnsSync {
    fn from(mut w: CustomColumnsWire) -> Self {
        for (book, rests) in w.value_rests {
            for (column, rest) in rests {
                let row = w.values.get_mut(&book);
                if let Some(value) = row.and_then(|r| r.get_mut(&column)) {
                    value.push_str(&rest);
                }
            }
        }
        Self {
            columns: w.columns,
            values: w.values,
            updated: w.updated,
            deleted_columns: w.deleted_columns,
        }
    }
}

impl From<CustomColumnsSync> for CustomColumnsWire {
    fn from(mut c: CustomColumnsSync) -> Self {
        let mut value_rests = Cells::<String>::new();
        for (book, row) in &mut c.values {
            for (column, value) in row {
                if value.len() > OLD_TEXT_BYTES {
                    let (start, rest) = split_text(std::mem::take(value));
                    *value = start;
                    let rests = value_rests.entry(book.clone()).or_default();
                    rests.insert(column.clone(), rest);
                }
            }
        }
        Self {
            columns: c.columns,
            values: c.values,
            value_rests,
            updated: c.updated,
            deleted_columns: c.deleted_columns,
        }
    }
}

/// LWW merge decision for one custom column cell.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CustomCellAction {
    Keep,
    /// Set cell value (or advance its timestamp when the value is unchanged).
    Set,
    /// Clear cell value with an explicit deletion timestamp.
    Clear,
}

/// The same edit time can occur on two disconnected devices. Clears beat
/// values at the same positive time. Zero is a legacy value, never a clear.
pub fn lww_custom_cell(
    local: Option<&str>,
    local_ts: u64,
    incoming: Option<&str>,
    inc_ts: u64,
) -> CustomCellAction {
    match incoming {
        None if inc_ts > local_ts || (inc_ts == local_ts && inc_ts > 0 && local.is_some()) => {
            CustomCellAction::Clear
        }
        Some(_)
            if inc_ts > local_ts
                || (inc_ts == local_ts
                    && (local.is_some() || local_ts == 0)
                    && incoming > local) =>
        {
            CustomCellAction::Set
        }
        _ => CustomCellAction::Keep,
    }
}

pub(super) fn norm_column_kind(kind: &str) -> &'static str {
    match kind.trim().to_ascii_lowercase().as_str() {
        "yesno" | "bool" => "bool",
        "number" => "number",
        "rating" => "rating",
        "date" => "date",
        _ => "text",
    }
}

impl CustomColumnsSync {
    pub fn any(&self) -> bool {
        !self.columns.is_empty()
            || !self.values.is_empty()
            || !self.updated.is_empty()
            || !self.deleted_columns.is_empty()
    }

    /// Merge `incoming` custom columns, cell values, clear timestamps, and
    /// deleted-column tombstones into `self`. Returns `true` if `self` changed.
    pub fn merge(&mut self, incoming: &Self) -> bool {
        let mut changed = false;

        let col_is_deleted = |col: &CustomColumnDefSync, del: &BTreeMap<String, u64>| -> bool {
            let eff_ts = col.created_at.max(col.renamed_at);
            if !col.uid.is_empty()
                && del
                    .get(&col.uid)
                    .copied()
                    .is_some_and(|del_ts| del_ts > col.created_at)
            {
                return true;
            }
            let key = canonical_column_key(&col.kind, &col.name);
            del.get(&key).copied().is_some_and(|del_ts| del_ts > eff_ts)
        };

        // 1. Merge deleted-column tombstones (LWW max).
        for (key, &del_ts) in &incoming.deleted_columns {
            if key.trim().is_empty() || del_ts == 0 {
                continue;
            }
            let entry = self.deleted_columns.entry(key.clone()).or_insert(0);
            if del_ts > *entry {
                *entry = del_ts;
                changed = true;
            }
        }

        // 2. Map, rename, or create incoming columns BEFORE pruning by old name,
        //    so a UID-matched rename updates `existing.name` and survives old-name tombstones.
        let mut id_map: BTreeMap<String, String> = BTreeMap::new();
        for inc in incoming.columns.iter().take(MAX_CUSTOM_COLUMNS) {
            let clean_name = inc.name.trim();
            if clean_name.is_empty() {
                continue;
            }
            let norm_kind = norm_column_kind(&inc.kind);
            let key = canonical_column_key(norm_kind, clean_name);
            let inc_norm = CustomColumnDefSync {
                id: inc.id.clone(),
                name: clean_name.to_owned(),
                kind: norm_kind.to_owned(),
                created_at: inc.created_at,
                uid: inc.uid.clone(),
                renamed_at: inc.renamed_at,
            };
            if col_is_deleted(&inc_norm, &self.deleted_columns) {
                continue;
            }
            let matched = if !inc.uid.is_empty() {
                self.columns.iter_mut().find(|c| {
                    !c.uid.is_empty() && c.uid == inc.uid && norm_column_kind(&c.kind) == norm_kind
                })
            } else {
                None
            };
            let matched = match matched {
                Some(c) => Some(c),
                None => self
                    .columns
                    .iter_mut()
                    .find(|c| canonical_column_key(&c.kind, &c.name) == key),
            };
            if let Some(existing) = matched {
                if inc.created_at > existing.created_at {
                    existing.created_at = inc.created_at;
                    changed = true;
                }
                let adopt_uid = !inc.uid.is_empty()
                    && (existing.uid.is_empty()
                        || (inc.uid < existing.uid
                            && canonical_column_key(&existing.kind, &existing.name) == key));
                if adopt_uid {
                    existing.uid = inc.uid.clone();
                    changed = true;
                }
                if (inc.renamed_at, clean_name) > (existing.renamed_at, existing.name.as_str()) {
                    if existing.name != clean_name {
                        existing.name = clean_name.to_owned();
                    }
                    existing.renamed_at = inc.renamed_at;
                    changed = true;
                }
                id_map.insert(inc.id.clone(), existing.id.clone());
            } else if self.columns.len() < MAX_CUSTOM_COLUMNS {
                let new_id =
                    if !inc.id.trim().is_empty() && self.columns.iter().all(|c| c.id != inc.id) {
                        inc.id.clone()
                    } else {
                        let mut n = self.columns.len() + 1;
                        loop {
                            let candidate = format!("col-{n}");
                            if self.columns.iter().all(|c| c.id != candidate) {
                                break candidate;
                            }
                            n += 1;
                        }
                    };
                self.columns.push(CustomColumnDefSync {
                    id: new_id.clone(),
                    name: clean_name.to_owned(),
                    kind: norm_kind.to_owned(),
                    created_at: inc.created_at,
                    uid: inc.uid.clone(),
                    renamed_at: inc.renamed_at,
                });
                id_map.insert(inc.id.clone(), new_id);
                changed = true;
            }
        }

        // 2b. Prune local columns superseded by tombstones (after UID renames have been applied).
        let removed_ids: BTreeSet<String> = self
            .columns
            .iter()
            .filter(|col| col_is_deleted(col, &self.deleted_columns))
            .map(|col| col.id.clone())
            .collect();
        if !removed_ids.is_empty() {
            self.columns.retain(|c| !removed_ids.contains(&c.id));
            for row in self.values.values_mut() {
                row.retain(|cid, _| !removed_ids.contains(cid));
            }
            for row in self.updated.values_mut() {
                row.retain(|cid, _| !removed_ids.contains(cid));
            }
            self.values.retain(|_, row| !row.is_empty());
            self.updated.retain(|_, row| !row.is_empty());
            id_map.retain(|_, local_id| !removed_ids.contains(local_id));
            changed = true;
        }

        // 3. Merge cell values and explicit clear timestamps.
        let mut all_books: BTreeSet<&str> = BTreeSet::new();
        for bid in incoming.values.keys() {
            all_books.insert(bid.as_str());
        }
        for bid in incoming.updated.keys() {
            all_books.insert(bid.as_str());
        }
        for book_id in all_books {
            if !is_book_id(book_id) {
                continue;
            }
            let inc_val_row = incoming.values.get(book_id);
            let inc_ts_row = incoming.updated.get(book_id);
            let mut raw_col_ids: BTreeSet<&str> = BTreeSet::new();
            if let Some(m) = inc_val_row {
                for k in m.keys() {
                    raw_col_ids.insert(k.as_str());
                }
            }
            if let Some(m) = inc_ts_row {
                for k in m.keys() {
                    raw_col_ids.insert(k.as_str());
                }
            }
            for raw_col_id in raw_col_ids {
                let Some(local_col_id) = id_map.get(raw_col_id) else {
                    continue;
                };
                let inc_ts = inc_ts_row
                    .and_then(|m| m.get(raw_col_id))
                    .copied()
                    .unwrap_or(0);
                let clean = inc_val_row
                    .and_then(|m| m.get(raw_col_id))
                    .map(|s| s.trim())
                    .unwrap_or("");
                let local_val = self
                    .values
                    .get(book_id)
                    .and_then(|m| m.get(local_col_id))
                    .map(String::as_str);
                let local_ts = self
                    .updated
                    .get(book_id)
                    .and_then(|m| m.get(local_col_id))
                    .copied()
                    .unwrap_or(0);
                match lww_custom_cell(
                    local_val,
                    local_ts,
                    (!clean.is_empty()).then_some(clean),
                    inc_ts,
                ) {
                    CustomCellAction::Keep => {}
                    CustomCellAction::Set => {
                        self.values
                            .entry(book_id.to_owned())
                            .or_default()
                            .insert(local_col_id.clone(), clean.to_owned());
                        if inc_ts > 0 {
                            self.updated
                                .entry(book_id.to_owned())
                                .or_default()
                                .insert(local_col_id.clone(), inc_ts);
                        }
                        changed = true;
                    }
                    CustomCellAction::Clear => {
                        if let Some(row) = self.values.get_mut(book_id) {
                            row.remove(local_col_id);
                            if row.is_empty() {
                                self.values.remove(book_id);
                            }
                        }
                        self.updated
                            .entry(book_id.to_owned())
                            .or_default()
                            .insert(local_col_id.clone(), inc_ts);
                        changed = true;
                    }
                }
            }
        }
        changed
    }
}

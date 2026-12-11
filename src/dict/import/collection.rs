//! Yomitan Settings → Backup → Export Dictionary Collection (Dexie v1).
//! Keep references into the mapped JSON, grouping by dictionary title even
//! when tables or rows are interleaved. Only decode one bank per worker.

use super::{Dictionary, Index, Kind, MAX_BANK, MAX_TOTAL, Progress, Source, build};
use crate::dict::{format, manage};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use rayon::prelude::*;
use serde::Deserialize;
use serde_json::{Value, value::RawValue};
use std::borrow::Cow;
use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::AtomicBool;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Export<'a> {
    format_name: String,
    format_version: u32,
    #[serde(borrow)]
    data: Database<'a>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Database<'a> {
    database_name: String,
    #[serde(borrow)]
    data: Vec<Table<'a>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Table<'a> {
    table_name: String,
    #[serde(default)]
    inbound: bool,
    #[serde(borrow)]
    rows: Vec<&'a RawValue>,
}

// In compact Dexie exports most bytes are in one huge array of term
// objects. Find candidate split points near 4 MiB intervals. They are hints
// only: serde must parse both the outer document (with a marker in place
// of those rows) and every comma-separated chunk. A nested match, different
// key ordering or pretty-printed JSON can always use the ordinary parser.
fn parallel_export<'a>(bytes: &'a [u8], outer: &'a mut Vec<u8>) -> Option<Export<'a>> {
    const STEP: usize = 4 << 20;
    const NEXT: &[u8] = br#"},{"expression":"#;
    if bytes.len() < 4 * STEP {
        return None;
    }
    let cuts: Vec<_> = bytes
        .par_chunks(STEP)
        .enumerate()
        .filter_map(|(i, part)| {
            part[..part.len().min(64 << 10)]
                .windows(NEXT.len())
                .position(|w| w == NEXT)
                .map(|p| i * STEP + p + 1)
        })
        .collect();
    let start = cuts.first()? + 1;
    let end = *cuts.last()?;
    if start >= end || start + (bytes.len() - end) > 256 << 20 {
        return None;
    }
    outer.reserve(start + 4 + bytes.len() - end);
    outer.extend_from_slice(&bytes[..start]);
    outer.extend_from_slice(b"null");
    outer.extend_from_slice(&bytes[end..]);
    let mut export: Export = serde_json::from_slice(outer).ok()?;
    let terms = export
        .data
        .data
        .iter_mut()
        .find(|t| t.table_name == "terms" && t.inbound)?;
    let marker = terms
        .rows
        .iter()
        .position(|row| row.get().as_ptr() == outer[start..].as_ptr())?;
    let chunks: Option<Vec<_>> = cuts
        .par_windows(2)
        .map(|pair| parse_chunk(&bytes[pair[0] + 1..pair[1]]))
        .collect();
    terms
        .rows
        .splice(marker..=marker, chunks?.into_iter().flatten());
    Some(export)
}

fn parse_chunk(mut bytes: &[u8]) -> Option<Vec<&RawValue>> {
    let mut rows = Vec::new();
    loop {
        let mut stream = serde_json::Deserializer::from_slice(bytes).into_iter::<&RawValue>();
        rows.push(stream.next()?.ok()?);
        bytes = &bytes[stream.byte_offset()..];
        if bytes.is_empty() {
            return Some(rows);
        }
        bytes = bytes.strip_prefix(b",")?;
    }
}

// Dexie stores inline-key records as objects and out-of-line records as
// [key, object]. Typeson wraps a pair carrying type annotations in "$".
fn record(row: &RawValue) -> Result<&RawValue, String> {
    #[derive(Deserialize)]
    struct Wrapped<'a> {
        #[serde(rename = "$", borrow)]
        pair: Option<(serde::de::IgnoredAny, &'a RawValue)>,
    }
    let s = row.get();
    if s.starts_with('[') {
        let (_, value): (serde::de::IgnoredAny, &RawValue) =
            serde_json::from_str(s).map_err(|e| e.to_string())?;
        Ok(value)
    } else {
        let wrapped: Wrapped = serde_json::from_str(s).map_err(|e| e.to_string())?;
        Ok(wrapped.pair.map_or(row, |(_, value)| value))
    }
}

#[derive(Default)]
struct Rows<'a> {
    terms: Vec<&'a RawValue>,
    meta: Vec<&'a RawValue>,
    media: Vec<&'a RawValue>,
}

impl Rows<'_> {
    fn install(self, root: &Path, index: &Index, styles: String) -> Result<bool, String> {
        if self.terms.is_empty() && self.meta.is_empty() {
            return Ok(false);
        }
        let mut chunks = Vec::new();
        let mut banks = Vec::new();
        let mut total = 0u64;
        for rows in [&self.terms, &self.meta, &self.media] {
            for row in rows {
                let size = row.get().len() as u64;
                total += size;
                if size > MAX_BANK || total > MAX_TOTAL {
                    return Err("collection exceeds dictionary size limits".into());
                }
            }
        }
        for (rows, terms) in [(&self.terms, true), (&self.meta, false)] {
            let mut rest = rows.as_slice();
            while !rest.is_empty() {
                let mut len = 0;
                let mut bytes = 0;
                while len < rest.len() && len < 10_000 && bytes < 4 << 20 {
                    bytes += rest[len].get().len();
                    len += 1;
                }
                banks.push((chunks.len(), if terms { Kind::Term } else { Kind::Meta }));
                chunks.push(&rest[..len]);
                rest = &rest[len..];
            }
        }
        let dict = Dictionary {
            index,
            styles,
            source: Source::Collection {
                banks: &chunks,
                media: &self.media,
            },
            banks,
            media: (0..self.media.len()).collect(),
            zip_size: None,
        };
        let id = format::new_id();
        let tmp = manage::tmp_dir(root, &id);
        let result = (|| {
            let m = build(dict, &tmp, &Progress::default(), &AtomicBool::new(false))?;
            if m.terms == 0 && m.freqs == 0 {
                return Ok(false);
            }
            manage::swap(root, &id)?;
            if let Err(e) = manage::add_to_manifest(root, &id) {
                let _ = std::fs::remove_dir_all(root.join(&id));
                return Err(e);
            }
            Ok(true)
        })();
        if result != Ok(true) {
            let _ = std::fs::remove_dir_all(tmp);
        }
        result
    }
}

pub(super) fn decode_media(row: &RawValue, bytes: &mut Vec<u8>) -> Result<String, String> {
    #[derive(Deserialize)]
    struct Media<'a> {
        path: String,
        #[serde(borrow)]
        content: Cow<'a, str>,
    }
    let image: Media = serde_json::from_str(row.get()).map_err(|e| format!("media: {e}"))?;
    STANDARD
        .decode_vec(image.content.as_bytes(), bytes)
        .map_err(|e| format!("{}: {e}", image.path))?;
    Ok(image.path)
}

/// Append new dictionaries in export order. Each is staged and committed
/// separately, so a failed dictionary doesn't undo earlier successes.
pub fn import(root: &Path, path: &Path, status: impl Fn(String)) -> Result<String, String> {
    let file = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    // Safety: as with ZIP imports, the selected backup must stay unchanged
    // while borrowed rows point into the read-only mapping.
    let map = unsafe { memmap2::Mmap::map(&file) }.map_err(|e| e.to_string())?;
    let bytes = map.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&map);
    const WRONG_FILE: &str =
        "Choose the JSON from Yomitan → Settings → Backup → Export Dictionary Collection";
    let mut outer = Vec::new();
    let export = match parallel_export(bytes, &mut outer) {
        Some(export) => export,
        None => {
            serde_json::from_slice::<Export>(bytes).map_err(|e| format!("{WRONG_FILE} ({e})"))?
        }
    };
    if export.format_name != "dexie" || export.data.database_name != "dict" {
        return Err(WRONG_FILE.into());
    }
    if export.format_version != 1 {
        return Err(format!(
            "Unsupported Dexie export version {}",
            export.format_version
        ));
    }

    #[derive(Deserialize)]
    struct Owner<'a> {
        #[serde(borrow)]
        dictionary: Cow<'a, str>,
    }
    let mut summaries = Vec::new();
    let mut grouped: HashMap<Cow<str>, Rows> = HashMap::new();
    for table in export.data.data {
        let name = table.table_name.as_str();
        if !matches!(name, "dictionaries" | "terms" | "termMeta" | "media") {
            continue;
        }
        status(format!("Reading Yomitan {name}…"));
        if name == "dictionaries" {
            for row in table.rows {
                let row = if table.inbound { row } else { record(row)? };
                let summary: Value = serde_json::from_str(row.get()).map_err(|e| e.to_string())?;
                let index = Index::from_value(&summary)?;
                summaries.push((index, summary));
            }
            continue;
        }
        // Collect chunks in input order to preserve each dictionary's sense order.
        let groups: Result<Vec<_>, String> = table
            .rows
            .par_chunks(4096)
            .map(|chunk| {
                let mut by_title = HashMap::<_, Vec<_>>::new();
                for &row in chunk {
                    let row = if table.inbound { row } else { record(row)? };
                    let owner: Owner =
                        serde_json::from_str(row.get()).map_err(|e| format!("{name}: {e}"))?;
                    by_title.entry(owner.dictionary).or_default().push(row);
                }
                Ok(by_title)
            })
            .collect();
        for chunk in groups? {
            for (title, items) in chunk {
                let rows = grouped.entry(title).or_default();
                match name {
                    "terms" => rows.terms.extend(items),
                    "termMeta" => rows.meta.extend(items),
                    "media" => rows.media.extend(items),
                    _ => unreachable!(),
                }
            }
        }
    }

    let total = summaries.len();
    if total == 0 {
        return Err("No dictionaries found in this collection".into());
    }
    let (mut imported, mut existing, mut unsupported) = (0, 0, 0);
    let mut failures = Vec::new();
    for (i, (index, summary)) in summaries.into_iter().enumerate() {
        let title = &index.title;
        if manage::existing(root, &index).is_some() {
            existing += 1;
            continue;
        }
        if summary["importSuccess"] == false {
            failures.push(format!("{title} was incomplete in Yomitan"));
            continue;
        }
        status(format!("Importing {} of {total} · {title}…", i + 1));
        let styles = summary["styles"].as_str().unwrap_or_default().to_owned();
        let rows = grouped.remove(title.as_str()).unwrap_or_default();
        match rows.install(root, &index, styles) {
            Ok(true) => imported += 1,
            Ok(false) => unsupported += 1,
            Err(e) => failures.push(format!("{title}: {e}")),
        }
    }
    let mut msg = format!("Imported {imported} of {total}");
    if existing > 0 {
        msg.push_str(&format!(" · {existing} already installed"));
    }
    if unsupported > 0 {
        msg.push_str(&format!(" · {unsupported} without supported entries"));
    }
    if let Some(first) = failures.first() {
        msg.push_str(&format!(" · {} failed ({first})", failures.len()));
    }
    Ok(msg)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dict::{format::Manifest, lookup::Engine, store};
    use std::fs;

    // Exported by dexie-export-import 4.1.4 using Yomitan's IndexedDB schema.
    const SAMPLE: &str = include_str!("../../../tests/data/yomitan-collection.json");

    #[test]
    fn parallel_chunks_preserve_every_row_and_validate_the_boundaries() {
        use std::fmt::Write;
        let mut text = String::from(
            r#"{"formatName":"dexie","formatVersion":1,"data":{"databaseName":"dict","data":[{"tableName":"terms","inbound":true,"rows":["#,
        );
        let gloss = "字".repeat(1500);
        for id in 0..4096 {
            if id != 0 {
                text.push(',');
            }
            write!(
                text,
                r#"{{"expression":"{id}","dictionary":"A","glossary":["{gloss}"]}}"#
            )
            .unwrap();
        }
        text.push_str("]}]}}");
        let mut outer = Vec::new();
        let parsed = parallel_export(text.as_bytes(), &mut outer).unwrap();
        let rows = &parsed.data.data[0].rows;
        assert_eq!(rows.len(), 4096);
        for (i, row) in rows.iter().enumerate() {
            assert!(row.get().starts_with(&format!(r#"{{"expression":"{i}","#)));
        }
        assert!(parse_chunk(br#"{"a":1},,{"a":2}"#).is_none());
        assert!(parse_chunk(br#"{"a":1},{"a":2"#).is_none());
        assert!(parse_chunk(br#"{"a":1},"#).is_none());
    }

    #[test]
    fn imports_dexie_export_and_preserves_installed_dictionaries() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let backup = root.join("collection.json");
        fs::write(&backup, SAMPLE).unwrap();
        let msg = import(root, &backup, |_| {}).unwrap();
        assert_eq!(msg, "Imported 3 of 4 · 1 without supported entries");
        let list = manage::list(root);
        let titles: Vec<_> = list
            .iter()
            .map(|(_, m)| m.as_ref().unwrap().title.as_str())
            .collect();
        assert_eq!(titles, ["Words", "Ranks", "IPA"]);
        let words = list[0].1.as_ref().unwrap();
        assert_eq!(words.revision, "2");
        assert!(words.styles.contains("data-sc-x"));
        assert!(words.update.is_some() && words.source.is_none());
        assert_eq!(
            store::read_media(&root.join(&list[0].0.id), "img/a.png").as_deref(),
            Some(&b"\x89PNG"[..])
        );
        let (mut engine, errors) = Engine::load(root, None);
        assert!(errors.is_empty(), "{errors:?}");
        let lookup = engine.lookup("说话");
        let group = &lookup.groups[0];
        assert_eq!(group.reading, "shuō huà");
        let gloss = group.parts[0].glossaries[0].json.as_ref().unwrap();
        assert!(gloss.contains("to speak") && gloss.contains("img/a.png"));
        assert_eq!(group.freqs[0].values[0].value, 194);
        assert_eq!(engine.pron("국물"), ["궁물"]);

        manage::edit_manifest(root, |m| {
            m.dicts.swap(0, 1);
            m.dicts[1].enabled = false;
            m.dicts[0].collapsed = true;
        })
        .unwrap();
        let before = Manifest::load(root);
        // Same update URL but new title. The other dictionaries match by title.
        fs::write(&backup, SAMPLE.replace("Words", "Words [3]")).unwrap();
        let msg = import(root, &backup, |_| {}).unwrap();
        assert!(msg.contains("3 already installed"), "{msg}");
        assert_eq!(Manifest::load(root), before);
    }

    #[test]
    fn invalid_collection_leaves_library_untouched() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let backup = root.join("bad.json");
        for bad in [
            r#"{"version":1,"options":{"profiles":[]}}"#.to_owned(),
            SAMPLE.replace("\"dict\"", "\"other\""),
            SAMPLE.replace("\"formatVersion\": 1", "\"formatVersion\": 2"),
            SAMPLE.trim_end().trim_end_matches('}').to_owned(),
        ] {
            fs::write(&backup, bad).unwrap();
            assert!(import(root, &backup, |_| {}).is_err());
            assert_eq!(fs::read_dir(root).unwrap().count(), 1);
        }
    }

    #[test]
    fn bad_dictionary_leaves_no_staging_files_and_others_still_import() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let backup = root.join("mixed.json");
        fs::write(&backup, SAMPLE.replace("iVBORw==", "invalid!")).unwrap();
        let msg = import(root, &backup, |_| {}).unwrap();
        assert!(
            msg.contains("Imported 2 of 4") && msg.contains("1 failed (Words"),
            "{msg}"
        );
        assert_eq!(Manifest::load(root).dicts.len(), 2);
        assert_eq!(fs::read_dir(root).unwrap().count(), 4);
    }
}

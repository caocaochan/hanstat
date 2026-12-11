//! Simulate Yomitan's Dexie export from local v3 ZIPs, then benchmark the
//! desktop importer in a fresh temporary library. No installed data is used.
//! cargo run --release --example bench_collection -- <zip-dir> 3 target/collection.json
//! cargo run --release --example bench_collection -- target/collection.json
use base64::{Engine as _, engine::general_purpose::STANDARD};
use hanstat::dict::{import::collection, lookup::Engine, manage};
use rayon::prelude::*;
use serde_json::{Value, json, value::RawValue};
use std::io::{BufWriter, Read, Write};
use std::path::Path;
use std::time::Instant;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    match &args[..] {
        [file] => bench(Path::new(file)),
        [dir, copies, file] => generate(
            Path::new(dir),
            copies.to_string_lossy().parse()?,
            Path::new(file),
        ),
        _ => Err("expected <collection.json> or <zip-dir> <copies> <new-collection.json>".into()),
    }
}

fn bench(file: &Path) -> Result<()> {
    let dir = tempfile::tempdir_in("target")?;
    let root = dir.path();
    let size = file.metadata()?.len();
    let start = Instant::now();
    let msg = collection::import(root, file, |s| {
        eprintln!("{:.3}s {s}", start.elapsed().as_secs_f64())
    })?;
    let elapsed = start.elapsed().as_secs_f64();
    let list = manage::list(root);
    let mut totals = [0; 4];
    for (_, m) in &list {
        let m = m.as_ref().unwrap();
        totals[0] += m.terms;
        totals[1] += m.freqs;
        totals[2] += m.media;
        totals[3] += m.bytes;
    }
    let reload = Instant::now();
    let (engine, errors) = Engine::load(root, None);
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(engine.dicts.len(), list.len());
    println!(
        "{msg} in {elapsed:.3}s ({:.1} MiB/s), engine load {:.3}s",
        size as f64 / 1048576.0 / elapsed,
        reload.elapsed().as_secs_f64()
    );
    println!(
        "Input {size} bytes, {} terms, {} frequencies, {} media, {} bytes indexed",
        totals[0], totals[1], totals[2], totals[3]
    );
    Ok(())
}

// Typeson labels every nested glossary array, a significant fraction of
// the bytes in exports of structured dictionaries.
fn arrays(v: &Value, path: &str, types: &mut Value) {
    match v {
        Value::Array(a) => {
            types[path] = "arrayNonindexKeys".into();
            for (i, child) in a.iter().enumerate() {
                if child.is_object() || child.is_array() {
                    arrays(child, &format!("{path}.{i}"), types);
                }
            }
        }
        Value::Object(o) => {
            for (k, child) in o {
                if child.is_object() || child.is_array() {
                    arrays(child, &format!("{path}.{k}"), types);
                }
            }
        }
        _ => {}
    }
}

fn encode_rows(rows: &[&RawValue], offset: u64, title: &str, terms: bool) -> Result<Vec<u8>> {
    let mut buf = Vec::new();
    for (n, row) in rows.iter().enumerate() {
        let id = offset + n as u64 + 1;
        if id > 1 {
            buf.push(b',');
        }
        let fields: Vec<&RawValue> = serde_json::from_str(row.get())?;
        match fields.as_slice() {
            [expr, reading, tags, rules, score, gloss, seq, term_tags] if terms => {
                let mut types = json!({});
                arrays(&serde_json::from_str(gloss.get())?, "glossary", &mut types);
                let reading = if reading.get() == "\"\"" {
                    expr
                } else {
                    reading
                };
                write!(
                    buf,
                    r#"{{"expression":{expr},"reading":{reading},"definitionTags":{tags},"rules":{rules},"score":{score},"glossary":{gloss},"sequence":{seq},"termTags":{term_tags},"dictionary":{title},"id":{id},"$types":{types}}}"#
                )?;
            }
            [expr, mode, data] if !terms => {
                write!(
                    buf,
                    r#"{{"$":[{id},{{"expression":{expr},"mode":{mode},"data":{data},"dictionary":{title}}}],"$types":{{"$":{{"":"arrayNonindexKeys"}}}}}}"#
                )?;
            }
            _ => return Err(format!("Expected a v3 bank row in {title}").into()),
        }
    }
    Ok(buf)
}

fn generate(dir: &Path, copies: usize, file: &Path) -> Result<()> {
    let mut paths: Vec<_> = std::fs::read_dir(dir)?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"))
        })
        .collect();
    paths.sort();
    if paths.is_empty() || copies == 0 {
        return Err("no dictionaries".into());
    }
    let mut out = BufWriter::new(std::fs::File::create_new(file)?);
    let mut dictionaries = Vec::new();
    for copy in 1..=copies {
        for p in &paths {
            let mut z = zip::ZipArchive::new(std::fs::File::open(p)?)?;
            let mut index: Value = serde_json::from_reader(z.by_name("index.json")?)?;
            let title = format!("{} #{copy}", index["title"].as_str().unwrap());
            index["title"] = title.clone().into();
            index["isUpdatable"] = false.into();
            if let Ok(mut css) = z.by_name("styles.css") {
                index["styles"] = std::io::read_to_string(&mut css)?.into();
            }
            dictionaries.push((title, p, index));
        }
    }
    out.write_all(br#"{"formatName":"dexie","formatVersion":1,"data":{"databaseName":"dict","databaseVersion":6,"data":["#)?;
    let mut tables = Vec::new();
    for table in ["dictionaries", "media", "termMeta", "terms"] {
        let inbound = matches!(table, "terms" | "media");
        if !tables.is_empty() {
            out.write_all(b",")?;
        }
        write!(
            out,
            r#"{{"tableName":"{table}","inbound":{inbound},"rows":["#
        )?;
        let mut count = 0u64;
        for (title, p, index) in &dictionaries {
            if table == "dictionaries" {
                if count > 0 {
                    out.write_all(b",")?;
                }
                count += 1;
                serde_json::to_writer(
                    &mut out,
                    &json!({"$":[count,index],"$types":{"$":{"":"arrayNonindexKeys"}}}),
                )?;
                continue;
            }
            let mut z = zip::ZipArchive::new(std::io::BufReader::new(std::fs::File::open(p)?))?;
            for i in 0..z.len() {
                let mut f = z.by_index(i)?;
                let name = f.name()?.to_string();
                if table == "media" {
                    if !name.ends_with('/') && !name.ends_with(".json") && name != "styles.css" {
                        let mut bytes = Vec::new();
                        f.read_to_end(&mut bytes)?;
                        if count > 0 {
                            out.write_all(b",")?;
                        }
                        count += 1;
                        serde_json::to_writer(
                            &mut out,
                            &json!({"id":count,"dictionary":title,"path":name,"content":STANDARD.encode(bytes),"$types":{"content":"arraybuffer"}}),
                        )?;
                    }
                    continue;
                }
                if !name.starts_with(if table == "terms" {
                    "term_bank_"
                } else {
                    "term_meta_bank_"
                }) {
                    continue;
                }
                let mut bytes = Vec::new();
                f.read_to_end(&mut bytes)?;
                let rows: Vec<&RawValue> = serde_json::from_slice(&bytes)?;
                let title_json = serde_json::to_string(title)?;
                let chunks: Vec<_> = rows
                    .par_chunks(256)
                    .enumerate()
                    .map(|(chunk, rows)| {
                        encode_rows(
                            rows,
                            count + (chunk * 256) as u64,
                            &title_json,
                            table == "terms",
                        )
                    })
                    .collect();
                for chunk in chunks {
                    out.write_all(&chunk?)?;
                }
                count += rows.len() as u64;
            }
            eprintln!("{table} {title} ({count} rows so far)");
        }
        out.write_all(b"]}")?;
        tables.push(json!({"name":table,"rowCount":count}));
    }
    out.write_all(br#"],"tables":"#)?;
    serde_json::to_writer(&mut out, &tables)?;
    out.write_all(b"}}")?;
    out.flush()?;
    Ok(())
}

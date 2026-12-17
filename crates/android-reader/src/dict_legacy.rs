//! Dictionaries imported by Android releases before 2026.12.15, which had
//! their own store format (`manifest.json` and store versions 1–3). On the
//! first open, each one is turned back into a Yomitan zip and imported into
//! the shared store (`hanstat_dict`), keeping its order and on/off state, so
//! nothing has to be imported again by hand.
//!
//! What an old store can't give back: definition and term tags were stored
//! joined (all become definition tags), sequence numbers and pitch or kanji
//! banks were never kept. Everything else is as the zip had it.

use std::fs::{self, File};
use std::io::{BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

const MANIFEST: &str = "manifest.json";
/// Old stores: v1 zlib blocks of plain text, v2 zstd blocks of raw JSON,
/// v3 v2 plus rule identifiers.
const V1: u32 = 1;
const V3: u32 = 3;
/// The value of a frequency record that holds a pronunciation.
const IPA_VALUE_SENTINEL: i32 = i32::MIN;
/// Terms per rebuilt term bank.
const BANK_TERMS: usize = 20_000;

#[derive(serde::Deserialize)]
struct OldManifest {
    #[serde(default)]
    entries: Vec<OldEntry>,
}

#[derive(serde::Deserialize, serde::Serialize, Clone)]
struct OldEntry {
    id: String,
    enabled: bool,
}

#[derive(serde::Deserialize)]
struct OldMeta {
    version: u32,
    title: String,
    #[serde(default)]
    revision: String,
    #[serde(default)]
    author: String,
    #[serde(default)]
    source_language: String,
    #[serde(default)]
    index_url: String,
    #[serde(default)]
    download_url: String,
}

/// Whether `root` holds old stores to move ([`migrate`]).
pub(crate) fn pending(root: &Path) -> bool {
    root.join(MANIFEST).exists()
}

/// Move every old store in `root` into the shared store, in order. Each one
/// is gone from the old list once it is moved (or found unreadable), so an
/// interrupted move goes on where it stopped. Returns the titles that could
/// not be moved.
pub(crate) fn migrate(root: &Path) -> Vec<String> {
    let mut failed = Vec::new();
    let Ok(bytes) = fs::read(root.join(MANIFEST)) else {
        return failed;
    };
    let mut entries = serde_json::from_slice::<OldManifest>(&bytes)
        .map(|m| m.entries)
        .unwrap_or_default();
    while let Some(entry) = entries.first().cloned() {
        let dir = root.join(&entry.id);
        let zip = root.join(format!(".legacy-{}.zip", entry.id));
        let moved = rebuild_zip(&dir, &zip).and_then(|title| {
            let (id, _) = hanstat_dict::manage::install(
                root,
                &zip,
                None,
                &hanstat_dict::import::Progress::default(),
                &AtomicBool::new(false),
                |_| Ok(()),
            )
            .map_err(|e| format!("{title}: {e}"))?;
            if !entry.enabled {
                hanstat_dict::manage::edit_manifest(root, |m| {
                    if let Some(d) = m.dicts.iter_mut().find(|d| d.id == id) {
                        d.enabled = false;
                    }
                })?;
            }
            Ok(())
        });
        if let Err(e) = moved {
            failed.push(e);
        }
        let _ = fs::remove_file(&zip);
        let _ = fs::remove_dir_all(&dir);
        entries.remove(0);
        let rest = serde_json::json!({ "entries": entries });
        let _ = fs::write(root.join(MANIFEST), serde_json::to_vec(&rest).unwrap());
    }
    let _ = fs::remove_file(root.join(MANIFEST));
    // An update or import cut short by the old engine.
    if let Ok(list) = fs::read_dir(root) {
        for e in list.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with(".update-") || name.starts_with(".import-") {
                let _ = fs::remove_dir_all(e.path());
                let _ = fs::remove_file(e.path());
            }
        }
    }
    failed
}

/// Write the old store in `dir` out as a Yomitan zip at `zip`. Returns its
/// title.
fn rebuild_zip(dir: &Path, zip: &Path) -> Result<String, String> {
    let meta: OldMeta = fs::read(dir.join("meta.json"))
        .map_err(|e| format!("{}: {e}", dir.display()))
        .and_then(|b| serde_json::from_slice(&b).map_err(|e| format!("{}: {e}", dir.display())))?;
    if !(V1..=V3).contains(&meta.version) {
        return Err(format!("{}: store version {}", meta.title, meta.version));
    }
    let title = meta.title.clone();
    let file = File::create(zip).map_err(|e| format!("{}: {e}", zip.display()))?;
    let mut z = zip::ZipWriter::new(BufWriter::with_capacity(1 << 20, file));
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Stored)
        .large_file(true);
    let err = |e: &dyn std::fmt::Display| format!("{title}: {e}");

    let mut index = serde_json::json!({
        "title": meta.title,
        "revision": meta.revision,
        "format": 3,
    });
    if !meta.author.is_empty() {
        index["author"] = meta.author.clone().into();
    }
    if !meta.source_language.is_empty() {
        index["sourceLanguage"] = meta.source_language.clone().into();
    }
    if !meta.index_url.is_empty() && !meta.download_url.is_empty() {
        index["isUpdatable"] = true.into();
        index["indexUrl"] = meta.index_url.clone().into();
        index["downloadUrl"] = meta.download_url.clone().into();
    }
    z.start_file("index.json", opts).map_err(|e| err(&e))?;
    z.write_all(index.to_string().as_bytes())
        .map_err(|e| err(&e))?;
    if let Ok(css) = fs::read(dir.join("styles.css")) {
        z.start_file("styles.css", opts).map_err(|e| err(&e))?;
        z.write_all(&css).map_err(|e| err(&e))?;
    }

    // Terms: one key per record, so the key index lists every record.
    let keys = read_or_empty(&dir.join("keys.idx"));
    let terms = read_or_empty(&dir.join("terms.bin"));
    let gloss_idx = read_or_empty(&dir.join("gloss.idx"));
    let gloss_bin = read_or_empty(&dir.join("gloss.bin"));
    let mut offsets: Vec<u64> = keys
        .as_chunks::<16>()
        .0
        .iter()
        .map(|k| u64::from_le_bytes(k[8..16].try_into().unwrap()))
        .collect();
    offsets.sort_unstable();
    offsets.dedup();
    let mut blocks: (u32, Vec<u8>) = (u32::MAX, Vec::new());
    let mut bank = String::new();
    let (mut n_bank, mut in_bank) = (0, 0);
    let flush = |z: &mut zip::ZipWriter<BufWriter<File>>, bank: &mut String, n: &mut usize| {
        if bank.is_empty() {
            return Ok(());
        }
        bank.push(']');
        *n += 1;
        z.start_file(format!("term_bank_{n}.json"), opts)
            .map_err(|e| e.to_string())?;
        z.write_all(bank.as_bytes()).map_err(|e| e.to_string())?;
        bank.clear();
        Ok::<(), String>(())
    };
    for off in offsets {
        let mut p = off as usize;
        let rec = (|| {
            let expr = read_str(&terms, &mut p)?;
            let reading = read_str(&terms, &mut p)?;
            let tags = read_str(&terms, &mut p)?;
            let score = read_i32(&terms, &mut p)?;
            let block = read_u32(&terms, &mut p)?;
            let g_off = read_u32(&terms, &mut p)? as usize;
            let g_len = read_u32(&terms, &mut p)? as usize;
            let rules = if meta.version >= V3 {
                read_str(&terms, &mut p)?
            } else {
                ""
            };
            Some((expr, reading, tags, score, block, g_off, g_len, rules))
        })();
        let Some((expr, reading, tags, score, block, g_off, g_len, rules)) = rec else {
            continue;
        };
        if blocks.0 != block {
            blocks = (
                block,
                read_block(&gloss_idx, &gloss_bin, block, meta.version).unwrap_or_default(),
            );
        }
        let Some(raw) = blocks.1.get(g_off..g_off + g_len) else {
            continue;
        };
        let glossary = if meta.version == V1 {
            // Plain lines.
            let lines: Vec<&str> = std::str::from_utf8(raw)
                .unwrap_or_default()
                .split('\n')
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .collect();
            serde_json::to_string(&lines).unwrap()
        } else {
            match std::str::from_utf8(raw) {
                Ok(s) => s.to_owned(),
                Err(_) => continue,
            }
        };
        bank.push(if in_bank == 0 { '[' } else { ',' });
        bank.push_str(
            serde_json::to_string(&(expr, reading, tags, rules, score))
                .unwrap()
                .trim_end_matches(']'),
        );
        bank.push(',');
        bank.push_str(&glossary);
        bank.push_str(",0,\"\"]");
        in_bank += 1;
        if in_bank == BANK_TERMS {
            flush(&mut z, &mut bank, &mut n_bank).map_err(|e| err(&e))?;
            in_bank = 0;
        }
    }
    flush(&mut z, &mut bank, &mut n_bank).map_err(|e| err(&e))?;

    // Frequencies and pronunciations.
    let freq_keys = read_or_empty(&dir.join("freq.idx"));
    let freq = read_or_empty(&dir.join("freq.bin"));
    let mut offsets: Vec<u64> = freq_keys
        .as_chunks::<16>()
        .0
        .iter()
        .map(|k| u64::from_le_bytes(k[8..16].try_into().unwrap()))
        .collect();
    offsets.sort_unstable();
    offsets.dedup();
    let mut rows: Vec<serde_json::Value> = Vec::new();
    for off in offsets {
        let mut p = off as usize;
        let rec = (|| {
            Some((
                read_str(&freq, &mut p)?,
                read_str(&freq, &mut p)?,
                read_str(&freq, &mut p)?,
                read_i32(&freq, &mut p)?,
            ))
        })();
        let Some((expr, reading, display, value)) = rec else {
            continue;
        };
        let ipa = value == IPA_VALUE_SENTINEL
            || (value == 0 && !display.chars().any(|c| c.is_ascii_digit()));
        let data = if ipa {
            let ipa_reading = if reading.is_empty() { expr } else { reading };
            serde_json::json!({
                "reading": ipa_reading,
                "transcriptions": [{ "ipa": display }]
            })
        } else if !reading.is_empty() {
            serde_json::json!({
                "reading": reading,
                "frequency": { "value": value, "displayValue": display }
            })
        } else {
            serde_json::json!({ "value": value, "displayValue": display })
        };
        rows.push(serde_json::json!([
            expr,
            if ipa { "ipa" } else { "freq" },
            data
        ]));
    }
    for (i, chunk) in rows.chunks(BANK_TERMS).enumerate() {
        z.start_file(format!("term_meta_bank_{}.json", i + 1), opts)
            .map_err(|e| err(&e))?;
        z.write_all(serde_json::to_string(chunk).unwrap().as_bytes())
            .map_err(|e| err(&e))?;
    }
    z.finish()
        .and_then(|mut w| w.flush().map_err(Into::into))
        .map_err(|e| err(&e))?;
    Ok(title)
}

fn read_or_empty(p: &PathBuf) -> Vec<u8> {
    fs::read(p).unwrap_or_default()
}

/// Glossary block `block`: zstd (v2+) or zlib (v1).
fn read_block(idx: &[u8], bin: &[u8], block: u32, version: u32) -> Option<Vec<u8>> {
    let pos = (block as usize).checked_mul(16)?;
    let e = idx.get(pos..pos + 16)?;
    let off = u64::from_le_bytes(e[0..8].try_into().ok()?) as usize;
    let comp = u32::from_le_bytes(e[8..12].try_into().ok()?) as usize;
    let raw = u32::from_le_bytes(e[12..16].try_into().ok()?) as usize;
    let data = bin.get(off..off + comp)?;
    if version == V1 {
        let mut out = Vec::with_capacity(raw);
        flate2::read::ZlibDecoder::new(data)
            .read_to_end(&mut out)
            .ok()?;
        Some(out)
    } else {
        zstd::bulk::decompress(data, raw).ok()
    }
}

fn read_str<'a>(b: &'a [u8], p: &mut usize) -> Option<&'a str> {
    let len = u16::from_le_bytes(b.get(*p..*p + 2)?.try_into().ok()?) as usize;
    let s = std::str::from_utf8(b.get(*p + 2..*p + 2 + len)?).ok()?;
    *p += 2 + len;
    Some(s)
}

fn read_i32(b: &[u8], p: &mut usize) -> Option<i32> {
    let v = i32::from_le_bytes(b.get(*p..*p + 4)?.try_into().ok()?);
    *p += 4;
    Some(v)
}

fn read_u32(b: &[u8], p: &mut usize) -> Option<u32> {
    let v = u32::from_le_bytes(b.get(*p..*p + 4)?.try_into().ok()?);
    *p += 4;
    Some(v)
}

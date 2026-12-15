//! Builds a Yomitan pitch-accent dictionary from Kanjium's `accents.txt`
//! (<https://github.com/mifunetoshiro/kanjium>, CC BY-SA 4.0), as the
//! release build is to ship it (Japanese plan §5.4).
//!
//! `accents.txt` rows: word, reading (empty: the word is its own kana
//! reading), downstep positions separated by commas, some tagged with parts
//! of speech (`(副)1,(形動)0`); the tags are dropped.
//!
//! cargo run --example kanjium_pitch -- accents.txt out.zip [revision]

use std::io::Write;

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (Some(src), Some(out)) = (args.first(), args.get(1)) else {
        return Err("usage: kanjium_pitch <accents.txt> <out.zip> [revision]".into());
    };
    let revision = args.get(2).cloned().unwrap_or_else(|| "kanjium".into());
    let text = std::fs::read_to_string(src).map_err(|e| format!("{src}: {e}"))?;
    let mut rows: Vec<serde_json::Value> = Vec::new();
    let mut skipped = 0;
    for line in text.lines() {
        let mut cols = line.split('\t');
        let (Some(word), Some(reading), Some(positions)) = (cols.next(), cols.next(), cols.next())
        else {
            skipped += 1;
            continue;
        };
        let word = word.trim();
        let reading = if reading.trim().is_empty() {
            word
        } else {
            reading.trim()
        };
        let mut seen: Vec<u32> = Vec::new();
        for p in positions.split(',') {
            // `(副;名)1`: the part-of-speech tag goes.
            let p = p.rsplit(')').next().unwrap_or(p).trim();
            if let Ok(n) = p.parse::<u32>()
                && !seen.contains(&n)
            {
                seen.push(n);
            }
        }
        if word.is_empty() || seen.is_empty() {
            skipped += 1;
            continue;
        }
        let pitches: Vec<serde_json::Value> = seen
            .iter()
            .map(|&n| serde_json::json!({ "position": n }))
            .collect();
        rows.push(serde_json::json!([
            word,
            "pitch",
            { "reading": reading, "pitches": pitches }
        ]));
    }
    let index = serde_json::json!({
        "title": "Kanjium Pitch Accents",
        "revision": revision,
        "format": 3,
        "sourceLanguage": "ja",
        "author": "mifunetoshiro (Kanjium)",
        "url": "https://github.com/mifunetoshiro/kanjium",
        "attribution": "Kanjium (https://github.com/mifunetoshiro/kanjium), CC BY-SA 4.0. Converted to a Yomitan pitch dictionary by 夜读; part-of-speech tags dropped.",
        "description": "Pitch accents (downstep positions) of Japanese words, from Kanjium's accents.txt."
    });
    let f = std::fs::File::create(out).map_err(|e| format!("{out}: {e}"))?;
    let mut w = zip::ZipWriter::new(f);
    let opts = zip::write::SimpleFileOptions::default();
    w.start_file("index.json", opts)
        .map_err(|e| e.to_string())?;
    w.write_all(index.to_string().as_bytes())
        .map_err(|e| e.to_string())?;
    for (i, chunk) in rows.chunks(10_000).enumerate() {
        w.start_file(format!("term_meta_bank_{}.json", i + 1), opts)
            .map_err(|e| e.to_string())?;
        let json = serde_json::to_string(chunk).map_err(|e| e.to_string())?;
        w.write_all(json.as_bytes()).map_err(|e| e.to_string())?;
    }
    w.finish().map_err(|e| e.to_string())?;
    println!("{} words, {skipped} lines skipped → {out}", rows.len());
    Ok(())
}

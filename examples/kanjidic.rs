//! Builds a Yomitan kanji dictionary from EDRDG's KANJIDIC2
//! (<https://www.edrdg.org/kanjidic/kanjd2index_legacy.html>, CC BY-SA 4.0),
//! as the release build is to ship it (Japanese plan §5.4).
//!
//! Each character with Japanese readings or English meanings becomes a
//! format 3 `kanji_bank` row: on readings, kun readings, tags (jouyou /
//! jinmeiyou), English meanings, and strokes, grade, old JLPT level and
//! newspaper frequency rank as stats. Other languages' meanings, nanori and
//! the dictionary index numbers are left out.
//!
//! cargo run --example kanjidic -- kanjidic2.xml out.zip

use std::io::Write;

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (Some(src), Some(out)) = (args.first(), args.get(1)) else {
        return Err("usage: kanjidic <kanjidic2.xml> <out.zip>".into());
    };
    let text = std::fs::read_to_string(src).map_err(|e| format!("{src}: {e}"))?;
    // The file has an internal DTD subset.
    let opts = roxmltree::ParsingOptions {
        allow_dtd: true,
        ..Default::default()
    };
    let doc = roxmltree::Document::parse_with_options(&text, opts).map_err(|e| e.to_string())?;
    let root = doc.root_element();
    let version = root
        .descendants()
        .find(|n| n.has_tag_name("database_version"))
        .and_then(|n| n.text())
        .unwrap_or("kanjidic2")
        .to_owned();

    let mut rows: Vec<serde_json::Value> = Vec::new();
    let mut skipped = 0;
    for ch in root.children().filter(|n| n.has_tag_name("character")) {
        let child_text = |tag: &str| {
            ch.descendants()
                .find(|n| n.has_tag_name(tag))
                .and_then(|n| n.text())
                .map(str::to_owned)
        };
        let Some(literal) = child_text("literal") else {
            skipped += 1;
            continue;
        };
        let mut on = Vec::new();
        let mut kun = Vec::new();
        let mut meanings = Vec::new();
        for n in ch.descendants() {
            let Some(t) = n.text().map(str::trim).filter(|t| !t.is_empty()) else {
                continue;
            };
            if n.has_tag_name("reading") {
                match n.attribute("r_type") {
                    Some("ja_on") => on.push(t.to_owned()),
                    Some("ja_kun") => kun.push(t.to_owned()),
                    _ => {}
                }
            } else if n.has_tag_name("meaning") && n.attribute("m_lang").is_none() {
                meanings.push(t.to_owned());
            }
        }
        if on.is_empty() && kun.is_empty() && meanings.is_empty() {
            skipped += 1;
            continue;
        }
        let grade = child_text("grade");
        let tags = match grade.as_deref().and_then(|g| g.parse::<u8>().ok()) {
            Some(1..=8) => "jouyou",
            Some(9 | 10) => "jinmeiyou",
            _ => "",
        };
        let mut stats = serde_json::Map::new();
        for (key, tag) in [
            ("strokes", "stroke_count"),
            ("grade", "grade"),
            ("jlpt", "jlpt"),
            ("freq", "freq"),
        ] {
            if let Some(v) = child_text(tag) {
                stats.insert(key.into(), v.into());
            }
        }
        rows.push(serde_json::json!([
            literal,
            on.join(" "),
            kun.join(" "),
            tags,
            meanings,
            stats
        ]));
    }

    let index = serde_json::json!({
        "title": "KANJIDIC",
        "revision": format!("kanjidic2 {version}"),
        "format": 3,
        "sourceLanguage": "ja",
        "author": "EDRDG (Electronic Dictionary Research and Development Group)",
        "url": "https://www.edrdg.org/wiki/index.php/KANJIDIC_Project",
        "attribution": "KANJIDIC2 by the Electronic Dictionary Research and Development Group (https://www.edrdg.org/edrdg/licence.html), CC BY-SA 4.0. Converted to a Yomitan kanji dictionary by 夜读; English meanings only.",
        "description": "Kanji readings, English meanings, stroke counts, school grades, old JLPT levels and newspaper frequency ranks."
    });
    let f = std::fs::File::create(out).map_err(|e| format!("{out}: {e}"))?;
    let mut w = zip::ZipWriter::new(f);
    let opts = zip::write::SimpleFileOptions::default();
    w.start_file("index.json", opts)
        .map_err(|e| e.to_string())?;
    w.write_all(index.to_string().as_bytes())
        .map_err(|e| e.to_string())?;
    for (i, chunk) in rows.chunks(5000).enumerate() {
        w.start_file(format!("kanji_bank_{}.json", i + 1), opts)
            .map_err(|e| e.to_string())?;
        w.write_all(
            serde_json::Value::Array(chunk.to_vec())
                .to_string()
                .as_bytes(),
        )
        .map_err(|e| e.to_string())?;
    }
    w.finish().map_err(|e| e.to_string())?;
    eprintln!(
        "{} kanji ({} skipped), revision {}",
        rows.len(),
        skipped,
        version
    );
    Ok(())
}

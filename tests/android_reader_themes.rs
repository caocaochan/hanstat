//! The Android reader's built-in themes (`ReaderAppearance.kt` `ReaderTheme`)
//! must be the desktop's (`src/desktop/theme.rs` `READER_THEMES`): same ids,
//! names, light/dark flag, order and colours. Both files are read as text.

use std::path::Path;

struct Entry {
    id: String,
    name: String,
    dark: bool,
    colours: Vec<String>,
}

fn read(rel: &str) -> String {
    std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(rel))
        .unwrap_or_else(|e| panic!("{rel}: {e}"))
}

/// The first 17 `0x` six-digit hex numbers (12 colours, 5 word colours) after `at`.
fn hexes(text: &str, at: usize) -> Vec<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut i = at;
    while out.len() < 17 && i + 8 <= bytes.len() {
        if &bytes[i..i + 2] == b"0x"
            && bytes[i + 2..i + 8].iter().all(u8::is_ascii_hexdigit)
            && !bytes.get(i + 8).is_some_and(u8::is_ascii_hexdigit)
        {
            out.push(text[i + 2..i + 8].to_ascii_lowercase());
            i += 8;
        } else {
            i += 1;
        }
    }
    assert_eq!(out.len(), 17, "colours after byte {at}");
    out
}

/// Entries written as `<marker>"Name"?, "id", bool,` (Android) or `theme("id", "Name", bool,` (desktop).
fn desktop() -> Vec<Entry> {
    let text = read("src/desktop/theme.rs");
    let mut out = Vec::new();
    for (at, _) in text.match_indices("    theme(\"") {
        let line = &text[at..text[at..].find('\n').map_or(text.len(), |n| at + n)];
        let parts: Vec<&str> = line.split('"').collect();
        out.push(Entry {
            id: parts[1].to_owned(),
            name: parts[3].to_owned(),
            dark: parts[4].contains("true"),
            colours: hexes(&text, at),
        });
    }
    out
}

fn android() -> Vec<Entry> {
    let text = read("android/app/src/main/java/io/github/caocaochan/hanstat/ReaderAppearance.kt");
    let start = text
        .find("internal enum class ReaderTheme(")
        .expect("ReaderTheme enum");
    let end = start
        + text[start..]
            .find("Custom(\"Custom\")")
            .expect("Custom entry");
    let body = &text[start..end];
    let mut out = Vec::new();
    for (rel, _) in body.match_indices("intArrayOf(") {
        // Only the first array of each entry: the colours one follows `, bool,\n`.
        let before = body[..rel].trim_end();
        if !(before.ends_with("true,") || before.ends_with("false,")) {
            continue;
        }
        let line_start = before.rfind('\n').map_or(0, |n| n + 1);
        let header = &before[line_start..];
        let parts: Vec<&str> = header.split('"').collect();
        out.push(Entry {
            name: parts[1].to_owned(),
            id: parts[3].to_owned(),
            dark: parts[4].contains("true"),
            colours: hexes(&text, start + rel),
        });
    }
    out
}

#[test]
fn android_reader_themes_match_desktop() {
    let d = desktop();
    let a = android();
    assert_eq!(d.len(), 17, "desktop theme count");
    assert_eq!(
        d.iter().map(|t| &t.id).collect::<Vec<_>>(),
        a.iter().map(|t| &t.id).collect::<Vec<_>>(),
        "ids and order"
    );
    for (d, a) in d.iter().zip(&a) {
        assert_eq!(d.name, a.name, "{}: name", d.id);
        assert_eq!(d.dark, a.dark, "{}: dark", d.id);
        assert_eq!(d.colours, a.colours, "{}: colours", d.id);
    }
}

//! Both desktop (`src/desktop/theme.rs`) and Android (`ReaderAppearance.kt`)
//! read the 17 built-in reader themes from `hanstat_reading_core::theme::READER_THEMES`.
//! This test verifies the shared table and confirms Android's enum lists the
//! exact same 17 ids in the same order.

use hanstat_reading_core::theme::READER_THEMES;
use std::path::Path;

fn read(rel: &str) -> String {
    std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(rel))
        .unwrap_or_else(|e| panic!("{rel}: {e}"))
}

#[test]
fn android_reader_themes_match_desktop() {
    assert_eq!(READER_THEMES.len(), 17, "shared theme count");
    let text = read("android/app/src/main/java/io/github/caocaochan/hanstat/ReaderAppearance.kt");
    let start = text
        .find("internal enum class ReaderTheme(")
        .expect("ReaderTheme enum");
    let end = start
        + text[start..]
            .find("Custom(\"Custom\")")
            .expect("Custom entry");
    let body = &text[start..end];
    let mut android_ids = Vec::new();
    for line in body.lines() {
        let t = line.trim();
        if t.contains("(\"") && !t.starts_with("FollowApp(") {
            let parts: Vec<&str> = t.split('"').collect();
            if parts.len() >= 4 {
                android_ids.push(parts[3].to_owned());
            }
        }
    }
    let shared_ids: Vec<&str> = READER_THEMES.iter().map(|t| t.id).collect();
    assert_eq!(android_ids, shared_ids, "Android ReaderTheme ids and order");
}

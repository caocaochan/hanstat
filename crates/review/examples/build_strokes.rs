//! Builds the bundled `crates/review/data/strokes-zh.zst` and `strokes-ja.zst`
//! packs from `docs/review-decks/strokes-zh/graphics.txt` (Make Me a Hanzi) and
//! `docs/review-decks/strokes-ja/kanjivg-main.zip` (KanjiVG).

use hanstat_review::strokes::{compile_kanjivg_zip, compile_makemeahanzi};
use std::path::Path;

fn main() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let out_dir = root.join("crates/review/data");
    std::fs::create_dir_all(&out_dir).expect("create crates/review/data");

    let zh_src = root.join("docs/review-decks/strokes-zh/graphics.txt");
    let zh_dst = out_dir.join("strokes-zh.zst");
    let zh_n = compile_makemeahanzi(&zh_src, &zh_dst).expect("compile Make Me a Hanzi");
    let zh_bytes = std::fs::metadata(&zh_dst).unwrap().len();
    println!(
        "strokes-zh.zst: {zh_n} chars, {zh_bytes} bytes ({:.2} MB)",
        zh_bytes as f64 / 1_048_576.0
    );

    let ja_src = root.join("docs/review-decks/strokes-ja/kanjivg-main.zip");
    let ja_dst = out_dir.join("strokes-ja.zst");
    let ja_n = compile_kanjivg_zip(&ja_src, &ja_dst).expect("compile KanjiVG");
    let ja_bytes = std::fs::metadata(&ja_dst).unwrap().len();
    println!(
        "strokes-ja.zst: {ja_n} chars, {ja_bytes} bytes ({:.2} MB)",
        ja_bytes as f64 / 1_048_576.0
    );
}

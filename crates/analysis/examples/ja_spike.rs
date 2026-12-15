//! J3a spike: Sudachi load time, speed and memory on Japanese books.
//! `cargo run -p hanstat-analysis --example ja_spike --release -- system_core.dic book.epub…`

use hanstat_analysis::japanese::Analyzer;
use hanstat_reading_core::extract::{self, EncodingChoice};
use std::path::Path;
use std::time::Instant;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (dic, books) = args.split_first().expect("system_core.dic book.epub…");
    let t = Instant::now();
    let a = Analyzer::load(Path::new(dic)).unwrap();
    println!("load {:.0} ms", t.elapsed().as_secs_f64() * 1000.0);
    println!(
        "{:<40} {:>9} {:>9} {:>8} {:>10} {:>6} {:>6}",
        "book", "chars", "tokens", "ms", "chars/s", "B%", "A%"
    );
    for b in books {
        let book = extract::load(Path::new(b), EncodingChoice::Auto).unwrap();
        let paras: Vec<&str> = book
            .sections
            .iter()
            .flat_map(|s| s.paragraphs.iter().map(String::as_str))
            .collect();
        let chars: usize = paras.iter().map(|p| p.chars().count()).sum();
        let t = Instant::now();
        let res = a.tokens_many(&paras);
        let ms = t.elapsed().as_secs_f64() * 1000.0;
        let toks: Vec<_> = res.into_iter().flat_map(|r| r.unwrap()).collect();
        let b_split = toks.iter().filter(|t| !t.mode_b.is_empty()).count();
        let a_split = toks.iter().filter(|t| !t.mode_a.is_empty()).count();
        let name: String = Path::new(b)
            .file_stem()
            .unwrap()
            .to_string_lossy()
            .chars()
            .take(20)
            .collect();
        println!(
            "{:<40} {:>9} {:>9} {:>8.0} {:>10.0} {:>6.2} {:>6.2}",
            name,
            chars,
            toks.len(),
            ms,
            chars as f64 / ms * 1000.0,
            b_split as f64 * 100.0 / toks.len() as f64,
            a_split as f64 * 100.0 / toks.len() as f64,
        );
    }
}

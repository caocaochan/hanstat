//! Prints Sudachi's fields for each unit of each argument.
//! Usage: ja_unit <system_core.dic> <text>...
use hanstat_analysis::japanese::Analyzer;
use std::path::Path;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let an = Analyzer::load(Path::new(&a[0])).unwrap();
    let t = std::time::Instant::now();
    let _ = hanstat_analysis::japanese::frequency_rank("の");
    println!("frequency list unpacked in {:.0?}", t.elapsed());
    for text in &a[1..] {
        for t in an.tokens(text).unwrap() {
            let u = &t.unit;
            println!(
                "{text}: {} pos={} dict={} norm={} reading={} key={} oov={} rank={:?}",
                u.surface,
                u.pos.join(","),
                u.dictionary_form,
                u.normalized_form,
                u.reading,
                u.key(),
                u.oov,
                hanstat_analysis::japanese::frequency_rank(u.key())
            );
        }
    }
}

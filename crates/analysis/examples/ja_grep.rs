//! Prints paragraphs containing a token surface or key, with the tokens.
use hanstat_analysis::japanese::Analyzer;
use hanstat_reading_core::extract::{self, EncodingChoice};
use std::path::Path;
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let an = Analyzer::load(Path::new(&a[0])).unwrap();
    let book = extract::load(Path::new(&a[1]), EncodingChoice::Auto).unwrap();
    let mut shown = 0;
    for p in book.sections.iter().flat_map(|s| &s.paragraphs) {
        let toks = an.tokens(p).unwrap();
        if toks
            .iter()
            .any(|t| t.unit.surface == a[2] || t.unit.key() == a[2])
        {
            println!("{p}");
            println!(
                "  {}",
                toks.iter()
                    .map(|t| format!("{}[{}|{}]", t.unit.surface, t.unit.pos[0], t.unit.key()))
                    .collect::<Vec<_>>()
                    .join(" ")
            );
            shown += 1;
            if shown == 4 {
                break;
            }
        }
    }
}

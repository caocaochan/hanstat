//! Cross-check the Lee–Hasebe readability formula across Japanese EPUBs.
//!
//! Usage: `ja_readability_eval <system_core.dic> <book.epub>...`

use hanstat_analysis::japanese::{Analyzer, lee_hasebe};
use hanstat_reading_core::extract::{self, EncodingChoice, SectionKind};
use std::path::Path;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() < 2 {
        eprintln!("Usage: ja_readability_eval <system_core.dic> <book.epub>...");
        std::process::exit(2);
    }
    let an = Analyzer::load(Path::new(&args[0])).expect("load sudachi dic");
    for path in &args[1..] {
        let book = extract::load(Path::new(path), EncodingChoice::Auto).expect("load epub");
        let paras: Vec<&str> = book
            .sections
            .iter()
            .filter(|s| s.kind == SectionKind::Body)
            .flat_map(|s| s.paragraphs.iter().map(String::as_str))
            .filter(|p| !p.trim().is_empty())
            .collect();
        let tokenized: Vec<_> = an
            .tokens_many(&paras)
            .into_iter()
            .map(|r| r.expect("tokenize"))
            .collect();
        let lh = lee_hasebe(&tokenized, None).expect("lee_hasebe");
        let name: String = Path::new(path)
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .chars()
            .take(24)
            .collect();
        println!(
            "{name:<24} | X={:5.2} (L{} {:<18}) | MSL={:4.1} | kango={:4.1}% wago={:4.1}% verb={:4.1}% aux={:4.1}%",
            lh.score,
            lh.level,
            lh.level_label,
            lh.mean_sentence_len,
            lh.pct_kango,
            lh.pct_wago,
            lh.pct_verbs,
            lh.pct_aux_verbs,
        );
    }
}

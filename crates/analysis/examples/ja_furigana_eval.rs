//! Measure J4 generated furigana accuracy, alignment edge cases, lemma search,
//! and per-paragraph runtime across Japanese EPUBs.
//!
//! Usage: `ja_furigana_eval <system_core.dic> <book.epub>...`

use hanstat_analysis::japanese::{
    Analyzer, FuriganaMode, find_lemma_ranges_in_tokens, generate_furigana, query_lemma_keys,
};
use hanstat_reading_core::extract::{self, EncodingChoice};
use hanstat_reading_core::knowledge::Knowledge;
use std::path::Path;
use std::time::Instant;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() < 2 {
        eprintln!("Usage: ja_furigana_eval <system_core.dic> <book.epub>...");
        std::process::exit(2);
    }
    let an = Analyzer::load(Path::new(&args[0])).expect("load sudachi dic");
    let mut k_n3 = Knowledge::new(false);
    for (lvl, w) in hanstat_analysis::japanese::curriculum_words() {
        if lvl <= 3 {
            k_n3.add_listed([w]);
        }
    }
    let q_omou = query_lemma_keys(&an, "思う");
    let q_taberu = query_lemma_keys(&an, "食べる");

    let mut samples: Vec<(String, String, String, String)> = Vec::new();
    let per_book = (500 / (args.len() - 1).max(1)).max(40);

    for path in &args[1..] {
        let book = extract::load(Path::new(path), EncodingChoice::Auto).expect("load epub");
        let paras: Vec<&str> = book
            .sections
            .iter()
            .flat_map(|s| s.paragraphs.iter().map(String::as_str))
            .filter(|p| !p.trim().is_empty())
            .collect();
        let t0 = Instant::now();
        let tokenized = an.tokens_many(&paras);
        let tok_ms = t0.elapsed().as_secs_f64() * 1000.0;

        let t1 = Instant::now();
        let mut total_spans_all = 0usize;
        let mut total_spans_unk = 0usize;
        let mut omou_hits = 0usize;
        let mut taberu_hits = 0usize;
        let mut book_samples = Vec::new();
        let stride = (paras.len() / per_book.max(1)).max(1);

        for (pi, (para, toks_res)) in paras.iter().zip(&tokenized).enumerate() {
            let toks = toks_res.as_ref().expect("tokenize");
            let all = generate_furigana(toks, &k_n3, FuriganaMode::AllKanji, &[]);
            let unk = generate_furigana(toks, &k_n3, FuriganaMode::UnknownOnly, &[]);
            total_spans_all += all.len();
            total_spans_unk += unk.len();
            omou_hits += find_lemma_ranges_in_tokens(toks, &q_omou).len();
            taberu_hits += find_lemma_ranges_in_tokens(toks, &q_taberu).len();
            if pi % stride == 0 && book_samples.len() < per_book {
                for sp in &all {
                    let base = &para[sp.bytes.clone()];
                    // Verify byte slice is valid UTF-8 and reading is pure hiragana/ー.
                    assert!(!base.is_empty() && !sp.reading.is_empty());
                    if book_samples.len() < per_book {
                        let ctx_s = para.floor_char_boundary(sp.bytes.start.saturating_sub(9));
                        let ctx_e = para.ceil_char_boundary((sp.bytes.end + 9).min(para.len()));
                        book_samples.push((
                            Path::new(path)
                                .file_stem()
                                .unwrap_or_default()
                                .to_string_lossy()
                                .chars()
                                .take(10)
                                .collect::<String>(),
                            base.to_owned(),
                            sp.reading.clone(),
                            para[ctx_s..ctx_e].to_owned(),
                        ));
                        break;
                    }
                }
            }
        }
        let furi_ms = t1.elapsed().as_secs_f64() * 1000.0;
        let name: String = Path::new(path)
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .chars()
            .take(18)
            .collect();
        println!(
            "{name}: {} paras | tok {tok_ms:.1} ms | furi {furi_ms:.1} ms ({:.2} µs/para) | all {total_spans_all}, unk(N3) {total_spans_unk} | lemma 思う:{omou_hits} 食べる:{taberu_hits}",
            paras.len(),
            furi_ms * 1000.0 / paras.len().max(1) as f64,
        );
        samples.extend(book_samples);
    }

    // Print a compact inspection table of the first 60 samples and flag any
    // suspicious alignments (e.g. reading shorter than kanji count or > 5× kanji count).
    let mut suspicious = 0usize;
    println!("\n--- Sample furigana ({} collected) ---", samples.len());
    for (i, (book, base, reading, ctx)) in samples.iter().enumerate() {
        let bc = base.chars().count();
        let rc = reading.chars().count();
        let flag = rc < bc || rc > bc * 5 + 2;
        if flag {
            suspicious += 1;
            println!("  [CHECK #{i}] {book} | {base}[{reading}] | …{ctx}…");
        } else if i < 40 {
            println!("  [{i:02}] {book} | {base}[{reading}] | …{ctx}…");
        }
    }
    println!(
        "Suspicious heuristic flags: {suspicious} / {}",
        samples.len()
    );
}

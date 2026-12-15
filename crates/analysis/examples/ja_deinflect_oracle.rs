//! Builds the test oracle for the Japanese deinflector
//! (`hanstat_reading_core::ja`): every verb or adjective in the books, joined
//! to the auxiliaries that inflect it (食べ|させ|られ|なかっ|た), with
//! Sudachi's dictionary form and conjugation type for the first unit.
//!
//! Usage: ja_deinflect_oracle <system_core.dic> <out.tsv> <book>...
//! Output rows: surface, dictionary form, conjugation type, count; sorted by
//! count. `stats` as the out path prints the auxiliaries seen instead.
use hanstat_analysis::japanese::{Analyzer, Unit, continues_inflection as continues};
use hanstat_reading_core::extract::{self, EncodingChoice};
use std::collections::HashMap;
use std::path::Path;
use std::time::Instant;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let an = Analyzer::load(Path::new(&a[0])).unwrap();
    let out = &a[1];
    let books = &a[2..];
    eprintln!("{} books", books.len());
    let start = Instant::now();
    let mut rows: HashMap<(String, String, String), u32> = HashMap::new();
    let mut aux: HashMap<String, u32> = HashMap::new();
    for (bi, path) in books.iter().enumerate() {
        let Ok(book) = extract::load(Path::new(path), EncodingChoice::Auto) else {
            continue;
        };
        for p in book.sections.iter().flat_map(|s| &s.paragraphs) {
            let Ok(toks) = an.tokens(p) else { continue };
            // Mode B units: auxiliaries stay apart from their verb.
            let units: Vec<&Unit> = toks
                .iter()
                .flat_map(|t| {
                    if t.mode_b.is_empty() {
                        vec![&t.unit]
                    } else {
                        t.mode_b.iter().collect()
                    }
                })
                .collect();
            let mut i = 0;
            while i < units.len() {
                let u = units[i];
                let head = matches!(u.pos[0].as_str(), "動詞" | "形容詞") && !u.oov;
                if !head || u.pos[1] == "非自立可能" && i > 0 && continues(units[i - 1], u) {
                    i += 1;
                    continue;
                }
                let mut j = i + 1;
                let mut surface = u.surface.clone();
                while j < units.len() && continues(units[j - 1], units[j]) {
                    surface.push_str(&units[j].surface);
                    *aux.entry(format!(
                        "{}\t{}\t{}",
                        units[j].pos[0], units[j].pos[1], units[j].dictionary_form
                    ))
                    .or_default() += 1;
                    j += 1;
                }
                // A word as its own dictionary form tests nothing.
                if surface != u.dictionary_form {
                    // Head's conjugation form: a bare 音便 or adjective stem
                    // (読ん, 荒) is no word to look up on its own.
                    let form = if j == i + 1 {
                        u.pos[5].clone()
                    } else {
                        String::new()
                    };
                    *rows
                        .entry((
                            surface,
                            u.dictionary_form.clone(),
                            format!("{}\t{form}", u.pos[4]),
                        ))
                        .or_default() += 1;
                }
                i = j;
            }
        }
        eprintln!(
            "{}/{} books, {} distinct rows, {:.0}s",
            bi + 1,
            books.len(),
            rows.len(),
            start.elapsed().as_secs_f32()
        );
    }
    if out == "stats" {
        let mut v: Vec<_> = aux.into_iter().collect();
        v.sort_by_key(|e| std::cmp::Reverse(e.1));
        for (k, n) in v.iter().take(80) {
            println!("{n}\t{k}");
        }
        return;
    }
    let mut v: Vec<_> = rows.into_iter().collect();
    v.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let mut s = String::new();
    for ((surface, dict, ctype), n) in v {
        s.push_str(&format!("{surface}\t{dict}\t{ctype}\t{n}\n"));
    }
    std::fs::write(out, s).unwrap();
}

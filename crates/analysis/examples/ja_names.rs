//! Measures name candidates: runs of adjacent short kanji units that hold a
//! one-kanji proper noun (invented names Sudachi cuts up: 李斎 → 李 + 斎).
//! Usage: ja_names <system_core.dic> <book>
use hanstat_analysis::japanese::{Analyzer, Kind, Unit};
use hanstat_reading_core::extract::{self, EncodingChoice};
use std::collections::HashMap;
use std::path::Path;

fn kanji(s: &str) -> bool {
    !s.is_empty()
        && s.chars()
            .all(|c| matches!(c, '\u{4E00}'..='\u{9FFF}' | '\u{3400}'..='\u{4DBF}' | '々'))
}
fn piece(u: &Unit) -> bool {
    kanji(&u.surface)
        && u.surface.chars().count() <= 2
        && matches!(u.pos[0].as_str(), "名詞" | "接頭辞" | "接尾辞")
}
fn seed(u: &Unit) -> bool {
    u.kind() == Kind::Name && u.surface.chars().count() == 1 && kanji(&u.surface)
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let an = Analyzer::load(Path::new(&a[0])).unwrap();
    let book = extract::load(Path::new(&a[1]), EncodingChoice::Auto).unwrap();
    let mut runs: HashMap<String, u32> = HashMap::new();
    let mut seeds: HashMap<String, (u32, u32)> = HashMap::new();
    for p in book.sections.iter().flat_map(|s| &s.paragraphs) {
        let toks = an.tokens(p).unwrap();
        let units: Vec<&Unit> = toks.iter().map(|t| &t.unit).collect();
        let mut i = 0;
        while i < units.len() {
            if !piece(units[i]) {
                if seed(units[i]) {
                    seeds.entry(units[i].surface.clone()).or_default().1 += 1;
                }
                i += 1;
                continue;
            }
            let mut j = i;
            while j < units.len() && piece(units[j]) {
                j += 1;
            }
            let run = &units[i..j];
            let text: String = run.iter().map(|u| u.surface.as_str()).collect();
            let has_seed = run.iter().any(|u| seed(u));
            for u in run.iter().filter(|u| seed(u)) {
                let e = seeds.entry(u.surface.clone()).or_default();
                if run.len() > 1 { e.0 += 1 } else { e.1 += 1 }
            }
            if has_seed && run.len() > 1 && (2..=4).contains(&text.chars().count()) {
                *runs.entry(text).or_default() += 1;
            }
            i = j;
        }
    }
    let mut v: Vec<_> = runs.into_iter().collect();
    v.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    println!("runs:");
    for (r, n) in v.iter().take(60) {
        println!("{r}\t{n}");
    }
    let mut s: Vec<_> = seeds.into_iter().collect();
    s.sort_by_key(|(_, (r, al))| std::cmp::Reverse(r + al));
    println!("seeds (in run, alone):");
    for (k, (r, al)) in s.iter().take(25) {
        println!("{k}\t{r}\t{al}");
    }
}

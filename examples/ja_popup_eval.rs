//! How often the popup's Japanese lookup puts the right word first: each
//! inflected verb or adjective of the books oracle
//! (`crates/analysis/examples/ja_deinflect_oracle.rs`) is looked up alone,
//! and the first group must cover the whole form and be the oracle's
//! dictionary form (by headword or reading).
//!
//! Usage: ja_popup_eval <dictionaries dir> <oracle.tsv> [misses.tsv]
use hanstat::dict::lookup::Engine;
use hanstat_reading_core::ja::to_hiragana;
use std::path::Path;
use std::time::Instant;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (mut e, errors) = Engine::load(Path::new(&a[0]), None);
    for err in errors {
        eprintln!("{err}");
    }
    e.set_book_lang(hanstat_reading_core::lang::Lang::Ja);
    let text = std::fs::read_to_string(&a[1]).expect("oracle");
    let rows: Vec<(String, String, u64)> = text
        .lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.split('\t').collect();
            let (surface, dict, form) = (f.first()?, f.get(1)?, f.get(3).copied().unwrap_or(""));
            if form.contains("音便") || form.starts_with("語幹") {
                return None;
            }
            let n = f.get(4).and_then(|n| n.parse().ok()).unwrap_or(1);
            Some((surface.to_string(), dict.to_string(), n))
        })
        .collect();
    let total: u64 = rows.iter().map(|r| r.2).sum();
    eprintln!("{} forms, {total} occurrences", rows.len());
    let t0 = Instant::now();
    let (mut first, mut top3, mut covered) = ((0, 0u64), (0, 0u64), (0, 0u64));
    let mut misses: Vec<(u64, String)> = Vec::new();
    let mut last = Instant::now();
    for (i, (surface, dict, n)) in rows.iter().enumerate() {
        let len = surface.chars().count();
        let r = e.lookup_limit(surface, 5, true);
        let hd = to_hiragana(dict);
        let is = |g: &hanstat::dict::lookup::Group| {
            g.matched == len
                && (g.headword == *dict || g.reading == *dict || to_hiragana(&g.reading) == hd)
        };
        if r.groups.first().is_some_and(|g| g.matched == len) {
            covered.0 += 1;
            covered.1 += n;
        }
        if r.groups.first().is_some_and(is) {
            first.0 += 1;
            first.1 += n;
        }
        if r.groups.iter().take(3).any(is) {
            top3.0 += 1;
            top3.1 += n;
        } else {
            let got: Vec<String> = r
                .groups
                .iter()
                .take(3)
                .map(|g| format!("{}[{}]{}", g.headword, g.reading, g.matched))
                .collect();
            misses.push((*n, format!("{surface} → {dict}: {}", got.join(" "))));
        }
        if last.elapsed().as_secs() >= 5 {
            last = Instant::now();
            let el = t0.elapsed().as_secs_f64();
            let eta = el / (i + 1) as f64 * (rows.len() - i - 1) as f64;
            eprintln!("{}/{} {el:.0}s, ETA {eta:.0}s", i + 1, rows.len());
        }
    }
    let pct = |x: (usize, u64)| {
        format!(
            "{}/{} forms ({:.2}%), {:.3}% of occurrences",
            x.0,
            rows.len(),
            100.0 * x.0 as f64 / rows.len() as f64,
            100.0 * x.1 as f64 / total as f64
        )
    };
    println!("whole form covered first: {}", pct(covered));
    println!("right word first:         {}", pct(first));
    println!("right word in top 3:      {}", pct(top3));
    println!(
        "{:.0} µs a lookup",
        t0.elapsed().as_micros() as f64 / rows.len() as f64
    );
    misses.sort_by_key(|m| std::cmp::Reverse(m.0));
    if let Some(p) = a.get(2) {
        let out: String = misses.iter().map(|(n, m)| format!("{n}\t{m}\n")).collect();
        std::fs::write(p, out).expect("misses");
    }
    for (n, m) in misses.iter().take(40) {
        println!("{n}\t{m}");
    }
}

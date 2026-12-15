//! How much of a book's words the built JLPT and Jiten files cover, by unit
//! key. Usage: ja_lists <system_core.dic> <JLPT-Waller.tsv> <Jiten-Novel.tsv[.gz]> <book>...
use hanstat_analysis::japanese::{Analyzer, Kind};
use hanstat_reading_core::extract::{self, EncodingChoice};
use std::collections::HashMap;
use std::path::Path;

fn tsv(path: &str) -> HashMap<String, u32> {
    let text = if path.ends_with(".gz") {
        let mut t = String::new();
        std::io::Read::read_to_string(
            &mut flate2::read::GzDecoder::new(std::fs::File::open(path).unwrap()),
            &mut t,
        )
        .unwrap();
        t
    } else {
        std::fs::read_to_string(path).unwrap()
    };
    text.lines()
        .filter(|l| !l.starts_with('#'))
        .filter_map(|l| {
            let (n, k) = l.split_once('\t')?;
            Some((k.to_owned(), n.parse().ok()?))
        })
        .collect()
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let an = Analyzer::load(Path::new(&a[0])).unwrap();
    let jlpt = tsv(&a[1]);
    let rank = tsv(&a[2]);
    const CUTS: [u32; 6] = [10_000, 20_000, 30_000, 50_000, 100_000, u32::MAX];
    for book in &a[3..] {
        let b = extract::load(Path::new(book), EncodingChoice::Auto).unwrap();
        let (mut n, mut jl, mut cut) = (0usize, [0usize; 6], [0usize; 6]);
        let mut types: HashMap<String, u32> = HashMap::new();
        let mut miss: HashMap<String, u32> = HashMap::new();
        for p in b.sections.iter().flat_map(|s| &s.paragraphs) {
            for t in an.tokens(p).unwrap() {
                for u in t.counted(None) {
                    if u.kind() != Kind::Word {
                        continue;
                    }
                    n += 1;
                    let k = u.key();
                    jl[jlpt.get(k).copied().unwrap_or(0) as usize] += 1;
                    if !jlpt.contains_key(k) {
                        *miss.entry(k.to_owned()).or_default() += 1;
                    }
                    let r = rank.get(k).copied().unwrap_or(u32::MAX);
                    for (i, c) in CUTS.iter().enumerate() {
                        cut[i] += (r <= *c && r != u32::MAX) as usize;
                    }
                    types.insert(k.to_owned(), r);
                }
            }
        }
        let pct = |x: usize| 100.0 * x as f64 / n as f64;
        let name: String = Path::new(book)
            .file_stem()
            .unwrap()
            .to_string_lossy()
            .chars()
            .take(14)
            .collect();
        println!("{name}: {n} word tokens, {} types", types.len());
        println!(
            "  JLPT N5 {:.1} N4 {:.1} N3 {:.1} N2 {:.1} N1 {:.1} none {:.1}",
            pct(jl[1]),
            pct(jl[2]),
            pct(jl[3]),
            pct(jl[4]),
            pct(jl[5]),
            pct(jl[0])
        );
        println!(
            "  Jiten tokens ≤10k {:.1} ≤20k {:.1} ≤30k {:.1} ≤50k {:.1} ≤100k {:.1} all {:.1}",
            pct(cut[0]),
            pct(cut[1]),
            pct(cut[2]),
            pct(cut[3]),
            pct(cut[4]),
            pct(cut[5])
        );
        let tc = |c: u32| {
            100.0 * types.values().filter(|&&r| r <= c && r != u32::MAX).count() as f64
                / types.len() as f64
        };
        println!(
            "  Jiten types ≤30k {:.1} ≤50k {:.1} all {:.1}",
            tc(30_000),
            tc(50_000),
            tc(u32::MAX - 1)
        );
        let mut m: Vec<_> = miss.into_iter().collect();
        m.sort_by_key(|(_, c)| std::cmp::Reverse(*c));
        println!(
            "  not in JLPT: {}",
            m.iter()
                .take(20)
                .map(|(k, c)| format!("{k}:{c}"))
                .collect::<Vec<_>>()
                .join(" ")
        );
    }
}

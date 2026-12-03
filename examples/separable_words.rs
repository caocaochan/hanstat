//! Build `data/separable-words.txt`, the words the popup dictionary also
//! finds split by other words (说了梦话 → 说梦话, 帮了我一个忙 → 帮忙):
//! - English Wiktionary's "Chinese separable verbs" category, and
//! - the 2021 HSK 3.0 words whose pinyin the official query system writes with
//!   ∥ (shuì∥jiào), via ivankra/hsk30's hsk30.csv at a pinned commit.
//!
//! Only words of 2–6 Chinese characters are kept, folded to Simplified
//! character by character (as the popup folds the book's text to compare).
//! In every word both lists give, the verb is the first character.
//! cargo run --example separable_words > data/separable-words.txt
use std::collections::BTreeSet;

const WIKTIONARY: &str = "https://en.wiktionary.org/w/api.php";
const CATEGORY: &str = "Category:Chinese separable verbs";
const HSK_CSV: &str = "https://raw.githubusercontent.com/ivankra/hsk30/4ff9e3915c/hsk30.csv";
const AGENT: &str = "hanstat-data-builder/1.0";

fn get(agent: &ureq::Agent, url: &str, query: &[(&str, &str)]) -> String {
    let mut req = agent.get(url).header("User-Agent", AGENT);
    for (k, v) in query {
        req = req.query(*k, *v);
    }
    req.call()
        .unwrap_or_else(|e| panic!("{url}: {e}"))
        .body_mut()
        .read_to_string()
        .unwrap_or_else(|e| panic!("{url}: {e}"))
}

fn keep(word: &str, out: &mut BTreeSet<String>) -> bool {
    let n = word.chars().count();
    if !(2..=6).contains(&n) || !word.chars().all(hanstat::chars::is_han) {
        return false;
    }
    out.insert(hanstat::script::fold_t2s(word))
}

fn main() {
    let agent: ureq::Agent = ureq::Agent::config_builder().build().into();
    let mut words = BTreeSet::new();

    let (mut pages, mut wikt) = (0, 0);
    let mut next: Option<String> = None;
    loop {
        let mut q = vec![
            ("action", "query"),
            ("list", "categorymembers"),
            ("cmtitle", CATEGORY),
            ("cmnamespace", "0"),
            ("cmlimit", "500"),
            ("format", "json"),
        ];
        if let Some(c) = &next {
            q.push(("cmcontinue", c));
        }
        let v: serde_json::Value = serde_json::from_str(&get(&agent, WIKTIONARY, &q)).unwrap();
        for m in v["query"]["categorymembers"].as_array().expect("members") {
            pages += 1;
            if keep(m["title"].as_str().unwrap_or(""), &mut words) {
                wikt += 1;
            }
        }
        match v["continue"]["cmcontinue"].as_str() {
            Some(c) => next = Some(c.to_owned()),
            None => break,
        }
    }

    let csv = get(&agent, HSK_CSV, &[]);
    let mut lines = csv.lines();
    let header: Vec<&str> = lines.next().expect("header").split(',').collect();
    let col = |name: &str| header.iter().position(|h| *h == name).expect(name);
    let (simp, pinyin) = (col("Simplified"), col("WebPinyin"));
    let (mut marked, mut hsk_new) = (0, 0);
    for line in lines {
        let f: Vec<&str> = line.split(',').collect();
        let (Some(w), Some(p)) = (f.get(simp), f.get(pinyin)) else {
            continue;
        };
        if !p.contains('∥') {
            continue;
        }
        marked += 1;
        assert_eq!(
            p.split('∥').next().unwrap().split_whitespace().count(),
            1,
            "{w} {p}: the verb is one syllable"
        );
        if keep(w, &mut words) {
            hsk_new += 1;
        }
    }

    println!("# Words the popup dictionary also finds split (说了梦话 → 说梦话).");
    println!("# Built by examples/separable_words.rs; see data/separable-words-LICENSE.txt.");
    println!(
        "# Wiktionary: {pages} pages, {wikt} kept; HSK 3.0 (2021) ∥ words: {marked}, {hsk_new} not in Wiktionary's."
    );
    for w in &words {
        println!("{w}");
    }
    eprintln!(
        "{} words (Wiktionary {wikt} of {pages} pages, HSK {hsk_new} more of {marked})",
        words.len()
    );
}

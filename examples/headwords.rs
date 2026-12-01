//! Build the bundled headword lists from Yomitan dictionaries (headwords only,
//! no definitions), all folded to Simplified:
//! * `data/chengyu.txt`: idioms of 4+ characters, from 新华成语大词典 and
//!   汉语成语源流大辞典. The segmenter makes each one token where it occurs
//!   (LTP cuts 若有所思 into 若/有所思, or glues a name to it: 白柳若/有所思).
//! * `data/normative-words.txt`: headwords of 现代汉语规范词典,
//!   现代汉语词典 (7th ed.) and 國語辭典簡編本. These authoritative modern
//!   dictionary words are always kept whole (never split by morphological rules).
//! * `data/extra-words.txt`: headwords of CC-CEDICT (including proper places,
//!   weekdays, and mixed-script words like 4S店/T恤) and 新华成语大词典 that
//!   neither `data/normative-words.txt`, `data/CEDICT-words.txt` nor
//!   `data/chengyu.txt` has. Together with those three lists, this replaces
//!   jieba's uncurated 349k-entry dictionary in `lexicon.rs`.
//!
//! Larger dictionaries (汉语大词典, 重編國語辭典, 现代汉语大词典, 樂詞網, Wikipedia)
//! list the fragments a segmenter leaves (幸灾, 下石, 唾手), so they are not used.
//! cargo run --release --example headwords -- <dicts folder>
use std::collections::BTreeSet;
use std::io::Read;
use std::path::Path;

const CHENGYU: &[&str] = &["xhcycd-yomitan.zip", "hycyyl-yomitan.zip"];
const NORMATIVE: &[&str] = &[
    "guifan-pinyin.zip",
    "hanyu7-pinyin.zip",
    "moe-concised-pinyin.zip",
];
const EXTRA: &[&str] = &["CC-CEDICT.zip", "xhcycd-yomitan.zip"];

/// Accept all-Han headwords of 2+ chars, plus valid mixed-script Han-bearing
/// headwords (AA制, B超, 4S店, T恤, 3D打印). Skip `0`-prefixed dictionary
/// frontmatter entries (0元素周期表, 0第1版前言) and strings with punctuation.
fn valid_headword(t: &str, allow_mixed: bool) -> bool {
    if t.chars().count() < 2 {
        return false;
    }
    if t.chars().all(hanstat::chars::is_han) {
        return true;
    }
    if !allow_mixed || t.starts_with('0') {
        return false;
    }
    t.chars().any(hanstat::chars::is_han)
        && t.chars()
            .all(|c| hanstat::chars::is_han(c) || c.is_ascii_alphanumeric())
}

/// Headwords of 2+ characters, folded to Simplified, and the dictionary's title.
fn headwords(path: &Path, allow_mixed: bool) -> (String, BTreeSet<String>) {
    let file = std::fs::File::open(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let mut z = zip::ZipArchive::new(file).expect("zip");
    let mut title = String::new();
    let mut out = BTreeSet::new();
    for i in 0..z.len() {
        let mut f = z.by_index(i).unwrap();
        let name = f.name().expect("entry name").to_string();
        if name != "index.json" && !name.starts_with("term_bank_") {
            continue;
        }
        let mut s = String::new();
        f.read_to_string(&mut s).unwrap();
        if name == "index.json" {
            let v: serde_json::Value = serde_json::from_str(&s).unwrap();
            title = v["title"].as_str().unwrap_or("").to_owned();
            continue;
        }
        let entries: Vec<serde_json::Value> = serde_json::from_str(&s).unwrap();
        for e in entries {
            let Some(t) = e[0].as_str() else { continue };
            if valid_headword(t, allow_mixed) {
                out.insert(hanstat::script::fold_t2s(t));
            }
        }
    }
    (title, out)
}

fn write(path: &str, header: &[String], words: &BTreeSet<String>) {
    let mut s = String::new();
    for h in header {
        s.push_str(&format!("# {h}\n"));
    }
    for w in words {
        s.push_str(w);
        s.push('\n');
    }
    std::fs::write(path, s).unwrap_or_else(|e| panic!("{path}: {e}"));
    eprintln!("{path}: {} words", words.len());
}

fn main() {
    let dir = std::path::PathBuf::from(std::env::args().nth(1).expect("dicts folder"));

    let mut chengyu = BTreeSet::new();
    let mut titles = Vec::new();
    for f in CHENGYU {
        let (title, words) = headwords(&dir.join(f), false);
        titles.push(title);
        chengyu.extend(words.into_iter().filter(|w| w.chars().count() >= 4));
    }
    write(
        "data/chengyu.txt",
        &[
            format!(
                "Idioms of 4+ characters: headwords of {} (no definitions),",
                titles.join(" and ")
            ),
            "folded to Simplified. Built by examples/headwords.rs; see Headwords-LICENSE.txt."
                .into(),
        ],
        &chengyu,
    );

    let mut normative = BTreeSet::new();
    let mut norm_titles = Vec::new();
    for f in NORMATIVE {
        let (title, words) = headwords(&dir.join(f), true);
        norm_titles.push(title);
        normative.extend(words);
    }
    write(
        "data/normative-words.txt",
        &[
            format!(
                "Normative headwords of {} (no definitions),",
                norm_titles.join(", ")
            ),
            "folded to Simplified. Built by examples/headwords.rs; see Headwords-LICENSE.txt."
                .into(),
        ],
        &normative,
    );

    let cedict: BTreeSet<String> = std::fs::read_to_string("data/CEDICT-words.txt")
        .expect("data/CEDICT-words.txt")
        .lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(hanstat::script::fold_t2s)
        .collect();
    let mut extra = BTreeSet::new();
    let mut extra_titles = Vec::new();
    for f in EXTRA {
        let (title, words) = headwords(&dir.join(f), true);
        extra_titles.push(title);
        extra.extend(
            words
                .into_iter()
                .filter(|w| !normative.contains(w) && !cedict.contains(w) && !chengyu.contains(w)),
        );
    }
    write(
        "data/extra-words.txt",
        &[
            format!("Headwords of {} (no definitions),", extra_titles.join(", ")),
            "folded to Simplified, that normative-words.txt, CEDICT-words.txt and chengyu.txt lack."
                .into(),
            "Built by examples/headwords.rs; see Headwords-LICENSE.txt and CEDICT-LICENSE.txt."
                .into(),
        ],
        &extra,
    );
}

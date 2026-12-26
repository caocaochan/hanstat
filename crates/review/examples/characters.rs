//! Makes `data/Characters-zh.txt` and `data/Characters-ja.txt`, the most
//! frequent characters for the statistics of flashcards.
//!
//! `characters <jieba's dict.txt> <kanjidic2.xml, unpacked> <data folder>`

use hanstat_reading_core::script::fold_t2s_char;
use std::collections::HashMap;
use std::path::Path;

fn write(to: &Path, about: &str, all: &[char]) -> std::io::Result<()> {
    let mut out = about.to_owned();
    for line in all.chunks(50) {
        out.extend(line);
        out.push('\n');
    }
    println!("{}: {}", to.display(), all.len());
    std::fs::write(to, out)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [jieba, kanjidic, data] = &args[..] else {
        return Err("characters <dict.txt> <kanjidic2.xml> <data folder>".into());
    };

    let mut counts: HashMap<char, u64> = HashMap::new();
    for line in std::fs::read_to_string(jieba)?.lines() {
        let mut parts = line.split(' ');
        let (Some(word), Some(n)) = (parts.next(), parts.next().and_then(|n| n.parse().ok()))
        else {
            continue;
        };
        let n: u64 = n;
        for c in word
            .chars()
            .filter(|c| ('\u{4e00}'..='\u{9fff}').contains(c))
        {
            *counts.entry(fold_t2s_char(c)).or_default() += n;
        }
    }
    let mut zh: Vec<(char, u64)> = counts.into_iter().collect();
    zh.sort_unstable_by_key(|&(c, n)| (std::cmp::Reverse(n), c));
    let zh: Vec<char> = zh.into_iter().take(3000).map(|c| c.0).collect();
    write(
        &Path::new(data).join("Characters-zh.txt"),
        "# The 3,000 most frequent characters of Chinese, simplified, most frequent first.\n\
         # Counted from the word frequencies in jieba's dictionary (MIT, https://github.com/fxsjy/jieba),\n\
         # by crates/review/examples/characters.rs.\n",
        &zh,
    )?;

    let xml = std::fs::read_to_string(kanjidic)?;
    let mut ja: Vec<(u32, char)> = vec![];
    for entry in xml.split("<character>").skip(1) {
        let field = |tag: &str| {
            let rest = &entry[entry.find(&format!("<{tag}>"))? + tag.len() + 2..];
            Some(&rest[..rest.find('<')?])
        };
        if let (Some(kanji), Some(rank)) = (field("literal"), field("freq")) {
            ja.push((rank.parse()?, kanji.chars().next().ok_or("empty")?));
        }
    }
    ja.sort_unstable();
    let ja: Vec<char> = ja.into_iter().take(2500).map(|c| c.1).collect();
    write(
        &Path::new(data).join("Characters-ja.txt"),
        "# The 2,500 most frequent kanji in newspapers, most frequent first.\n\
         # From KANJIDIC2 (EDRDG, https://www.edrdg.org/wiki/index.php/KANJIDIC_Project), CC BY-SA 4.0,\n\
         # by crates/review/examples/characters.rs. See Kanji-LICENSE.txt.\n",
        &ja,
    )?;
    Ok(())
}

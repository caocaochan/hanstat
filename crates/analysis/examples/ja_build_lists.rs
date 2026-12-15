//! Builds `data/JLPT-Waller.tsv` and `data/Jiten-Novel.tsv.gz`: the JLPT word lists
//! and the Jiten Novel frequency list re-keyed to the Japanese analysis key
//! (`japanese::Unit::key`), so a book's words find their level and rank.
//!
//! Usage: ja_build_lists <system_core.dic> <jlpt dir with n1..n5.csv>
//!        <jiten_freq_Novel.csv> <out dir> <jiten revision> <jiten rows kept>
//!
//! Sources (fetch again if the scratch copies are gone):
//! - github.com/jamsinclair/open-anki-jlpt-decks `src/n{1..5}.csv` (Waller's lists)
//! - api.jiten.moe/api/frequency-list/download?mediaType=Novel&downloadType=csv
use hanstat_analysis::japanese::{Analyzer, Kind, Unit};
use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::Path;

fn csv_rows(path: &Path) -> Vec<Vec<String>> {
    let text = std::fs::read_to_string(path).unwrap();
    let mut out = Vec::new();
    for line in text.lines().skip(1) {
        let mut f = Vec::new();
        let mut cur = String::new();
        let mut q = false;
        for c in line.chars() {
            match c {
                '"' => q = !q,
                ',' if !q => f.push(std::mem::take(&mut cur)),
                c => cur.push(c),
            }
        }
        f.push(cur);
        out.push(f);
    }
    out
}

/// The one unit Sudachi reads `spelling` as, if it is one word.
fn one_unit(an: &Analyzer, spelling: &str) -> Option<Unit> {
    let tokens = an.tokens(spelling).ok()?;
    let mut units = tokens
        .into_iter()
        .map(|t| t.unit)
        .filter(|u| u.kind() != Kind::Symbol);
    let u = units.next()?;
    units.next().is_none().then_some(u)
}

fn hiragana(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '\u{30A1}'..='\u{30F6}' => char::from_u32(c as u32 - 0x60).unwrap(),
            c => c,
        })
        .collect()
}

/// The keys a list spelling stands for: its analysis key, its normalized
/// form (できる → できる, 出来る), and the key of its spelling in kana when
/// that is the same word (居る → いる, 事 → こと, as a book writes it; not かう
/// for 飼う, which Sudachi reads as 買う). `readings` are the list's own readings, for
/// kanji Sudachi reads otherwise alone (事 じ, listed as こと). None when
/// Sudachi reads the spelling as more than one word.
fn keys(an: &Analyzer, spelling: &str, readings: &[&str]) -> Option<Vec<String>> {
    let u = one_unit(an, spelling)?;
    let mut k = vec![u.key().to_owned()];
    let mut add = |s: &str| {
        if !s.is_empty() && !k.iter().any(|x| x == s) {
            k.push(s.to_owned());
        }
    };
    add(&u.normalized_form);
    let own = hiragana(&u.reading);
    for kana in std::iter::once(own).chain(readings.iter().map(|r| hiragana(r))) {
        // Same word: Sudachi merges the kana spelling into this one, or keeps
        // it in kana with the same reading (こと for 事, よう for 様).
        if kana != u.surface
            && let Some(v) = one_unit(an, &kana)
            && (v.normalized_form == u.normalized_form
                || (!v.oov
                    && v.kind() == Kind::Word
                    && v.reading == u.reading
                    && v.normalized_form
                        .chars()
                        .all(hanstat_analysis::chars::is_kana)))
        {
            add(v.key());
        }
    }
    Some(k)
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let an = Analyzer::load(Path::new(&a[0])).unwrap();
    let out = Path::new(&a[3]);
    let revision = &a[4];
    let keep: usize = a[5].parse().unwrap();

    // JLPT: level 1 = N5 … 5 = N1, so a higher level is harder, as in the
    // other lists. The easiest level wins.
    let mut level: HashMap<String, u8> = HashMap::new();
    let mut order: Vec<String> = Vec::new();
    let mut primary: std::collections::HashSet<String> = Default::default();
    let (mut entries, mut whole) = (0, 0);
    for n in (1..=5u8).rev() {
        for r in csv_rows(&Path::new(&a[1]).join(format!("n{n}.csv"))) {
            entries += 1;
            let lvl = 6 - n;
            let mut found = false;
            for spelling in r[0].split([';', '；']) {
                let s = spelling.trim().trim_matches(['～', '~', '〜']);
                if s.is_empty() {
                    continue;
                }
                let readings: Vec<&str> = r[1]
                    .split([';', '；'])
                    .map(|x| x.trim().trim_matches(['～', '~', '〜']))
                    .collect();
                let Some(ks) = keys(&an, s, &readings) else {
                    continue;
                };
                found = true;
                primary.insert(ks[0].clone());
                for k in ks {
                    if !level.contains_key(&k) {
                        order.push(k.clone());
                    }
                    let e = level.entry(k).or_insert(lvl);
                    *e = (*e).min(lvl);
                }
            }
            whole += found as usize;
        }
    }
    let mut tsv = String::from(
        "# JLPT vocabulary (unofficial): Jonathan Waller's lists, tanos.co.uk/jlpt, CC BY.\n\
         # Copy: github.com/jamsinclair/open-anki-jlpt-decks src/n1..n5.csv.\n\
         # Re-keyed by crates/analysis/examples/ja_build_lists.rs to the Japanese analysis\n\
         # key, normalized form and kana spelling (SudachiDict core 20261015): a word may have several lines.\n\
         # Format: level<TAB>key[<TAB>alt]. Level 1 = N5 … 5 = N1; a key listed at two levels keeps\n\
         # the easier. `alt` marks a word's other spellings, left out of word counts.\n",
    );
    for k in &order {
        let alt = if primary.contains(k) { "" } else { "\talt" };
        writeln!(tsv, "{}\t{k}{alt}", level[k]).unwrap();
    }
    std::fs::write(out.join("JLPT-Waller.tsv"), tsv).unwrap();
    let mut per = [0usize; 6];
    for (k, l) in &level {
        per[*l as usize] += primary.contains(k) as usize;
    }
    println!(
        "JLPT: {entries} entries, {whole} read as one word; {} keys, words N5..N1: {:?}",
        level.len(),
        &per[1..]
    );

    // Jiten: best rank per key, for the first `keep` rows.
    let rows = csv_rows(Path::new(&a[2]));
    let total = rows.len();
    let mut rank: HashMap<String, u32> = HashMap::new();
    let mut korder: Vec<String> = Vec::new();
    let mut single = 0;
    let start = std::time::Instant::now();
    for (i, r) in rows.iter().take(keep).enumerate() {
        let n: u32 = r[2].parse().unwrap();
        let ks = keys(&an, &r[0], &[r[1].as_str()]);
        single += ks.is_some() as usize;
        // A spelling Sudachi splits still ranks under itself.
        for k in ks.unwrap_or_else(|| vec![r[0].clone()]) {
            if !rank.contains_key(&k) {
                korder.push(k.clone());
            }
            let e = rank.entry(k).or_insert(n);
            *e = (*e).min(n);
        }
        if i % 20_000 == 0 {
            eprintln!("jiten {i}/{} {:.0?}", keep.min(total), start.elapsed());
        }
    }
    // Sorted by key (bytes), so the app binary-searches it as it is.
    korder.sort_unstable();
    let rows_kept = if keep >= total {
        format!("All {total} rows")
    } else {
        format!("The first {keep} of {total} rows")
    };
    let mut tsv = format!(
        "# Jiten (jiten.moe) Novel frequency list, revision \"Jiten (Novel) {revision}\", CC BY-SA 4.0.\n\
         # Source: api.jiten.moe/api/frequency-list/download?mediaType=Novel&downloadType=csv\n\
         # {rows_kept}, re-keyed by crates/analysis/examples/ja_build_lists.rs\n\
         # to the Japanese analysis key, normalized form and kana spelling (SudachiDict core\n\
         # 20261015); a key keeps its best rank. Format: rank<TAB>key, sorted by key.\n"
    );
    for k in &korder {
        writeln!(tsv, "{}\t{k}", rank[k]).unwrap();
    }
    // Compressed: 5.7 MB of text is 2.2 MB as gzip -9.
    let mut gz = flate2::write::GzEncoder::new(
        std::fs::File::create(out.join("Jiten-Novel.tsv.gz")).unwrap(),
        flate2::Compression::best(),
    );
    std::io::Write::write_all(&mut gz, tsv.as_bytes()).unwrap();
    let gz_len = gz.finish().unwrap().metadata().unwrap().len();
    println!(
        "Jiten: {} of {total} rows, {single} read as one word; {} keys, {} KB ({} KB gzip)",
        keep.min(total),
        rank.len(),
        tsv.len() / 1024,
        gz_len / 1024
    );
}

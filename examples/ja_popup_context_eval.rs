//! The popup's Japanese lookup on running text: at each word of the test
//! books (as Sudachi cuts them, with their inflections), the text from there
//! is looked up as a hover would, without and with the book's analysis
//! ([`hanstat::dict::lookup::JaHint`]), and the first entry must be that
//! word (its dictionary form as headword, or as reading for a kana form)
//! covering the whole of it (or more). Verbs and adjectives, and nouns;
//! words no dictionary has (names) are left out.
//!
//! Usage: ja_popup_context_eval <dictionaries dir> <paragraphs per book> <book>...
//! Needs HANSTAT_MODEL_DIR (or the app's cache) to hold SudachiDict.
use hanstat::dict::lookup::{Engine, JaHint};
use hanstat_reading_core::extract::{self, EncodingChoice};
use std::collections::HashMap;
use std::path::Path;
use std::time::Instant;

#[derive(Default)]
struct Tally {
    n: u64,
    plain: u64,
    hinted: u64,
    /// Of `hinted`, words a pitch dictionary has an accent for.
    pitch: u64,
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (mut e, errors) = Engine::load(Path::new(&a[0]), None);
    for err in errors {
        eprintln!("{err}");
    }
    e.set_book_lang(hanstat_reading_core::lang::Lang::Ja);
    let per_book: usize = a[1].parse().expect("paragraphs per book");
    let books = &a[2..];
    let mut tally: HashMap<&'static str, Tally> = HashMap::new();
    let mut worse: Vec<String> = Vec::new();
    let mut still: HashMap<String, u64> = HashMap::new();
    let t0 = Instant::now();
    let mut last = Instant::now();
    for (bi, path) in books.iter().enumerate() {
        let Ok(book) = extract::load(Path::new(path), EncodingChoice::Auto) else {
            continue;
        };
        let paras = book
            .sections
            .iter()
            .flat_map(|s| &s.paragraphs)
            .filter(|p| p.chars().count() >= 10)
            .take(per_book);
        for p in paras {
            for (at, _) in p.char_indices() {
                let Some(h) = hanstat::japanese::hint_at(p, at) else {
                    continue;
                };
                let first_char = p[at..].chars().next().unwrap_or(' ');
                if !first_char.is_alphanumeric() {
                    continue;
                }
                // A unit inside a word (the で, the いた of 呼んでいた) is
                // scored apart, whatever its part of speech.
                let kind = if h.inner {
                    Some("inner")
                } else {
                    kind_at(p, at)
                };
                let Some(kind) = kind else { continue };
                let slice: String = p[at..].chars().take(32).collect();
                let ok = |hint: Option<&JaHint>, e: &mut Engine| {
                    let r = match hint {
                        Some(h) => e.lookup_ja_hinted(&slice, h, 5, true),
                        None => e.lookup_limit(&slice, 5, true),
                    };
                    let g = r.groups.first()?;
                    // The word, covering it (or more: 出発した as 出発 + する).
                    let right = g.matched >= h.len
                        && h.forms.iter().any(|f| {
                            *f == g.headword
                                || (*f == g.reading
                                    && f.chars().all(hanstat_reading_core::chars::is_kana))
                        });
                    Some((
                        right,
                        format!("{}[{}]{}", g.headword, g.reading, g.matched),
                        !g.pitch.is_empty(),
                    ))
                };
                // Only words a dictionary has (not unknown names).
                let r = e.lookup_ja_hinted(&slice, &h, 32, true);
                let listed = r.groups.iter().any(|g| {
                    h.forms.iter().any(|f| {
                        *f == g.headword
                            || (*f == g.reading
                                && f.chars().all(hanstat_reading_core::chars::is_kana))
                    })
                });
                if !listed {
                    continue;
                }
                let plain = ok(None, &mut e);
                let hinted = ok(Some(&h), &mut e);
                let t = tally.entry(kind).or_default();
                t.n += 1;
                let (p_ok, h_ok) = (
                    plain.as_ref().is_some_and(|x| x.0),
                    hinted.as_ref().is_some_and(|x| x.0),
                );
                t.plain += p_ok as u64;
                t.hinted += h_ok as u64;
                t.pitch += (h_ok && hinted.as_ref().is_some_and(|x| x.2)) as u64;
                let word: String = slice.chars().take(h.len).collect();
                if p_ok && !h_ok && worse.len() < 30 {
                    worse.push(format!(
                        "{word} ({}) → {}",
                        h.forms.join("/"),
                        hinted.as_ref().map(|x| x.1.clone()).unwrap_or_default()
                    ));
                }
                if !h_ok {
                    *still
                        .entry(format!(
                            "{word} ({}) → {}",
                            h.forms.join("/"),
                            hinted.as_ref().map(|x| x.1.clone()).unwrap_or_default()
                        ))
                        .or_default() += 1;
                }
            }
        }
        if last.elapsed().as_secs() >= 5 || bi + 1 == books.len() {
            last = Instant::now();
            let el = t0.elapsed().as_secs_f64();
            let eta = el / (bi + 1) as f64 * (books.len() - bi - 1) as f64;
            eprintln!("{}/{} books, {el:.0}s, ETA {eta:.0}s", bi + 1, books.len());
        }
    }
    for (k, t) in &tally {
        println!(
            "{k}: {} words; right word first without the analysis {:.2}%, with it {:.2}%; of those, with a pitch accent {:.2}%",
            t.n,
            100.0 * t.plain as f64 / t.n as f64,
            100.0 * t.hinted as f64 / t.n as f64,
            100.0 * t.pitch as f64 / t.hinted.max(1) as f64
        );
    }
    println!("made worse by the analysis (first {}):", worse.len());
    for w in &worse {
        println!("  {w}");
    }
    let mut still: Vec<_> = still.into_iter().collect();
    still.sort_by_key(|s| std::cmp::Reverse(s.1));
    println!("still not first, most frequent:");
    for (w, n) in still.iter().take(40) {
        println!("  {n}\t{w}");
    }
}

/// The last paragraph analysed: its text and each unit's (start, POS 0, POS 1).
type LastParagraph = (String, Vec<(usize, String, String)>);

/// "inflected" for a verb or adjective, "noun" for a common noun, else
/// `None` (particles, names, symbols are not scored).
fn kind_at(p: &str, at: usize) -> Option<&'static str> {
    let an = hanstat::japanese::shared(&[]).ok()?;
    thread_local! {
        static LAST: std::cell::RefCell<LastParagraph> = Default::default();
    }
    LAST.with(|l| {
        let mut l = l.borrow_mut();
        if l.0 != p {
            let toks = an.tokens(p).ok()?;
            let units = hanstat::japanese::mode_b_units(&toks);
            l.1 = units
                .iter()
                .map(|u| (u.bytes.start, u.pos[0].clone(), u.pos[1].clone()))
                .collect();
            l.0 = p.to_owned();
        }
        let (_, p0, p1) = l.1.iter().find(|u| u.0 == at)?;
        match (p0.as_str(), p1.as_str()) {
            ("動詞" | "形容詞", "非自立可能") => None,
            ("動詞" | "形容詞", _) => Some("inflected"),
            ("名詞", "普通名詞") => Some("noun"),
            _ => None,
        }
    })
}

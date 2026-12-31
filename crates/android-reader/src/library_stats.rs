//! The Library's vocabulary statistics (Stats › Collection): the shared
//! `hanstat_stats::libstats` (as the desktop's Library › Stats) over
//! the shelf's profiles, with what is a name or known judged by the
//! [`VocabMatcher`].

use crate::vocab::VocabMatcher;
use hanstat_reading_core::chars::{is_han, is_hangul_syllable};
use hanstat_reading_core::lang::Lang;
use hanstat_reading_core::script::fold_t2s;
use hanstat_stats::libstats::{self, Collector};
use std::path::Path;
use std::sync::Arc;

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct LibraryStatsReport {
    /// Books whose word data could be read.
    pub books: u32,
    /// Distinct words across the books (Traditional and Simplified one).
    pub vocab: u64,
    /// Running words of every book, names included.
    pub running: u64,
    /// The most frequent words needed for 80, 90, 95 and 98% of the running words.
    pub cover_at: Vec<u64>,
    /// The library's coverage curve: the n most frequent words make up
    /// `percent` of the running words, at roughly log-spaced n.
    pub curve: Vec<CoveragePoint>,
    /// Distinct words known now.
    pub known_words: u64,
    /// Percent of running words known now, names left out.
    pub known_running: f64,
    /// Running words known now, names left out.
    pub known_running_words: u64,
    /// Distinct words neither known nor names.
    pub unknown_words: u64,
    /// Distinct words by the number of books they are in: "1", "2", "3–4"…
    pub spread: Vec<SpreadBucket>,
    /// Distinct words found in every book.
    pub in_every_book: u64,
    /// Chinese characters (Korean: Hangul syllables) in the running text.
    pub chars_total: u64,
    pub chars_unique: u64,
    /// Distinct characters in a known word.
    pub chars_known: u64,
    /// Characters needed for 80, 90, 95 and 98% of the running characters.
    pub chars_cover_at: Vec<u64>,
    /// Unknown words (not names) found in the most books.
    pub widespread: Vec<WideWord>,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct CoveragePoint {
    pub words: u64,
    pub percent: f64,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SpreadBucket {
    pub label: String,
    pub words: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct WideWord {
    /// How a book writes it (what marking it known records).
    pub word: String,
    pub books: u32,
    /// Occurrences in all the books.
    pub count: u64,
    /// Its levels in the bundled lists ("HSK 3", "TOCFL Level 1").
    pub levels: Vec<String>,
}

/// The stats of the shelf profiles at `paths` (missing ones left out),
/// judged by `matcher` now; `top`: how many widespread words to list.
/// Words met once are left out when the matcher says so (desktop
/// `skip_hapax`). Call off the main thread.
#[uniffi::export]
pub fn library_stats(
    paths: Vec<String>,
    matcher: Arc<VocabMatcher>,
    lang: String,
    top: u32,
) -> LibraryStatsReport {
    let lang = Lang::from_code(&lang).unwrap_or(Lang::Zh);
    let fold = lang.is_zh() && matcher.matches_script_variants();
    let key = |w: &str| if fold { fold_t2s(w) } else { w.to_owned() };
    let counted: fn(char) -> bool = match lang {
        Lang::Ko => is_hangul_syllable,
        Lang::Ja => hanstat_analysis::japanese::is_counted_char,
        Lang::Zh => is_han,
        l if l.is_latin() => char::is_alphabetic,
        _ => is_han,
    };
    let mut c = Collector::new(lang, counted, fold);
    for p in &paths {
        let Some(prof) = crate::library::load_profile(Path::new(p)) else {
            continue;
        };
        let names = matcher.book_names(prof.names.iter().map(String::as_str), lang);
        let ko_fallback = prof.analyzer
            == hanstat_reading_core::analysis_quality::AnalyzerKind::KoreanFallback;
        c.add_book(
            prof.words
                .iter()
                .filter(|(_, n)| !(matcher.skip_hapax && *n <= 1))
                .map(|(w, n)| {
                    let k = key(w);
                    libstats::Word {
                        name: names.marks(w),
                        known: matcher
                            .status_for_analysis(w, lang, ko_fallback)
                            .is_known(),
                        key: k,
                        shown: w,
                        count: *n,
                    }
                }),
        );
    }
    let s = c.finish(top as usize, |ch| matcher.char_known(ch, lang));
    let n = |v: &[usize]| v.iter().map(|&x| x as u64).collect::<Vec<u64>>();
    LibraryStatsReport {
        books: s.books as u32,
        vocab: s.vocab as u64,
        running: s.running,
        cover_at: n(&s.cover_at),
        curve: s
            .curve
            .iter()
            .map(|&(words, percent)| CoveragePoint {
                words: words as u64,
                percent,
            })
            .collect(),
        known_words: s.known_words as u64,
        known_running: s.known_running,
        known_running_words: s.known_running_words,
        unknown_words: s.unknown_words as u64,
        spread: libstats::spread_buckets(&s.spread)
            .into_iter()
            .map(|(label, words)| SpreadBucket {
                label,
                words: words as u64,
            })
            .collect(),
        in_every_book: s.spread.last().map_or(0, |&x| x as u64),
        chars_total: s.chars.total,
        chars_unique: s.chars.unique as u64,
        chars_known: s.chars.known as u64,
        chars_cover_at: n(&s.chars.cover_at),
        widespread: s
            .widespread
            .into_iter()
            .map(|w| WideWord {
                word: w.word,
                books: w.books as u32,
                count: w.count,
                levels: w.levels,
            })
            .collect(),
    }
}

/// Format widespread unknown words as UTF-8 CSV (with BOM) or plain TXT (one word per line),
/// matching desktop's Library › Stats › Vocabulary export.
#[uniffi::export]
pub fn format_widespread_unknown(words: Vec<WideWord>, as_csv: bool) -> String {
    let shared: Vec<libstats::WideWord> = words
        .into_iter()
        .map(|w| libstats::WideWord {
            word: w.word,
            books: w.books as usize,
            count: w.count,
            levels: w.levels,
        })
        .collect();
    if as_csv {
        libstats::format_widespread_csv(&shared)
    } else {
        libstats::format_widespread_txt(&shared)
    }
}

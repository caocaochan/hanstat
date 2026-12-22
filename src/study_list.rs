//! Study lists of a book as TSV files (the columns are
//! [`crate::dict::study_list`]'s, shared with Android): of the open book, and
//! of a Library book in the reading path.

use crate::analyze::{self, AnalysisOptions, Prepared};
use crate::extract::{Book, InputOptions};
use crate::history::{Entry, History};
use crate::segment::{self, SegmenterKind};
use crate::{books, known, korean, models, profile, settings};
use hanstat_analysis::study_list::{Words, first_paragraphs};
use hanstat_reading_core::lang::Lang;
use hanstat_reading_core::word_counts::WordCounts;
use std::collections::HashMap;

/// The words the user makes names in `lang`: for Chinese the user
/// dictionary, for other languages their own list.
pub fn user_words(lang: Lang, known: &known::Settings) -> Vec<String> {
    match lang {
        Lang::Zh => crate::load_user_dict().0,
        _ => known
            .lang_words(lang)
            .map(|w| w.names.clone())
            .unwrap_or_default(),
    }
}

/// What the lists of all books in one language share.
pub struct Sources {
    lang: Lang,
    /// Word counts over the Library's books in `lang`.
    library: WordCounts,
    dicts: crate::dict::lookup::Engine,
}

impl Sources {
    /// `library`: the ids of the Library's books in `lang`.
    pub fn load(lang: Lang, library: &[String]) -> Sources {
        let history = History::path();
        let mut counts = WordCounts::default();
        for id in library {
            if let Some(p) = profile::Profile::load(&profile::path_in(&history, id)) {
                counts.add(&p.words);
            }
        }
        Sources {
            lang,
            library: counts,
            dicts: crate::dict::lookup::Engine::load(&crate::dict::root(), None).0,
        }
    }

    /// The study list `words` (as the analysis counts them, with their counts)
    /// of an analysed book. Cuts it again to find where each word first
    /// appears in the `included` sections: call off the UI thread.
    pub fn tsv(
        &self,
        book: &Book,
        prep: &Prepared,
        included: &[bool],
        user: &[String],
        words: &[(String, u32)],
    ) -> String {
        self.write(words, &self.paragraphs(book, prep, included, user, words))
    }

    /// The study list `words` of a Library book, analysed again unless the
    /// saved analysis still fits. The second value says why the paragraphs
    /// are missing if the book can't be read.
    pub fn library_tsv(
        &self,
        entry: &Entry,
        kind: SegmenterKind,
        settings: &settings::Settings,
        known: &known::Settings,
        words: &[(String, u32)],
    ) -> (String, Option<String>) {
        let user = user_words(self.lang, known);
        match analysis(entry, kind, settings, known, &user) {
            Ok((book, prep)) => {
                let included: Vec<bool> = match entry.sections_for(book.sections.len()) {
                    Some(s) => s.to_vec(),
                    None => book.sections.iter().map(|s| s.default_included()).collect(),
                };
                (self.tsv(&book, &prep, &included, &user, words), None)
            }
            Err(e) => (self.write(words, &HashMap::new()), Some(e)),
        }
    }

    fn write(&self, words: &[(String, u32)], paragraphs: &HashMap<String, &str>) -> String {
        crate::dict::study_list::tsv(self.lang, words, &self.library, &self.dicts, paragraphs)
    }

    fn paragraphs<'b>(
        &self,
        book: &'b Book,
        prep: &Prepared,
        included: &[bool],
        user: &[String],
        words: &[(String, u32)],
    ) -> HashMap<String, &'b str> {
        let sections: Vec<_> = prep
            .stats
            .iter()
            .enumerate()
            .filter(|(i, _)| included.get(*i).copied().unwrap_or(false))
            .map(|(i, s)| (i, &s.words))
            .collect();
        let names = analyze::normalize_words(user);
        let (cutter, japanese);
        let analyzer = std::cell::OnceCell::new();
        let korean = |paragraphs: &[String]| -> Option<Vec<Vec<korean::Morpheme>>> {
            let analyzer = analyzer.get_or_init(|| {
                models::KIWI
                    .as_ref()
                    .is_some_and(|m| m.is_cached())
                    .then(|| korean::Analyzer::shared(&names).ok())
                    .flatten()
            });
            let analyzer = analyzer.as_ref()?;
            let tokens = paragraphs.iter().map(|p| analyzer.analyze(p).ok());
            Some(tokens.map(Option::unwrap_or_default).collect())
        };
        let cut = match self.lang {
            Lang::Zh => {
                if prep.segmenter_kind == SegmenterKind::Ltp {
                    let _ = segment::ltp_model();
                }
                let mut counts: HashMap<&str, u32> = HashMap::new();
                for (w, n) in sections.iter().flat_map(|(_, words)| words.iter()) {
                    *counts.entry(w).or_default() += n;
                }
                let counts: Vec<(String, u32)> =
                    counts.into_iter().map(|(w, n)| (w.to_owned(), n)).collect();
                cutter = hanstat_analysis::reader_words::ChineseCutter::new(
                    prep.segmenter_kind,
                    user,
                    &prep.known_words,
                    Some(&counts),
                    &prep.auto_names,
                    prep.variant,
                );
                match &cutter {
                    Ok(cutter) => Words::Chinese(cutter),
                    Err(_) => Words::AsWritten,
                }
            }
            Lang::Ko => Words::Korean(&korean),
            Lang::Ja => {
                japanese = crate::japanese::shared(&names).ok();
                Words::Japanese(japanese.as_deref())
            }
            lang => Words::European(
                lang,
                hanstat_analysis::european::forced_names(lang, user, &prep.auto_names),
            ),
        };
        let words: Vec<&str> = words.iter().map(|(w, _)| w.as_str()).collect();
        first_paragraphs(book, &sections, &words, &cut)
    }
}

/// A Library book's text and analysis, as the Library made them.
fn analysis(
    entry: &Entry,
    kind: SegmenterKind,
    settings: &settings::Settings,
    known: &known::Settings,
    user: &[String],
) -> Result<(Book, Prepared), String> {
    let path = books::stored(&books::dir_in(&History::path()), &entry.id)
        .unwrap_or_else(|| entry.path.clone());
    let cache = crate::cache::Cache::open();
    let input = settings.inputs_for(&path, Some(&entry.id));
    let book = InputOptions::load(input, &path, cache.as_ref())?;
    let zh = book.lang.is_zh();
    let (traditional, simplified) = analyze::detect_variant(&book);
    let prep = analyze::analyze_book_with_variant_ext(
        &book,
        kind,
        crate::script::classify(traditional, simplified),
        user,
        &if zh {
            known.segmenter_words()
        } else {
            Vec::new()
        },
        AnalysisOptions {
            llm_review: zh && settings.llm_segmentation && crate::seg_llm::models_ready(),
        },
        cache.as_ref(),
        &|_, _| {},
        &std::sync::atomic::AtomicBool::new(false),
    )?;
    Ok((book, prep))
}

//! Run on a reader worker only. Offsets are bytes relative to the committed slice.
use crate::{european, japanese, korean, reader_words::ChineseCutter};
use hanstat_reading_core::lang::Lang;

pub fn words(
    text: &str,
    lang: Lang,
    zh: Option<&ChineseCutter>,
    ja: Option<&japanese::Analyzer>,
    ko: impl FnOnce(&str) -> Option<Vec<korean::Morpheme>>,
) -> Option<Vec<(String, u32)>> {
    Some(match lang {
        Lang::Zh => zh?
            .cut_text(text)
            .into_iter()
            .map(|w| (w.word, w.start as u32))
            .collect(),
        Lang::Ko => ko(text)?
            .into_iter()
            .filter_map(|m| Some((m.lemma()?, m.bytes.start as u32)))
            .collect(),
        Lang::Ja => {
            let tokens = ja?.tokens(text).ok()?;
            japanese::mode_b_units(&tokens)
                .iter()
                .filter(|u| u.surface.chars().any(char::is_alphanumeric))
                .map(|u| (u.key().to_owned(), u.bytes.start as u32))
                .collect()
        }
        _ => european::analyze_paragraph(lang, text, &Default::default(), None)
            .into_iter()
            .filter_map(|t| Some((t.lemma, t.spans.first()?.start as u32)))
            .collect(),
    })
}

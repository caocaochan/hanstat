//! Fresh sentences from parts of the user's books already read.
//!
//! One in four repeats of a mature card shows another sentence from the user's
//! books (only from parts already read, with at least 95% known words), marked
//! "Another sentence". The card itself is never modified. Also supplies
//! alternative sentences for the Leech sheet ("Show another sentence").

use crate::card::{Block, Drawn, Line, Span, Style};
use hanstat_reading_core::knowledge::Knowledge;
use hanstat_reading_core::lang::Lang;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// Minimum share of known tokens required for a fresh sentence (95%).
pub const MIN_KNOWN_SHARE: f64 = 0.95;

/// Another sentence containing the card's word, from a part of a book already read.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FreshSentence {
    pub sentence: String,
    pub book_id: String,
    pub book_title: String,
    pub chapter: u32,
    pub offset: u64,
}

/// Callback supplied by Desktop / Android to search already-read parts of the
/// user's books for sentences containing `word` where ≥95% of words are known.
///
/// Arguments: `(lang, word, current_sentence, limit)`.
pub type SentenceFinder = Arc<dyn Fn(Lang, &str, &str, usize) -> Vec<FreshSentence> + Send + Sync>;

/// Whether this repeat of a card should show a fresh sentence automatically:
/// 1 in 4 repeats of a mature card (deterministic per card + reps + day).
#[allow(clippy::too_many_arguments)]
pub fn should_show_fresh(
    card_id: i64,
    reps: u32,
    days: f64,
    stability: Option<f64>,
    due_day: Option<i32>,
    due_at: Option<i64>,
    phase: crate::store::Phase,
    today_day: i32,
) -> bool {
    if reps == 0 || due_day.is_none() || due_at.is_some() || phase != crate::store::Phase::Review {
        return false;
    }
    let mature =
        days >= crate::today::MATURE || stability.is_some_and(|s| s >= crate::today::MATURE);
    if !mature {
        return false;
    }
    let mix = card_id
        .wrapping_mul(6364136223846793005u64 as i64)
        .wrapping_add(i64::from(reps).wrapping_mul(1442695040888963407u64 as i64))
        .wrapping_add(i64::from(today_day));
    (mix & 3) == 0
}

/// Splits a paragraph into trimmed sentences suitable for flashcards, keeping
/// trailing sentence punctuation attached.
pub fn split_sentences(paragraph: &str) -> Vec<(usize, &str)> {
    let mut out = Vec::new();
    let mut start = 0usize;
    let bytes = paragraph.as_bytes();
    for (idx, ch) in paragraph.char_indices() {
        let end_punct = matches!(ch, '。' | '！' | '？' | '!' | '?' | '.' | '…' | '\n');
        if end_punct {
            let mut end = idx + ch.len_utf8();
            // Include closing quotes/brackets right after sentence punctuation.
            while end < bytes.len() {
                let next = paragraph[end..].chars().next();
                if matches!(
                    next,
                    Some(
                        '”' | '」'
                            | '』'
                            | '》'
                            | '"'
                            | '\''
                            | ')'
                            | '）'
                            | '。'
                            | '！'
                            | '？'
                            | '!'
                            | '?'
                    )
                ) {
                    end += next.unwrap().len_utf8();
                } else {
                    break;
                }
            }
            let slice = paragraph[start..end].trim();
            if !slice.is_empty() {
                let trimmed_start = slice.as_ptr() as usize - paragraph.as_ptr() as usize;
                out.push((trimmed_start, slice));
            }
            start = end;
        }
    }
    if start < paragraph.len() {
        let slice = paragraph[start..].trim();
        if !slice.is_empty() {
            let trimmed_start = slice.as_ptr() as usize - paragraph.as_ptr() as usize;
            out.push((trimmed_start, slice));
        }
    }
    out
}

/// Checks whether a tokenized sentence meets the ≥95% known-words requirement
/// (ignoring punctuation/whitespace and treating `target_word` as known since
/// the card is testing it).
pub fn is_mostly_known<'a>(
    tokens: impl IntoIterator<Item = &'a str>,
    target_word: &str,
    knowledge: &Knowledge,
) -> bool {
    let mut total = 0usize;
    let mut known = 0usize;
    for tok in tokens {
        let t = tok.trim();
        if t.is_empty() || !t.chars().any(|c| c.is_alphanumeric()) {
            continue;
        }
        total += 1;
        if t == target_word || knowledge.word(t).is_known() {
            known += 1;
        }
    }
    if total < 2 {
        return false;
    }
    (known as f64) / (total as f64) >= MIN_KNOWN_SHARE
}

/// Replaces sentence blocks in a [`Drawn`] card (in memory only — the stored
/// note never changes) with `sentence`, highlighting `word` inside it when
/// found. Returns `true` if an existing sentence block was replaced; if `false`
/// (word-only card), appends the fresh sentence to the answer side.
pub fn apply_to_drawn(drawn: &mut Drawn, sentence: &str, word: &str) -> bool {
    let is_writing = drawn.writing.is_some();
    if let Some(prompt) = drawn.writing.as_mut() {
        let targets = crate::strokes::writing_targets(&prompt.word, prompt.prefer_ja);
        let built = crate::card::build_writing_sentence(sentence, &prompt.word, &targets);
        if !built.is_empty() {
            prompt.sentence = built;
        }
    }
    let line = make_sentence_line(sentence, word);
    // For standalone Writing cards (`Own::Write`), never overwrite `drawn.question`
    // with the un-clozed sentence (which would spoil the target characters).
    let mut replaced = if is_writing {
        false
    } else {
        replace_in_blocks(&mut drawn.question, &line)
    };
    replaced |= replace_in_blocks(&mut drawn.answer, &line);
    if !replaced {
        drawn.answer.push(Block::Text {
            style: Style::Sentence,
            lines: vec![line],
        });
    }
    replaced
}

fn make_sentence_line(sentence: &str, word: &str) -> Line {
    if !word.is_empty()
        && let Some(pos) = sentence.find(word)
    {
        let mut spans = Vec::new();
        if pos > 0 {
            spans.push(Span {
                text: sentence[..pos].to_owned(),
                ..Span::default()
            });
        }
        spans.push(Span {
            text: word.to_owned(),
            bold: true,
            accent: true,
            ..Span::default()
        });
        let after = pos + word.len();
        if after < sentence.len() {
            spans.push(Span {
                text: sentence[after..].to_owned(),
                ..Span::default()
            });
        }
        return Line {
            spans,
            ..Line::default()
        };
    }
    Line {
        spans: vec![Span {
            text: sentence.to_owned(),
            ..Span::default()
        }],
        ..Line::default()
    }
}

fn replace_in_blocks(blocks: &mut [Block], line: &Line) -> bool {
    let mut replaced = false;
    for b in blocks {
        match b {
            Block::Text {
                style: Style::Sentence,
                lines,
            } => {
                *lines = vec![line.clone()];
                replaced = true;
            }
            Block::Split { blocks, .. } => {
                replaced |= replace_in_blocks(blocks, line);
            }
            Block::Pages { pages } => {
                for page in pages {
                    replaced |= replace_in_blocks(&mut page.blocks, line);
                }
            }
            Block::Folds { folds } => {
                for fold in folds {
                    replaced |= replace_in_blocks(&mut fold.blocks, line);
                }
            }
            _ => {}
        }
    }
    replaced
}

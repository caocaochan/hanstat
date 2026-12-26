//! Book-priority ordering for new cards (`Order::Book`) and Chapter preparation.

use crate::Result;
use crate::make::{self, Word, book_tags};
use crate::store::{Act, Card, Kind, Note, Role, Source};
use crate::today;
use hanstat_reading_core::anki_template::AnkiCardData;
use hanstat_reading_core::knowledge::fold;
use hanstat_reading_core::lang::Lang;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::Path;

/// Word priorities from the book currently being read, for [`crate::rules::Order::Book`].
///
/// New cards whose words appear in `next_chapter` come first, then
/// `rest_of_book`, then by `frequency` (higher count first), then as added.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BookOrder {
    pub book_id: String,
    pub next_chapter: HashMap<String, u32>,
    pub rest_of_book: HashMap<String, u32>,
}

impl BookOrder {
    /// Priority key for sorting new cards (lower tuple comes first).
    pub fn rank(&self, word: &str, fold_zh: bool) -> (u8, std::cmp::Reverse<u32>) {
        let key = fold(word.trim(), fold_zh);
        if let Some(&n) = self.next_chapter.get(&key) {
            return (0, std::cmp::Reverse(n));
        }
        if let Some(&n) = self.rest_of_book.get(&key) {
            return (1, std::cmp::Reverse(n));
        }
        (2, std::cmp::Reverse(0))
    }
}

/// Whether an unknown word in a chapter already has a 夜读 card.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExistingCard {
    pub card_id: i64,
    pub note_id: i64,
    pub deck_id: i64,
    /// True if the card is still new (can be pulled forward instead of duplicated).
    pub is_new: bool,
}

/// One unknown word candidate for Chapter preparation (`prepare.png`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChapterWord {
    pub word: String,
    pub reading: String,
    pub meaning: String,
    /// Occurrences in the target chapter.
    pub count: u32,
    /// First token index in the chapter (for "Chapter order" sorting).
    pub first_pos: u32,
    /// Example sentence from the chapter.
    pub sentence: String,
    /// UTF-16 offset in the chapter for the source anchor.
    pub offset: u64,
    /// Existing card in `review.db` if this word already has one.
    pub existing: Option<ExistingCard>,
}

/// Complete chapter preparation payload shared between Desktop and Android.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PreparePlan {
    pub book_id: String,
    pub book_title: String,
    pub chapter: u32,
    pub chapter_title: String,
    pub lang: Option<Lang>,
    /// Total running word tokens in the chapter (excluding punctuation/names).
    pub total_tokens: u32,
    /// Tokens already known before adding any cards.
    pub known_tokens: u32,
    /// Candidate unknown words (excluding known words and names).
    pub words: Vec<ChapterWord>,
}

impl PreparePlan {
    /// Coverage percentage (0.0..=100.0) before adding any prepared cards.
    pub fn base_coverage_pct(&self) -> f64 {
        if self.total_tokens == 0 {
            return 100.0;
        }
        (f64::from(self.known_tokens) / f64::from(self.total_tokens) * 100.0).clamp(0.0, 100.0)
    }

    /// Coverage percentage (0.0..=100.0) if `selected` word indices are learned.
    pub fn with_selected_pct(&self, selected: &HashSet<usize>) -> f64 {
        if self.total_tokens == 0 {
            return 100.0;
        }
        let added: u32 = selected
            .iter()
            .filter_map(|&i| self.words.get(i))
            .map(|w| w.count)
            .sum();
        let total_known = self
            .known_tokens
            .saturating_add(added)
            .min(self.total_tokens);
        (f64::from(total_known) / f64::from(self.total_tokens) * 100.0).clamp(0.0, 100.0)
    }

    /// Default initial selection: words occurring ≥2 times (up to 20), or the
    /// top 10 most useful words if every unknown word appears only once.
    pub fn default_selection(&self) -> HashSet<usize> {
        let mut by_use: Vec<usize> = (0..self.words.len()).collect();
        by_use.sort_by(|&a, &b| {
            self.words[b]
                .count
                .cmp(&self.words[a].count)
                .then(self.words[a].first_pos.cmp(&self.words[b].first_pos))
        });
        let frequent: HashSet<usize> = by_use
            .iter()
            .copied()
            .filter(|&i| self.words[i].count >= 2)
            .take(20)
            .collect();
        if !frequent.is_empty() {
            frequent
        } else {
            by_use.into_iter().take(10).collect()
        }
    }
}

/// Looks up which candidate words already have a card in `review.db` for `lang`.
pub fn match_existing_cards(
    db: &Connection,
    lang: Lang,
    words: &[String],
    fold_zh: bool,
) -> Result<HashMap<String, ExistingCard>> {
    let wanted: HashMap<String, String> = words
        .iter()
        .map(|w| (fold(w.trim(), lang.is_zh() && fold_zh), w.clone()))
        .collect();
    if wanted.is_empty() {
        return Ok(HashMap::new());
    }

    let mut kinds: HashMap<i64, Vec<Role>> = HashMap::new();
    for kind in Kind::all(db)? {
        kinds.insert(kind.id, kind.roles);
    }

    let mut q = db.prepare_cached(
        "SELECT c.id, c.note, c.deck, c.due_day, c.due_at, c.reps, n.kind, n.lang, n.fields
         FROM cards c
         JOIN notes n ON n.id = c.note
         WHERE c.paused = 0",
    )?;
    let mut found = HashMap::new();
    let mut rows = q.query([])?;
    while let Some(r) = rows.next()? {
        let note_lang: Option<Lang> = r
            .get::<_, Option<String>>(7)?
            .and_then(|s| Lang::from_code(&s));
        if note_lang.is_some() && note_lang != Some(lang) {
            continue;
        }
        let kind_id: i64 = r.get(6)?;
        let fields_raw: String = r.get(8)?;
        let fields: Vec<String> = serde_json::from_str(&fields_raw).unwrap_or_default();
        let roles = kinds.get(&kind_id).map_or(&[][..], Vec::as_slice);
        let stub = Note {
            id: 0,
            guid: String::new(),
            kind: kind_id,
            lang: note_lang,
            fields,
            tags: vec![],
            media: Default::default(),
            source: None,
            imported: None,
            taken: None,
            times: Default::default(),
            changed: 0,
        };
        let (head, is_word) = today::headline(&stub, roles);
        if !is_word || head.trim().is_empty() {
            continue;
        }
        let key = fold(head.trim(), lang.is_zh() && fold_zh);
        if let Some(orig) = wanted.get(&key) {
            let due_day: Option<i32> = r.get(3)?;
            let due_at: Option<i64> = r.get(4)?;
            let reps: u32 = r.get(5)?;
            let is_new = due_day.is_none() && due_at.is_none() && reps == 0;
            let entry = ExistingCard {
                card_id: r.get(0)?,
                note_id: r.get(1)?,
                deck_id: r.get(2)?,
                is_new,
            };
            // Prefer keeping an existing new card so it can be pulled forward.
            found
                .entry(orig.clone())
                .and_modify(|cur: &mut ExistingCard| {
                    if !cur.is_new && entry.is_new {
                        *cur = entry.clone();
                    }
                })
                .or_insert(entry);
        }
    }
    Ok(found)
}

/// One word to add as a new card during Chapter preparation.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PrepareNewItem {
    pub word: String,
    pub reading: String,
    pub meaning: String,
    pub sentence: String,
    pub offset: u64,
}

/// Result of committing a Chapter preparation batch.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PreparedResult {
    /// All card IDs ready to study right now (pulled-forward existing new cards
    /// followed by newly created cards).
    pub card_ids: Vec<i64>,
    /// Newly created `(word, note_id)` pairs (so callers can log Vocabulary > History).
    pub added_notes: Vec<(String, i64)>,
    /// Number of existing new cards pulled forward instead of duplicated.
    pub pulled_forward: u32,
}

/// Pulls existing new cards to the front of their deck's new-card queue and
/// creates new word cards for the remaining selected words, returning all card
/// IDs ready to study immediately.
#[allow(clippy::too_many_arguments)]
pub fn commit_prepare(
    act: &Act,
    media_dir: &Path,
    deck: Option<i64>,
    lang: Lang,
    book_id: &str,
    book_title: &str,
    chapter: u32,
    new_items: &[PrepareNewItem],
    pull_forward: &[i64],
) -> Result<PreparedResult> {
    let mut result = PreparedResult::default();

    // 1. Pull existing new cards forward via `place` (before the smallest place in their deck).
    // Iterate in reverse priority order so the highest-priority word gets the
    // lowest `place` (since `queue.rs` sorts by `ORDER BY place, id` ascending).
    let now = crate::store::now_ms();
    let mut min_place_by_deck: HashMap<i64, i64> = HashMap::new();
    let mut pulled_ids: Vec<i64> = Vec::with_capacity(pull_forward.len());
    for &card_id in pull_forward.iter().rev() {
        let Some(mut card) = Card::read(act, card_id)? else {
            continue;
        };
        if card.due_day.is_some() || card.due_at.is_some() || card.reps > 0 {
            // Already studied; still include in immediate study batch if requested,
            // without altering its scheduling or duplicating it.
            pulled_ids.push(card.id);
            continue;
        }
        let next_place = match min_place_by_deck.get_mut(&card.deck) {
            Some(p) => {
                *p -= 1;
                *p
            }
            None => {
                let min_p: Option<i64> = act
                    .query_row(
                        "SELECT min(place) FROM cards WHERE deck=?1 AND due_day IS NULL",
                        [card.deck],
                        |r| r.get(0),
                    )
                    .optional()?
                    .flatten();
                let start = min_p.unwrap_or(0) - 1;
                min_place_by_deck.insert(card.deck, start);
                start
            }
        };
        card.place = next_place;
        card.paused = false;
        card.changed = now.max(card.changed + 1);
        act.put_card(&card)?;
        pulled_ids.push(card.id);
        result.pulled_forward += 1;
    }
    pulled_ids.reverse();
    result.card_ids.extend(pulled_ids);

    // 2. Create new cards for words without an existing card.
    let tags = book_tags(book_title, Some(chapter));
    for item in new_items {
        let mut data = AnkiCardData {
            lang,
            book_word: item.word.clone(),
            headword: item.word.clone(),
            reading: item.reading.clone(),
            book_title: book_title.to_owned(),
            cloze: make::cloze_around(&item.sentence, &item.word),
            ..AnkiCardData::default()
        };
        if !item.meaning.is_empty() {
            data.typed_definition = item.meaning.clone();
        }
        let source = Source {
            book: book_id.to_owned(),
            chapter,
            offset: item.offset,
            sentence: item.sentence.clone(),
        };
        let word_card = Word {
            data,
            source: Some(source),
            tags: tags.clone(),
            ..Word::default()
        };
        let mut draft = word_card.draft(media_dir);
        draft.deck = deck;
        let written = make::add(act, &draft)?;
        let card_id: Option<i64> = act
            .query_row(
                "SELECT id FROM cards WHERE note=?1 ORDER BY ord LIMIT 1",
                params![written.note],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(cid) = card_id {
            result.card_ids.push(cid);
        }
        result.added_notes.push((item.word.clone(), written.note));
    }

    Ok(result)
}

//! Known words from 夜读 cards, and normalized snapshots for Progress.
//!
//! This module depends only on `hanstat-reading-core` (never on `stats` or
//! `progress`). Desktop and Android convert [`ProgressSnapshot`] into
//! `hanstat_progress::history::reviews::Batch`.

use crate::Result;
use crate::day::Today;
use crate::own::Own;
use crate::rules::Decks;
use crate::store::{Kind, Note, Phase, Role, made_at};
use crate::today::{self, MATURE};
use hanstat_reading_core::knowledge::{Knowledge, Status, fold};
use hanstat_reading_core::lang::Lang;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};

/// One word taught by a 夜读 card, with its best Anki-equivalent status.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct WordStatus {
    pub lang: Option<Lang>,
    pub word: String,
    pub status: Status,
}

/// Maps a 夜读 card's scheduling state into the shared [`Status`] scale using
/// the same maturity threshold as Settings.
#[allow(clippy::too_many_arguments)]
pub fn card_status(
    due_day: Option<i32>,
    due_at: Option<i64>,
    reps: u32,
    days: f64,
    stability: Option<f64>,
    phase: Phase,
    mature_by_stability: bool,
    mature_days: f64,
) -> Status {
    if due_day.is_none() && due_at.is_none() && reps == 0 {
        return Status::New;
    }
    if due_at.is_some() || matches!(phase, Phase::Learning(_) | Phase::Relearning(_)) || days <= 0.0
    {
        return Status::Learning;
    }
    let threshold = if mature_days.is_finite() && mature_days > 0.0 {
        mature_days
    } else {
        MATURE
    };
    let value = if mature_by_stability {
        stability.unwrap_or(days)
    } else {
        days
    };
    if value >= threshold {
        Status::Mature
    } else {
        Status::Young
    }
}

/// All known-word entries from 夜读 decks whose `known` option is enabled.
///
/// Each card in a `known == true` deck contributes its word field (from the
/// note's `Role::Word` field) at its computed [`Status`]. Cards in paused decks
/// or paused cards are skipped unless `include_paused` is true.
pub fn known_words(
    db: &Connection,
    decks: &Decks,
    mature_by_stability: bool,
    mature_days: f64,
    include_paused: bool,
) -> Result<Vec<WordStatus>> {
    let mut kinds: HashMap<i64, Vec<Role>> = HashMap::new();
    {
        let mut q = db.prepare_cached("SELECT id,roles FROM kinds")?;
        let mut rows = q.query([])?;
        while let Some(r) = rows.next()? {
            let id: i64 = r.get(0)?;
            let raw: String = r.get(1)?;
            let roles: Vec<Role> = serde_json::from_str(&raw).unwrap_or_default();
            kinds.insert(id, roles);
        }
    }

    let mut q = db.prepare_cached(
        "SELECT c.deck, c.due_day, c.due_at, c.days, c.stability, c.reps, c.paused, c.phase,
                n.kind, n.lang, n.fields
         FROM cards c
         JOIN notes n ON n.id = c.note",
    )?;
    let mut out = Vec::new();
    let mut rows = q.query([])?;
    while let Some(r) = rows.next()? {
        let deck_id: i64 = r.get(0)?;
        if !decks.known(deck_id) {
            continue;
        }
        let paused: bool = r.get(6)?;
        if !include_paused && (paused || decks.path(deck_id).any(|d| d.paused)) {
            continue;
        }
        let due_day: Option<i32> = r.get(1)?;
        let due_at: Option<i64> = r.get(2)?;
        let days: f64 = r.get(3)?;
        let stability: Option<f64> = r.get(4)?;
        let reps: u32 = r.get(5)?;
        let phase_num: i64 = r.get(7)?;
        let phase = match phase_num {
            0 => Phase::Review,
            1.. => Phase::Learning((phase_num.unsigned_abs().clamp(1, 100) - 1) as u8),
            _ => Phase::Relearning((phase_num.unsigned_abs().clamp(1, 100) - 1) as u8),
        };
        let status = card_status(
            due_day,
            due_at,
            reps,
            days,
            stability,
            phase,
            mature_by_stability,
            mature_days,
        );
        let kind_id: i64 = r.get(8)?;
        if kind_id == Own::Write.id() && !decks.rules.writing_counts_as_known {
            continue;
        }
        let note_lang: Option<Lang> = r
            .get::<_, Option<String>>(9)?
            .and_then(|s| Lang::from_code(&s))
            .or_else(|| decks.path(deck_id).find_map(|d| d.lang));
        let fields_raw: String = r.get(10)?;
        let fields: Vec<String> = serde_json::from_str(&fields_raw).unwrap_or_default();
        let roles = kinds.get(&kind_id).map_or(&[][..], Vec::as_slice);
        let note_stub = Note {
            id: 0,
            guid: String::new(),
            kind: kind_id,
            lang: note_lang,
            fields,
            tags: vec![],
            media: BTreeMap::new(),
            source: None,
            imported: None,
            taken: None,
            times: BTreeMap::new(),
            changed: 0,
        };
        let (word, is_word) = today::headline(&note_stub, roles);
        if !is_word || word.trim().is_empty() {
            continue;
        }
        out.push(WordStatus {
            lang: note_lang,
            word,
            status,
        });
    }
    Ok(out)
}

/// Merges 夜读 [`WordStatus`] entries for `lang` into `knowledge`, always
/// keeping the better status (`Status::max`) so Anki and 夜读 never double-count.
pub fn merge_into(knowledge: &mut Knowledge, lang: Lang, words: &[WordStatus]) {
    for entry in words {
        if entry.lang == Some(lang) {
            knowledge.add(&entry.word, entry.status);
        }
    }
}

/// Normalized card row exported for Progress (`hanstat-progress` converts this
/// directly into `history::reviews::Card`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProgressCard {
    pub id: i64,
    pub note: i64,
    /// Stable dedup key (`<note.guid>:<card.ord>`) matching Anki imports so a
    /// card present in both Anki and 夜读 counts once.
    pub guid: String,
    pub deck: String,
    pub words: BTreeMap<String, String>,
    pub status: String,
    pub suspended: bool,
    pub filtered: bool,
    pub due: Option<i32>,
}

/// Normalized review row exported for Progress.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProgressReview {
    pub id: i64,
    pub card: i64,
    pub rating: u8,
    pub interval: i32,
    pub previous: i32,
    pub kind: u8,
    pub duration: u32,
    pub day: i32,
}

/// Daily limits of one deck for Progress forecasts.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProgressLimit {
    pub deck: String,
    pub new: Option<u32>,
    pub reviews: Option<u32>,
}

/// One language's complete normalized snapshot from `review.db`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProgressSnapshot {
    pub lang: Lang,
    pub scanned: i64,
    pub threshold: Option<f64>,
    pub suspended: bool,
    pub cards: Vec<ProgressCard>,
    pub reviews: Vec<ProgressReview>,
    pub limits: Vec<ProgressLimit>,
}

fn deck_full_name(decks: &Decks, deck_id: i64) -> String {
    let mut parts: Vec<&str> = decks.path(deck_id).map(|d| d.name.as_str()).collect();
    parts.reverse();
    parts.join("::")
}

/// Reads all cards, reviews, and deck limits for `lang` from `review.db` in the
/// normalized shape that Progress ingests.
#[allow(clippy::too_many_arguments)]
pub fn export_progress(
    db: &Connection,
    decks: &Decks,
    lang: Lang,
    today: &Today,
    mature_by_stability: bool,
    mature_days: f64,
    include_paused: bool,
    fold_zh: bool,
) -> Result<ProgressSnapshot> {
    let mut kinds: HashMap<i64, Vec<Role>> = HashMap::new();
    for kind in Kind::all(db)? {
        kinds.insert(kind.id, kind.roles);
    }

    let mut cards = Vec::new();
    let mut card_ids: HashMap<i64, ()> = HashMap::new();
    let mut deck_names_seen: HashMap<i64, String> = HashMap::new();

    {
        let mut q = db.prepare_cached(
            "SELECT c.id, c.note, c.ord, c.deck, c.due_day, c.due_at, c.days, c.stability,
                    c.reps, c.paused, c.phase, n.guid, n.kind, n.lang, n.fields
             FROM cards c
             JOIN notes n ON n.id = c.note
             ORDER BY c.id",
        )?;
        let mut rows = q.query([])?;
        while let Some(r) = rows.next()? {
            let deck_id: i64 = r.get(3)?;
            let note_lang: Option<Lang> = r
                .get::<_, Option<String>>(13)?
                .and_then(|s| Lang::from_code(&s))
                .or_else(|| decks.path(deck_id).find_map(|d| d.lang));
            if note_lang != Some(lang) {
                continue;
            }
            let card_id: i64 = r.get(0)?;
            let note_id: i64 = r.get(1)?;
            let ord: u32 = r.get(2)?;
            let due_day: Option<i32> = r.get(4)?;
            let due_at: Option<i64> = r.get(5)?;
            let days: f64 = r.get(6)?;
            let stability: Option<f64> = r.get(7)?;
            let reps: u32 = r.get(8)?;
            let paused: bool = r.get(9)?;
            let phase_num: i64 = r.get(10)?;
            let phase = match phase_num {
                0 => Phase::Review,
                1.. => Phase::Learning((phase_num.unsigned_abs().clamp(1, 100) - 1) as u8),
                _ => Phase::Relearning((phase_num.unsigned_abs().clamp(1, 100) - 1) as u8),
            };
            let guid: String = r.get(11)?;
            let kind_id: i64 = r.get(12)?;
            let fields_raw: String = r.get(14)?;
            let fields: Vec<String> = serde_json::from_str(&fields_raw).unwrap_or_default();
            let roles = kinds.get(&kind_id).map_or(&[][..], Vec::as_slice);
            let note_stub = Note {
                id: note_id,
                guid: guid.clone(),
                kind: kind_id,
                lang: Some(lang),
                fields,
                tags: vec![],
                media: BTreeMap::new(),
                source: None,
                imported: None,
                taken: None,
                times: BTreeMap::new(),
                changed: 0,
            };
            let counts_as_known = decks.known(deck_id)
                && (kind_id != crate::own::Own::Write.id() || decks.rules.writing_counts_as_known);
            let mut words = BTreeMap::new();
            if counts_as_known {
                let (word, _) = today::headline(&note_stub, roles);
                let trimmed = word.trim();
                if !trimmed.is_empty() && trimmed.len() <= 4096 {
                    let key = fold(trimmed, lang.is_zh() && fold_zh);
                    words.insert(key, trimmed.to_owned());
                }
            }
            let status = card_status(
                due_day,
                due_at,
                reps,
                days,
                stability,
                phase,
                mature_by_stability,
                mature_days,
            );
            let status_label = match status {
                Status::Mature => "Mature",
                Status::Young => "Young",
                Status::Learning => "Learning",
                _ => "New",
            };
            let deck_paused = decks.path(deck_id).any(|d| d.paused);
            let deck_name = deck_names_seen
                .entry(deck_id)
                .or_insert_with(|| deck_full_name(decks, deck_id))
                .clone();
            // Positive IDs required by Progress Batch::validate; keep full 64-bit
            // note IDs so notes created in the same millisecond never collide.
            let norm_id = card_id.max(1);
            let norm_note = note_id.max(1);
            card_ids.insert(card_id, ());
            cards.push(ProgressCard {
                id: norm_id,
                note: norm_note,
                guid: format!("{guid}:{ord}"),
                deck: deck_name,
                words,
                status: status_label.to_owned(),
                suspended: paused || deck_paused,
                filtered: false,
                due: due_day.filter(|d| (-25567..=2932896).contains(d)),
            });
        }
    }

    // Include deleted cards of this language (from `gone`) that still have
    // reviews so Progress counts reviews of deleted cards too (§7, §17).
    let mut deleted_lang_cards: std::collections::HashSet<i64> = std::collections::HashSet::new();
    {
        let mut q = db.prepare_cached("SELECT id FROM gone WHERE what='card' AND lang=?1")?;
        let mut rows = q.query([lang.tag()])?;
        while let Some(r) = rows.next()? {
            let cid: i64 = r.get(0)?;
            if cid > 0 && !card_ids.contains_key(&cid) {
                deleted_lang_cards.insert(cid);
            }
        }
    }

    // Export reviews for live + deleted cards of this language, strictly ascending
    // by millisecond timestamp (required by Progress Batch::validate).
    let mut reviews = Vec::new();
    let mut seen_deleted_with_reviews: std::collections::HashSet<i64> =
        std::collections::HashSet::new();
    if !card_ids.is_empty() || !deleted_lang_cards.is_empty() {
        let mut q = db.prepare_cached(
            "SELECT id, card, day, how, rating, took, days_before, days_after
             FROM reviews
             ORDER BY id",
        )?;
        let mut rows = q.query([])?;
        let mut last_id = 0i64;
        while let Some(r) = rows.next()? {
            let card_id: i64 = r.get(1)?;
            let is_live = card_ids.contains_key(&card_id);
            let is_deleted = !is_live && deleted_lang_cards.contains(&card_id);
            if !is_live && !is_deleted {
                continue;
            }
            if is_deleted && seen_deleted_with_reviews.insert(card_id) {
                cards.push(ProgressCard {
                    id: card_id,
                    note: card_id,
                    guid: format!("deleted:{card_id}"),
                    deck: "(Deleted)".to_owned(),
                    words: BTreeMap::new(),
                    status: "New".to_owned(),
                    suspended: true,
                    filtered: false,
                    due: None,
                });
            }
            let raw_id: i64 = r.get(0)?;
            let day: i32 = r.get(2)?;
            let how: u8 = r.get(3)?;
            let rating: u8 = r.get(4)?;
            let took: u32 = r.get(5)?;
            let before: f64 = r.get(6)?;
            let after: f64 = r.get(7)?;
            let mut ts = made_at(raw_id).clamp(1, 253_402_300_799_999);
            // Keep timestamp strictly increasing and within 2 days of `day` as validated by Progress.
            if ts <= last_id {
                ts = last_id + 1;
            }
            if (i64::from(day) - ts / 86_400_000).abs() > 2 {
                ts = (i64::from(day) * 86_400_000 + 43_200_000).max(last_id + 1);
            }
            if ts > 253_402_300_799_999 {
                continue;
            }
            last_id = ts;
            reviews.push(ProgressReview {
                id: ts,
                card: card_id.max(1),
                rating: rating.min(4),
                interval: after.round() as i32,
                previous: before.round() as i32,
                kind: how,
                duration: took,
                day,
            });
        }
    }

    let mut limits: Vec<ProgressLimit> = deck_names_seen
        .into_iter()
        .map(|(deck_id, deck)| {
            let (own_new, own_rev) = decks.limits(deck_id);
            ProgressLimit {
                deck,
                new: own_new.or(Some(decks.rules.new)),
                reviews: own_rev.or(decks.rules.repeats),
            }
        })
        .collect();
    limits.sort_by(|a, b| a.deck.cmp(&b.deck));
    limits.dedup_by(|a, b| a.deck == b.deck);

    Ok(ProgressSnapshot {
        lang,
        scanned: today.now.clamp(1, 253_402_300_799_999),
        threshold: mature_by_stability.then_some(mature_days),
        suspended: include_paused,
        cards,
        reviews,
        limits,
    })
}

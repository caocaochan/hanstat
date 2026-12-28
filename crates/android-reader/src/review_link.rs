//! M9 Android bridge: known words from 夜读 cards, new-card book priority
//! (`Order::Book`), Chapter preparation, Fresh sentences, and Progress sync.

use crate::ReaderBook;
use crate::ReaderError;
use crate::dict::DictionaryEngine;
use crate::review::error;
use crate::review_desk::{ReviewDesk, text};
use crate::vocab::VocabMatcher;
use hanstat_analysis::encounters;
use hanstat_progress::history::{
    Store as ProgressStore, digest,
    reviews::{Batch, Card as ProgressCard, Limit as ProgressLimit, Review as ProgressReview},
};
use hanstat_reading_core::knowledge::Status;
use hanstat_reading_core::lang::Lang;
use hanstat_review::fresh::{self, FreshSentence};
use hanstat_review::make;
use hanstat_review::prepare::{BookOrder, ChapterWord, PrepareNewItem, PreparePlan};
use serde::Deserialize;
use serde_json::json;
use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::Arc;

#[derive(Deserialize)]
struct ReadBookRef {
    id: String,
    title: String,
    path: String,
    lang: String,
    /// Chapters already completely read.
    #[serde(default)]
    read_chapters: Vec<u32>,
    /// Current chapter being read (only text before `current_offset` is searched).
    #[serde(default)]
    current_chapter: Option<u32>,
    #[serde(default)]
    current_offset: u32,
}

fn tokenize_with_analyzers(
    lang: Lang,
    text_in: &str,
    zh: Option<&hanstat_analysis::reader_words::ChineseCutter>,
    ja: Option<&hanstat_analysis::japanese::Analyzer>,
) -> Vec<(String, u32)> {
    encounters::words(text_in, lang, zh, ja, |t| {
        let m = crate::korean::morphology()?;
        let mut items = crate::korean::analyzer(m, &[])(&[t.to_owned()]).ok()?;
        items.pop()
    })
    .unwrap_or_default()
}

fn tokenize_for_lang(matcher: &VocabMatcher, lang: Lang, text_in: &str) -> Vec<(String, u32)> {
    let ja = lang.is_ja().then(crate::japanese::analyzer).flatten();
    let zh = lang
        .is_zh()
        .then(|| matcher.chinese_cutter_for_text(text_in))
        .flatten();
    tokenize_with_analyzers(lang, text_in, zh.as_ref(), ja.as_deref())
}

/// Resolves a batch of UTF-16 code-unit offsets to UTF-8 byte offsets in one linear scan.
fn resolve_utf16_bytes(s: &str, targets: &[u32]) -> HashMap<u32, usize> {
    let mut sorted: Vec<u32> = targets.to_vec();
    sorted.sort_unstable();
    sorted.dedup();
    let mut out = HashMap::with_capacity(sorted.len());
    let mut ti = 0usize;
    let mut acc = 0u32;
    for (bi, ch) in s.char_indices() {
        while ti < sorted.len() && acc >= sorted[ti] {
            out.insert(sorted[ti], bi);
            ti += 1;
        }
        if ti >= sorted.len() {
            break;
        }
        acc += ch.len_utf16() as u32;
    }
    while ti < sorted.len() {
        out.insert(sorted[ti], s.len());
        ti += 1;
    }
    out
}

fn utf16_offset_at_byte(s: &str, byte_idx: usize) -> u64 {
    let clamped = byte_idx.min(s.len());
    let mut end = clamped;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    s[..end].encode_utf16().count() as u64
}

fn find_sentence_around(
    chapter_text: &str,
    byte_pos: usize,
    base_u16: u32,
    word: &str,
) -> (String, u64) {
    // Isolate paragraph containing `byte_pos`.
    let clamped = byte_pos.min(chapter_text.len());
    let p_start = chapter_text[..clamped].rfind('\n').map_or(0, |i| i + 1);
    let p_end = chapter_text[clamped..]
        .find('\n')
        .map_or(chapter_text.len(), |i| clamped + i);
    let para = &chapter_text[p_start..p_end];
    let rel = clamped.saturating_sub(p_start);
    let delta_to_p_start = chapter_text[p_start..clamped].encode_utf16().count() as u64;
    let p_start_u16 = (base_u16 as u64).saturating_sub(delta_to_p_start);
    for (s_off, sent) in fresh::split_sentences(para) {
        let s_end = s_off + sent.len();
        if (rel >= s_off && rel <= s_end) || sent.contains(word) {
            let trimmed = sent.chars().take(240).collect::<String>();
            let s_u16 = p_start_u16 + para[..s_off].encode_utf16().count() as u64;
            return (trimmed, s_u16);
        }
    }
    let fallback = para.trim().chars().take(200).collect::<String>();
    (fallback, p_start_u16)
}

#[uniffi::export]
impl ReviewDesk {
    /// Known words from 夜读 cards (`known == true` decks), grouped by language
    /// code and status (`new`, `learning`, `young`, `mature`), for merging into
    /// Android's `VocabMatcher` without re-analyzing books.
    pub fn known_words_json(
        &self,
        mature_by_stability: bool,
        mature_days: f64,
        include_paused: bool,
    ) -> Result<String, ReaderError> {
        let entries = self
            .desk
            .known_words(mature_by_stability, mature_days, include_paused)
            .map_err(error)?;
        let mut by_lang: BTreeMap<&'static str, BTreeMap<&'static str, Vec<String>>> =
            BTreeMap::new();
        for e in entries {
            let Some(lang) = e.lang else {
                continue;
            };
            let bucket = match e.status {
                Status::New => "new",
                Status::Learning => "learning",
                Status::Young => "young",
                Status::Mature => "mature",
                _ => continue,
            };
            by_lang
                .entry(lang.tag())
                .or_default()
                .entry(bucket)
                .or_default()
                .push(e.word);
        }
        text(&by_lang)
    }

    /// Sets book word priorities for `Order::Book` from an open `ReaderBook` at
    /// `current_chapter`: `current_chapter + 1` comes first, then the rest of
    /// the book.
    pub fn set_book_order_from_reader(
        &self,
        book: Arc<ReaderBook>,
        book_id: String,
        lang: String,
        current_chapter: u32,
        matcher: Arc<VocabMatcher>,
    ) -> Result<(), ReaderError> {
        let Some(lang) = Lang::from_code(&lang) else {
            return Ok(());
        };
        let total = book.info().chapter_count;
        let next_ch = current_chapter.saturating_add(1);
        let mut next_chapter: HashMap<String, u32> = HashMap::new();
        let mut rest_of_book: HashMap<String, u32> = HashMap::new();
        let fold_zh = lang.is_zh() && matcher.matches_script_variants();
        // Build segmenters once for all chapters instead of once per chapter.
        let ja = lang.is_ja().then(crate::japanese::analyzer).flatten();
        let zh = lang
            .is_zh()
            .then(|| matcher.chinese_cutter_for_text(""))
            .flatten();

        if next_ch < total
            && let Ok(txt) = book.chapter_plain_text(next_ch)
        {
            for (word, _) in tokenize_with_analyzers(lang, &txt, zh.as_ref(), ja.as_deref()) {
                let key = hanstat_reading_core::knowledge::fold(word.trim(), fold_zh);
                if !key.is_empty() {
                    *next_chapter.entry(key).or_default() += 1;
                }
            }
        }
        // Scan up to 12 subsequent chapters for rest-of-book priorities without blocking.
        let end_ch = total.min(next_ch.saturating_add(13));
        for ch in next_ch.saturating_add(1)..end_ch {
            if let Ok(txt) = book.chapter_plain_text(ch) {
                for (word, _) in tokenize_with_analyzers(lang, &txt, zh.as_ref(), ja.as_deref()) {
                    let key = hanstat_reading_core::knowledge::fold(word.trim(), fold_zh);
                    if !key.is_empty() && !next_chapter.contains_key(&key) {
                        *rest_of_book.entry(key).or_default() += 1;
                    }
                }
            }
        }
        self.desk.set_book_order(
            lang,
            Some(BookOrder {
                book_id,
                next_chapter,
                rest_of_book,
            }),
        );
        Ok(())
    }

    /// Clears the `Order::Book` priority for `lang`.
    pub fn clear_book_order(&self, lang: String) {
        if let Some(l) = Lang::from_code(&lang) {
            self.desk.set_book_order(l, None);
        }
    }

    /// Registers already-read book metadata so Study can surface Fresh
    /// sentences (1 in 4 mature repeats + Leech "Show another sentence") from
    /// parts already read with ≥95% known words.
    pub fn set_fresh_sentence_books(&self, books_json: String, matcher: Arc<VocabMatcher>) {
        let books: Vec<ReadBookRef> = serde_json::from_str(&books_json).unwrap_or_default();
        if books.is_empty() {
            self.desk.set_sentence_finder(None);
            return;
        }
        let books = Arc::new(books);
        // Reuse recently opened EPUBs (cap 3) so study cards don't reopen ZIP/OPF on every lookup.
        let open_cache: Arc<std::sync::Mutex<Vec<(String, Arc<ReaderBook>)>>> =
            Arc::new(std::sync::Mutex::new(Vec::new()));
        self.desk.set_sentence_finder(Some(Arc::new(
            move |lang, word, current_sentence, limit| {
                let mut found = Vec::new();
                let knowledge = matcher.table(lang);
                let cur_trim = current_sentence.trim();
                let ja = lang.is_ja().then(crate::japanese::analyzer).flatten();
                let zh = lang
                    .is_zh()
                    .then(|| matcher.chinese_cutter_for_text(""))
                    .flatten();
                for b in books.iter() {
                    if found.len() >= limit {
                        break;
                    }
                    if Lang::from_code(&b.lang) != Some(lang) {
                        continue;
                    }
                    let reader = {
                        let mut cache = open_cache.lock().unwrap_or_else(|e| e.into_inner());
                        if let Some(pos) = cache.iter().position(|(p, _)| p == &b.path) {
                            let entry = cache.remove(pos);
                            let book_arc = entry.1.clone();
                            cache.push(entry);
                            book_arc
                        } else {
                            drop(cache);
                            let Ok(opened) = ReaderBook::open(
                                b.path.clone(),
                                crate::TextEncoding::Auto,
                                crate::TextLanguage::Auto,
                            ) else {
                                continue;
                            };
                            let mut cache = open_cache.lock().unwrap_or_else(|e| e.into_inner());
                            if cache.len() >= 3 {
                                cache.remove(0);
                            }
                            cache.push((b.path.clone(), opened.clone()));
                            opened
                        }
                    };
                    let mut chapters: Vec<(u32, Option<u32>)> =
                        b.read_chapters.iter().map(|&c| (c, None)).collect();
                    if let Some(cur_ch) = b.current_chapter
                        && b.current_offset > 0
                    {
                        chapters.push((cur_ch, Some(b.current_offset)));
                    }
                    for (ch, max_utf16) in chapters {
                        if found.len() >= limit {
                            break;
                        }
                        let Ok(full_text) = reader.chapter_plain_text(ch) else {
                            continue;
                        };
                        let slice: &str = if let Some(max_u16) = max_utf16 {
                            let mut u16_acc = 0u32;
                            let mut cut = full_text.len();
                            for (bi, ch_c) in full_text.char_indices() {
                                if u16_acc >= max_u16 {
                                    cut = bi;
                                    break;
                                }
                                u16_acc += ch_c.len_utf16() as u32;
                            }
                            &full_text[..cut]
                        } else {
                            &full_text
                        };
                        if !slice.contains(word) {
                            continue;
                        }
                        for (s_off, sent) in fresh::split_sentences(slice) {
                            if found.len() >= limit {
                                break;
                            }
                            if !sent.contains(word)
                                || sent == cur_trim
                                || sent.chars().count() < 5
                                || sent.chars().count() > 220
                            {
                                continue;
                            }
                            if found.iter().any(|f: &FreshSentence| f.sentence == sent) {
                                continue;
                            }
                            let toks =
                                tokenize_with_analyzers(lang, sent, zh.as_ref(), ja.as_deref());
                            let token_strs = toks.iter().map(|(w, _)| w.as_str());
                            if fresh::is_mostly_known(token_strs, word, knowledge) {
                                found.push(FreshSentence {
                                    sentence: sent.to_owned(),
                                    book_id: b.id.clone(),
                                    book_title: b.title.clone(),
                                    chapter: ch,
                                    offset: utf16_offset_at_byte(slice, s_off),
                                });
                            }
                        }
                    }
                }
                found
            },
        )));
    }

    /// Builds a [`PreparePlan`] JSON for `chapter` of `book`, excluding known
    /// words and names, attaching dictionary readings/meanings and existing
    /// 夜读 cards (to pull forward instead of duplicating).
    #[allow(clippy::too_many_arguments)]
    pub fn prepare_chapter_plan(
        &self,
        book: Arc<ReaderBook>,
        chapter: u32,
        matcher: Arc<VocabMatcher>,
        dict: Option<Arc<DictionaryEngine>>,
        book_id: String,
        book_title: String,
        chapter_title: String,
    ) -> Result<String, ReaderError> {
        let info = book.info();
        let lang = Lang::from_code(&info.lang).unwrap_or(Lang::Zh);
        let chapter_text = book.chapter_plain_text(chapter)?;
        let knowledge = matcher.table(lang);
        let names = matcher.names(lang);
        let fold_zh = lang.is_zh() && matcher.matches_script_variants();

        let tokens = tokenize_for_lang(&matcher, lang, &chapter_text);
        let mut total_tokens = 0u32;
        let mut known_tokens = 0u32;
        struct Acc {
            word: String,
            count: u32,
            first_pos: u32,
            first_u16: u32,
        }
        let mut unknown: HashMap<String, Acc> = HashMap::new();

        for (idx, (tok, u16_pos)) in tokens.into_iter().enumerate() {
            let trimmed = tok.trim();
            if trimmed.is_empty() || !trimmed.chars().any(|c| c.is_alphanumeric()) {
                continue;
            }
            if names.is_name(trimmed) {
                continue;
            }
            total_tokens += 1;
            if knowledge.word(trimmed).is_known() {
                known_tokens += 1;
                continue;
            }
            let key = hanstat_reading_core::knowledge::fold(trimmed, fold_zh);
            unknown
                .entry(key)
                .and_modify(|a| a.count += 1)
                .or_insert(Acc {
                    word: trimmed.to_owned(),
                    count: 1,
                    first_pos: idx as u32,
                    first_u16: u16_pos,
                });
        }

        let mut list: Vec<Acc> = unknown.into_values().collect();
        list.sort_by(|a, b| b.count.cmp(&a.count).then(a.first_pos.cmp(&b.first_pos)));
        // Cap to top 120 most useful unknown words so dictionary lookups stay instant.
        list.truncate(120);

        let word_strings: Vec<String> = list.iter().map(|a| a.word.clone()).collect();
        let existing_map = self
            .desk
            .match_existing_cards(lang, word_strings, fold_zh)
            .map_err(error)?;

        let target_u16s: Vec<u32> = list.iter().map(|a| a.first_u16).collect();
        let byte_by_u16 = resolve_utf16_bytes(&chapter_text, &target_u16s);
        let brief_glosses: Vec<(String, String)> = if let Some(d) = &dict {
            d.with_engine_mut(|engine| {
                list.iter()
                    .map(|acc| {
                        let found = engine.lookup_limit(&acc.word, 1, false);
                        if let Some(g) = found.groups.first() {
                            let reading = g.reading.clone();
                            let meaning = g
                                .parts
                                .first()
                                .and_then(|p| p.glossaries.first())
                                .and_then(|gl| gl.json.as_deref().ok())
                                .map(|json| {
                                    let mut plain = hanstat_dict::gloss::gloss_lines_with_plain(
                                        json.as_bytes(),
                                        None,
                                    )
                                    .1;
                                    if plain
                                        .first()
                                        .and_then(|t| hanstat_dict::gloss::bracket_forms(t))
                                        .is_some()
                                    {
                                        plain.remove(0);
                                    }
                                    plain.into_iter().take(2).collect::<Vec<_>>().join("; ")
                                })
                                .unwrap_or_default();
                            (reading, meaning)
                        } else {
                            (String::new(), String::new())
                        }
                    })
                    .collect()
            })
        } else {
            vec![(String::new(), String::new()); list.len()]
        };

        let mut words = Vec::with_capacity(list.len());
        for (acc, (reading, meaning)) in list.into_iter().zip(brief_glosses) {
            let first_byte = byte_by_u16.get(&acc.first_u16).copied().unwrap_or(0);
            let (sentence, offset) =
                find_sentence_around(&chapter_text, first_byte, acc.first_u16, &acc.word);
            let existing = existing_map.get(&acc.word).cloned();
            words.push(ChapterWord {
                word: acc.word,
                reading,
                meaning,
                count: acc.count,
                first_pos: acc.first_pos,
                sentence,
                offset,
                existing,
            });
        }

        let plan = PreparePlan {
            book_id,
            book_title,
            chapter,
            chapter_title,
            lang: Some(lang),
            total_tokens,
            known_tokens,
            words,
        };
        let default_selected: Vec<usize> = plan.default_selection().into_iter().collect();
        let base_pct = plan.base_coverage_pct();
        let decks = self.desk.read(make::deck_names).map_err(error)?;

        text(&json!({
            "plan": plan,
            "default_selected": default_selected,
            "base_pct": base_pct,
            "decks": decks,
        }))
    }

    /// Commits a Chapter preparation batch (pulls existing new cards forward +
    /// creates new cards) and returns [`hanstat_review::prepare::PreparedResult`]
    /// JSON.
    #[allow(clippy::too_many_arguments)]
    pub fn commit_prepare_chapter(
        &self,
        deck: Option<i64>,
        lang: String,
        book_id: String,
        book_title: String,
        chapter: u32,
        new_items_json: String,
        pull_forward: Vec<i64>,
    ) -> Result<String, ReaderError> {
        let lang = Lang::from_code(&lang).ok_or_else(|| error("Unknown language"))?;
        let new_items: Vec<PrepareNewItem> =
            serde_json::from_str(&new_items_json).map_err(error)?;
        let res = self
            .desk
            .prepare_chapter(
                deck,
                lang,
                book_id,
                book_title,
                chapter,
                new_items,
                pull_forward,
            )
            .map_err(error)?;
        text(&res)
    }

    /// Syncs 夜读 cards & reviews for `lang` into `progress.sqlite` as a
    /// normalized Progress review batch (with its own identity and `guid` for
    /// deduplication against Anki). Returns `true` if a new snapshot was written.
    #[allow(clippy::too_many_arguments)]
    pub fn sync_progress_batch(
        &self,
        progress_dir: String,
        lang: String,
        mature_by_stability: bool,
        mature_days: f64,
        include_paused: bool,
        fold_zh: bool,
        clock_json: String,
    ) -> Result<bool, ReaderError> {
        let lang_enum = Lang::from_code(&lang).ok_or_else(|| error("Unknown language"))?;
        self.desk.flush();
        let snap = self
            .desk
            .export_progress(
                lang_enum,
                mature_by_stability,
                mature_days,
                include_paused,
                fold_zh,
            )
            .map_err(error)?;
        let identity = digest(format!("yedu-review:{}", lang_enum.tag()));
        let path = Path::new(&progress_dir).join("progress.sqlite");
        let mut opened_store: Option<ProgressStore> = None;
        if snap.cards.is_empty() && snap.reviews.is_empty() {
            if !path.is_file() {
                return Ok(false);
            }
            let mut store = ProgressStore::open(&path).map_err(error)?;
            let sources = store
                .apply(json!({
                    "op": "reviews",
                    "action": "sources",
                    "lang": lang_enum.tag(),
                }))
                .ok()
                .and_then(|v| serde_json::to_string(&v).ok())
                .unwrap_or_default();
            if !sources.contains(&identity) {
                return Ok(false);
            }
            opened_store = Some(store);
        }
        let mut batch = Batch {
            version: 1,
            lang: lang_enum.tag().to_owned(),
            identity,
            fingerprint: String::new(),
            scanned: 0,
            threshold: snap.threshold,
            suspended: snap.suspended,
            cards: snap
                .cards
                .into_iter()
                .map(|c| ProgressCard {
                    id: c.id,
                    note: c.note,
                    deck: c.deck,
                    words: c.words,
                    status: c.status,
                    suspended: c.suspended,
                    filtered: c.filtered,
                    due: c.due,
                    guid: Some(c.guid),
                })
                .collect(),
            reviews: snap
                .reviews
                .into_iter()
                .map(|r| ProgressReview {
                    id: r.id,
                    card: r.card,
                    rating: r.rating,
                    interval: r.interval,
                    previous: r.previous,
                    kind: r.kind,
                    duration: r.duration,
                    day: r.day,
                    anki_day: None,
                })
                .collect(),
            limits: snap
                .limits
                .into_iter()
                .map(|l| ProgressLimit {
                    deck: l.deck,
                    new: l.new,
                    reviews: l.reviews,
                })
                .collect(),
            source_name: Some("夜读 Review".into()),
        };
        batch.fingerprint = digest(serde_json::to_vec(&batch).map_err(error)?);
        batch.scanned = snap.scanned;

        let raw = serde_json::to_string(&batch).map_err(error)?;
        let clock: serde_json::Value = serde_json::from_str(&clock_json).map_err(error)?;
        let mut store = match opened_store {
            Some(s) => s,
            None => {
                if let Some(parent) = path.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                ProgressStore::open(&path).map_err(error)?
            }
        };
        let preview = store
            .apply(json!({
                "op": "reviews",
                "action": "stage",
                "lang": lang_enum.tag(),
                "file": raw,
                "clock": clock,
            }))
            .map_err(error)?;
        let token = preview["token"].as_str().unwrap_or_default().to_owned();
        if token.is_empty() {
            return Ok(false);
        }
        let commit = store
            .apply(json!({
                "op": "reviews",
                "action": "commit",
                "lang": lang_enum.tag(),
                "token": token,
                "clock": clock,
            }))
            .map_err(error)?;
        Ok(commit["duplicate"] != true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::review_desk::ReviewZone;
    use tempfile::tempdir;

    #[test]
    fn known_words_and_progress_sync_through_bindings() {
        let dir = tempdir().unwrap();
        let desk = ReviewDesk::open(
            dir.path().to_string_lossy().into_owned(),
            vec![ReviewZone {
                from: i64::MIN,
                minutes: 0,
            }],
        )
        .unwrap();
        let new_items = serde_json::to_string(&vec![PrepareNewItem {
            word: "测试".into(),
            reading: "cè shì".into(),
            meaning: "test".into(),
            sentence: "这是一个测试句子。".into(),
            offset: 4,
        }])
        .unwrap();
        let res_json = desk
            .commit_prepare_chapter(
                None,
                "zh".into(),
                "b1".into(),
                "Test Book".into(),
                1,
                new_items,
                vec![],
            )
            .unwrap();
        let res: serde_json::Value = serde_json::from_str(&res_json).unwrap();
        assert_eq!(res["card_ids"].as_array().unwrap().len(), 1);

        let known_json = desk.known_words_json(true, 21.0, false).unwrap();
        let known: serde_json::Value = serde_json::from_str(&known_json).unwrap();
        assert_eq!(known["zh"]["new"][0], "测试");

        let clock = json!({"at": 1_750_000_000_000_i64, "offset": 0, "hour": 4}).to_string();
        let synced = desk
            .sync_progress_batch(
                dir.path().to_string_lossy().into_owned(),
                "zh".into(),
                true,
                21.0,
                false,
                true,
                clock.clone(),
            )
            .unwrap();
        assert!(synced);
        // Second sync with nothing changed returns false (duplicate fast path).
        let synced_again = desk
            .sync_progress_batch(
                dir.path().to_string_lossy().into_owned(),
                "zh".into(),
                true,
                21.0,
                false,
                true,
                clock,
            )
            .unwrap();
        assert!(!synced_again);
    }
}

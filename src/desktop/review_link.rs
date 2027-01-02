//! M9 Desktop links between Review, the Reader, Known words, and Progress:
//! - Live known-words refresh without re-analyzing books
//! - Progress batch sync with `guid` deduplication
//! - New cards by book (`Order::Book`)
//! - Fresh sentences from already-read chapters (≥95% known words)
//! - Back to the sentence (peek Reader + bottom return bar)
//! - Chapter preparation modal state & commit

use crate::app::{ActiveModal, PendingSearchJump, ReaderPeekReturn, Route, YeduApp};
use gpui::{Context, Window};
use hanstat::reading_stats as rs;
use hanstat_analysis::encounters;
use hanstat_analysis::reader_words::ChineseCutter;
use hanstat_analysis::segment::SegmenterKind;
use hanstat_progress::history::{
    digest,
    reviews::{Batch, Card as ProgressCard, Limit as ProgressLimit, Review as ProgressReview},
};
use hanstat_reading_core::knowledge::{Names, fold};
use hanstat_reading_core::lang::{Lang, PerLang};
use hanstat_reading_core::script::Variant;
use hanstat_review::fresh::{self, FreshSentence};
use hanstat_review::make::{self, DeckName};
use hanstat_review::prepare::{BookOrder, ChapterWord, PrepareNewItem, PreparePlan};
use hanstat_review::store::Source;
use hanstat_review::study::What;
use serde_json::json;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

/// Active "Back to the sentence" state while peeking at a card's source in the Reader.
#[derive(Clone, Debug)]
pub struct ReviewReturn {
    pub word: String,
    pub sentence: String,
    pub book_id: String,
    pub chapter: usize,
    pub from_study: bool,
    /// Book that was open in the Reader before peeking (if different).
    pub previous_book_id: Option<String>,
    /// Whether any book was open in the Reader before peeking.
    pub previous_had_book: bool,
    /// Previous peek stack snapshot to restore when returning.
    pub previous_peek: Option<ReaderPeekReturn>,
}

/// State of the Chapter preparation modal (`prepare.png` left).
#[derive(Clone, Debug, Default)]
pub struct PrepareState {
    pub book_id: String,
    pub book_title: String,
    pub chapters: Vec<(usize, String)>,
    pub chapter: usize,
    pub lang: Lang,
    pub plan: Option<PreparePlan>,
    pub loading: bool,
    pub error: Option<String>,
    pub selected: HashSet<usize>,
    /// `false` = usefulness (frequency desc), `true` = chapter order.
    pub by_chapter_order: bool,
    pub decks: Vec<DeckName>,
    pub deck: Option<i64>,
    pub deck_menu_open: bool,
    pub chapter_menu_open: bool,
    pub submitting: bool,
    pub seq: u64,
}

/// Short-lived per-task tokenizer hoisted outside chapter/sentence loops so
/// Chinese/Japanese/Korean analyzers are acquired at most once per batch and
/// dropped as soon as the task finishes (never pinned across idle periods).
struct DesktopTokenizer {
    lang: Lang,
    zh: Option<ChineseCutter>,
    ja: Option<Arc<hanstat::japanese::Analyzer>>,
    ko: Option<Arc<hanstat::korean::Analyzer>>,
}

impl DesktopTokenizer {
    fn new(lang: Lang, user_words: &[String]) -> Self {
        let zh = lang
            .is_zh()
            .then(|| {
                ChineseCutter::new(
                    SegmenterKind::Jieba,
                    user_words,
                    &[],
                    None,
                    &[],
                    Variant::Unknown,
                )
                .ok()
            })
            .flatten();
        let ja = lang
            .is_ja()
            .then(|| {
                hanstat::japanese::shared(user_words)
                    .ok()
                    .or_else(hanstat::japanese::shared_any)
            })
            .flatten();
        let ko = lang
            .is_ko()
            .then(|| {
                hanstat::korean::Analyzer::shared(user_words)
                    .ok()
                    .or_else(hanstat::korean::Analyzer::shared_any)
            })
            .flatten();
        Self { lang, zh, ja, ko }
    }

    fn words(&self, text: &str) -> Vec<(String, u32)> {
        encounters::words(text, self.lang, self.zh.as_ref(), self.ja.as_deref(), |t| {
            let an = self.ko.as_ref()?;
            an.analyze(t).ok()
        })
        .unwrap_or_default()
    }
}

fn byte_index_at_utf16(s: &str, utf16_target: u32) -> usize {
    let mut acc = 0u32;
    for (bi, ch) in s.char_indices() {
        if acc >= utf16_target {
            return bi;
        }
        acc += ch.len_utf16() as u32;
    }
    s.len()
}

fn utf16_offset_at_byte(s: &str, byte_idx: usize) -> u64 {
    let mut end = byte_idx.min(s.len());
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    s[..end].encode_utf16().count() as u64
}

fn find_sentence_in_text(chapter_text: &str, byte_pos: usize, word: &str) -> (String, u64) {
    let clamped = byte_pos.min(chapter_text.len());
    let p_start = chapter_text[..clamped].rfind('\n').map_or(0, |i| i + 1);
    let p_end = chapter_text[clamped..]
        .find('\n')
        .map_or(chapter_text.len(), |i| clamped + i);
    let para = &chapter_text[p_start..p_end];
    let rel = clamped.saturating_sub(p_start);
    for (s_off, sent) in fresh::split_sentences(para) {
        let s_end = s_off + sent.len();
        if sent.contains(word) && (rel >= s_off && rel <= s_end) {
            return (
                sent.chars().take(240).collect(),
                utf16_offset_at_byte(chapter_text, p_start + s_off),
            );
        }
    }
    for (s_off, sent) in fresh::split_sentences(para) {
        if sent.contains(word) {
            return (
                sent.chars().take(240).collect(),
                utf16_offset_at_byte(chapter_text, p_start + s_off),
            );
        }
    }
    (
        para.trim().chars().take(200).collect(),
        utf16_offset_at_byte(chapter_text, p_start),
    )
}

/// Records a newly added 夜读 card into Vocabulary > History (matching Anki adds).
pub fn record_yedu_card_history(lang: Lang, word: &str, book_id: &str, note_id: i64, dict: &str) {
    if word.trim().is_empty() {
        return;
    }
    let mut extra = json!({ "note": note_id });
    if !dict.is_empty() {
        extra["dict"] = json!(dict);
    }
    hanstat::progress_history::event("card", lang.tag(), word.trim(), book_id, "", extra);
}

/// Snapshot of already-read book info passed into the background `SentenceFinder`.
#[derive(Clone)]
struct ReadBookInfo {
    id: String,
    title: String,
    path: PathBuf,
    lang: Lang,
    /// Chapters already read (`0..read_until_chapter`), or all if `marked_read`.
    marked_read: bool,
    current_chapter: usize,
    current_offset: usize,
}

impl YeduApp {
    /// Rebuilds `reader_knowledge` from base + latest 夜读 known words,
    /// repaints highlights without re-analyzing books, and refreshes Library
    /// coverage when known-word counts change.
    pub fn refresh_review_knowledge(&mut self, cx: &mut Context<Self>) {
        if !self.store.settings.review {
            return;
        }
        let Some(desk) = self.review.desk.clone() else {
            return;
        };
        let known_snapshot = self.store.known.clone();
        let active_langs: Vec<Lang> = Lang::ALL
            .into_iter()
            .filter(|&l| self.reader_knowledge[l].is_some())
            .collect();
        cx.spawn(async move |this, cx| {
            let rebuilt: Vec<(Lang, Arc<hanstat::anki::Knowledge>)> = cx
                .background_executor()
                .spawn(async move {
                    // Flush any queued writes (e.g. `writing_counts_as_known`,
                    // deck options, edits, undo) before reading known words.
                    desk.flush();
                    active_langs
                        .into_iter()
                        .map(|lang| {
                            let (k, _) =
                                crate::stats_engine::load_combined_knowledge(&known_snapshot, lang);
                            (lang, k)
                        })
                        .collect()
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                if !app.store.settings.review {
                    return;
                }
                let mut counts_changed = false;
                for (lang, updated) in rebuilt {
                    let prev_n = app.reader_knowledge[lang]
                        .as_ref()
                        .map_or(0, |k| k.words.values().filter(|s| s.is_known()).count());
                    let next_n = updated.words.values().filter(|s| s.is_known()).count();
                    if prev_n != next_n {
                        counts_changed = true;
                    }
                    app.reader_knowledge[lang] = Some(updated);
                }
                crate::reader_state::invalidate_word_mark_cache();
                app.install_review_sentence_finder();
                if counts_changed {
                    app.trigger_library_recompute(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Exports 夜读 cards and reviews into `progress.sqlite` (for each language
    /// with cards), deduplicated against Anki via `Card::guid`.
    pub fn sync_review_progress(&mut self, cx: &mut Context<Self>) {
        if !self.store.settings.review {
            return;
        }
        let Some(desk) = self.review.desk.clone() else {
            return;
        };
        let (anki_settings, _) = hanstat::anki::Settings::load();
        let mature_by_stability = anki_settings.mature_by_stability;
        let mature_days = f64::from(anki_settings.mature_stability_days);
        let include_paused = anki_settings.include_suspended;
        let fold_zh = anki_settings.match_across_scripts;
        cx.spawn(async move |_, cx| {
            cx.background_executor()
                .spawn(async move {
                    desk.flush();
                    let clock = hanstat::progress_history::stamp();
                    for lang in Lang::ALL {
                        let Ok(snap) = desk.export_progress(
                            lang,
                            mature_by_stability,
                            mature_days,
                            include_paused,
                            fold_zh,
                        ) else {
                            continue;
                        };
                        let identity = digest(format!("yedu-review:{}", lang.tag()));
                        // Commit empty batch too if cards reached 0 so any stale
                        // `yedu-review:<lang>` source is cleared cleanly.
                        if snap.cards.is_empty() && snap.reviews.is_empty() {
                            let existing = hanstat::progress_history::request(serde_json::json!({
                                "op": "reviews",
                                "action": "sources",
                                "lang": lang.tag(),
                            }));
                            let has_prev = existing
                                .ok()
                                .and_then(|v| serde_json::to_string(&v).ok())
                                .is_some_and(|s| s.contains(&identity));
                            if !has_prev {
                                continue;
                            }
                        }
                        let mut batch = Batch {
                            version: 1,
                            lang: lang.tag().to_owned(),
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
                        let Ok(bytes) = serde_json::to_vec(&batch) else {
                            continue;
                        };
                        batch.fingerprint = digest(bytes);
                        batch.scanned = snap.scanned;
                        let Ok(raw) = serde_json::to_string(&batch) else {
                            continue;
                        };
                        if let Ok(preview) = hanstat::progress_history::request(json!({
                            "op": "reviews",
                            "action": "stage",
                            "lang": lang.tag(),
                            "file": raw,
                            "clock": clock,
                        })) && let Some(token) = preview["token"].as_str()
                            && hanstat::progress_history::request(json!({
                                "op": "reviews",
                                "action": "commit",
                                "lang": lang.tag(),
                                "token": token,
                                "clock": clock,
                            }))
                            .is_ok()
                        {
                            hanstat::progress_history::GOAL_VERSION
                                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        }
                    }
                })
                .await;
        })
        .detach();
    }

    /// Updates `Desk`'s `Order::Book` priorities from the currently open book
    /// (next chapter first, then rest of book).
    pub fn update_review_book_order(&mut self, cx: &mut Context<Self>) {
        if !self.store.settings.review {
            return;
        }
        let Some(desk) = self.review.desk.clone() else {
            return;
        };
        let Some(open) = self.store.open_book.clone() else {
            return;
        };
        let lang = open.lang;
        let book_id = open.id.clone();
        let cur = open.current_chapter;
        let next_idx = cur + 1;
        let next_text: Option<String> =
            open.chapters.get(next_idx).map(|c| c.paragraphs.join("\n"));
        let rest_texts: Vec<String> = open
            .chapters
            .iter()
            .skip(next_idx + 1)
            .take(12)
            .map(|c| c.paragraphs.join("\n"))
            .collect();
        let fold_zh = lang.is_zh() && self.reader_knowledge[lang].as_ref().is_none_or(|k| k.fold);
        let user_words = crate::stats_engine::user_words_for(lang, &self.store.known);

        cx.spawn(async move |_, cx| {
            cx.background_executor()
                .spawn(async move {
                    let mut next_chapter: HashMap<String, u32> = HashMap::new();
                    let mut rest_of_book: HashMap<String, u32> = HashMap::new();
                    let tokenizer = (next_text.is_some() || !rest_texts.is_empty())
                        .then(|| DesktopTokenizer::new(lang, &user_words));
                    if let Some(txt) = next_text
                        && let Some(tok) = &tokenizer
                    {
                        for (w, _) in tok.words(&txt) {
                            let key = fold(w.trim(), fold_zh);
                            if !key.is_empty() {
                                *next_chapter.entry(key).or_default() += 1;
                            }
                        }
                    }
                    if let Some(tok) = &tokenizer {
                        for txt in rest_texts {
                            for (w, _) in tok.words(&txt) {
                                let key = fold(w.trim(), fold_zh);
                                if !key.is_empty() && !next_chapter.contains_key(&key) {
                                    *rest_of_book.entry(key).or_default() += 1;
                                }
                            }
                        }
                    }
                    desk.set_book_order(
                        lang,
                        Some(BookOrder {
                            book_id,
                            next_chapter,
                            rest_of_book,
                        }),
                    );
                })
                .await;
        })
        .detach();
    }

    /// Registers a `SentenceFinder` on `Desk` that searches parts of the user's
    /// books already read for ≥95% known sentences containing a card's word.
    pub fn install_review_sentence_finder(&mut self) {
        let Some(desk) = self.review.desk.clone() else {
            return;
        };
        let open_id = self.store.open_book.as_ref().map(|b| b.id.clone());
        let open_ch = self
            .store
            .open_book
            .as_ref()
            .map(|b| b.current_chapter)
            .unwrap_or(0);
        let mut books: Vec<ReadBookInfo> = Vec::new();
        for row in &self.store.books {
            if !row.path.is_file() {
                continue;
            }
            let is_open = open_id.as_deref() == Some(row.id.as_str());
            let pos = rs::left_at(&row.id);
            let cur_ch = if is_open {
                open_ch
            } else {
                pos.as_ref().map(|p| p.spine as usize).unwrap_or(0)
            };
            let cur_off = pos.as_ref().map(|p| p.offset as usize).unwrap_or(0);
            let cur_src = pos.as_ref().and_then(|p| p.source).unwrap_or(0);
            if !row.marked_read
                && !row.is_completed()
                && cur_ch == 0
                && cur_off == 0
                && cur_src == 0
            {
                continue;
            }
            books.push(ReadBookInfo {
                id: row.id.clone(),
                title: row.title.clone(),
                path: row.path.clone(),
                lang: row.lang,
                marked_read: row.marked_read || row.is_completed(),
                current_chapter: cur_ch,
                current_offset: cur_off,
            });
        }
        if books.is_empty() {
            desk.set_sentence_finder(None);
            return;
        }
        let knowledge_by_lang = self.reader_knowledge.clone();
        let mut user_words_by_lang: PerLang<Vec<String>> = PerLang::default();
        for l in Lang::ALL {
            user_words_by_lang[l] = crate::stats_engine::user_words_for(l, &self.store.known);
        }
        // Cache extracted chapter texts per (book_id, chapter) so fresh-sentence
        // searches don't re-parse full EPUBs from disk on every mature card.
        let chapter_cache: Arc<std::sync::Mutex<HashMap<String, Vec<String>>>> =
            Arc::new(std::sync::Mutex::new(HashMap::new()));
        desk.set_sentence_finder(Some(Arc::new(
            move |lang, word, current_sentence, limit| {
                let Some(k) = knowledge_by_lang[lang].as_ref() else {
                    return vec![];
                };
                let cur_trim = current_sentence.trim();
                let mut found = Vec::new();
                // Lazily initialized once per search and dropped on return so no
                // analyzer Arc stays pinned in the long-lived SentenceFinder.
                let mut tokenizer: Option<DesktopTokenizer> = None;
                for b in &books {
                    if found.len() >= limit {
                        break;
                    }
                    if b.lang != lang {
                        continue;
                    }
                    let chapters: Vec<String> = {
                        let cached = chapter_cache
                            .lock()
                            .ok()
                            .and_then(|m| m.get(&b.id).cloned());
                        if let Some(c) = cached {
                            c
                        } else {
                            let Ok((mut loaded, _)) = crate::store::load_open_book_blocking(
                                &b.path,
                                Some(&b.id),
                                Some(&b.title),
                                false,
                            ) else {
                                continue;
                            };
                            let max_ch = if b.marked_read {
                                loaded.chapters.len()
                            } else {
                                (b.current_chapter + 1).min(loaded.chapters.len())
                            };
                            let mut extracted = Vec::with_capacity(max_ch);
                            for ch_idx in 0..max_ch {
                                loaded.ensure_chapter_loaded(ch_idx);
                                extracted.push(loaded.chapters[ch_idx].paragraphs.join("\n"));
                            }
                            if let Ok(mut m) = chapter_cache.lock() {
                                // Keep cache bounded (at most 16 books in memory).
                                if m.len() >= 16 {
                                    m.clear();
                                }
                                m.insert(b.id.clone(), extracted.clone());
                            }
                            extracted
                        }
                    };
                    for (ch_idx, ch_text) in chapters.iter().enumerate() {
                        if found.len() >= limit {
                            break;
                        }
                        let slice: &str = if !b.marked_read && ch_idx == b.current_chapter {
                            let cut = byte_index_at_utf16(ch_text, b.current_offset as u32);
                            &ch_text[..cut]
                        } else {
                            ch_text.as_str()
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
                            let tok = tokenizer.get_or_insert_with(|| {
                                DesktopTokenizer::new(lang, &user_words_by_lang[lang])
                            });
                            let toks = tok.words(sent);
                            let tok_strs = toks.iter().map(|(w, _)| w.as_str());
                            if fresh::is_mostly_known(tok_strs, word, &k.table) {
                                found.push(FreshSentence {
                                    sentence: sent.to_owned(),
                                    book_id: b.id.clone(),
                                    book_title: b.title.clone(),
                                    chapter: ch_idx as u32,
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

    // ------------------------------------------------- Back to the sentence

    /// Opens a card's source sentence in the Reader without changing reading
    /// position or reading time, and shows the bottom "Back to review" bar.
    pub fn open_card_source_peek(
        &mut self,
        source: Source,
        word: String,
        from_study: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.store.books.iter().any(|b| b.id == source.book) {
            self.push_toast("This book is not in your Library", cx);
            return;
        }
        if let Some(s) = self.review.study.as_mut() {
            s.hush();
            s.menu = false;
        }
        let previous_had_book = self.store.open_book.is_some();
        let prev_book_id = self
            .store
            .open_book
            .as_ref()
            .filter(|b| b.id != source.book)
            .map(|b| b.id.clone());
        let prev_peek = self.reader_peek_return;

        // Preserve reading position of the current book if it's the same book.
        if prev_book_id.is_none()
            && let Some(snap) = self.current_reader_peek_snapshot()
        {
            self.push_reader_back_stack(snap);
        }

        let target_chapter = source.chapter as usize;
        let target_offset = source.offset as u32;
        let sentence = source.sentence.clone();

        // Set `return_to` BEFORE navigating so `navigate` keeps the active study round alive!
        self.review.return_to = Some(ReviewReturn {
            word,
            sentence: sentence.clone(),
            book_id: source.book.clone(),
            chapter: target_chapter,
            from_study,
            previous_book_id: prev_book_id.clone(),
            previous_had_book,
            previous_peek: prev_peek,
        });

        // Open the book without leaving the active study round.
        if prev_book_id.is_some() || self.store.open_book.is_none() {
            // Load the book into `store.open_book` directly so we don't clobber
            // its saved position; `reader_peek_return` ensures `save_reading_position`
            // and reading time recording stay paused.
            self.open_saved_entry(
                source.book.clone(),
                target_chapter,
                target_offset,
                window,
                cx,
            );
            // Set a peek snapshot so reading timer & position saves remain paused.
            if self.reader_peek_return.is_none() {
                self.reader_peek_return = Some(ReaderPeekReturn {
                    chapter: target_chapter,
                    page: 0,
                    // Before the book is read, this is as near as it gets: it
                    // differs only behind rare characters.
                    source: Some(target_offset),
                });
            }
        } else {
            // Same book already open: jump in peek mode.
            if let Some(open) = self.store.open_book.as_mut() {
                let clamped = target_chapter.min(open.chapters.len().saturating_sub(1));
                open.ensure_chapter_loaded(clamped);
                open.current_chapter = clamped;
                // Find exact sentence inside chapter if text moved slightly.
                let mut jump_u16 = target_offset;
                if !sentence.trim().is_empty()
                    && let Some(ch) = open.chapters.get(clamped)
                {
                    let needle = sentence.trim();
                    let short_needle: String = needle.chars().take(24).collect();
                    for (pi, para) in ch.paragraphs.iter().enumerate() {
                        if let Some(bi) = para.find(needle).or_else(|| {
                            (!short_needle.is_empty())
                                .then(|| para.find(&short_needle))
                                .flatten()
                        }) {
                            jump_u16 = ch.utf16_for_para_byte(pi, bi);
                            break;
                        }
                    }
                }
                if let Some(ch) = open.chapters.get(clamped) {
                    let place = ch.source_for_utf16(jump_u16);
                    let (para_idx, byte_offset) = ch.para_and_byte_for_utf16(jump_u16);
                    self.reader_pending_search_jump = Some(PendingSearchJump {
                        chapter: clamped,
                        para_idx,
                        byte_offset,
                    });
                    open.pending_place = Some(place);
                }
                self.reader_pages_cache_key = None;
                self.reader_scroll_list = None;
            }
            self.navigate(Route::Reader, cx);
        }
        cx.notify();
    }

    /// Leaves the peeked sentence and returns directly to the active Review
    /// study round (or Cards tab) without altering the book's reading position.
    pub fn return_to_review(&mut self, cx: &mut Context<Self>) {
        let Some(ret) = self.review.return_to.take() else {
            return;
        };
        let _ = ret.from_study;
        if !ret.previous_had_book {
            self.store.open_book = None;
            self.reader_peek_return = None;
            self.reader_pages_cache_key = None;
            self.reader_scroll_list = None;
        } else if let Some(prev_id) = ret.previous_book_id {
            // Re-open the book that had been open before peeking (without switching to Reader).
            if let Some(row) = self.store.books.iter().find(|b| b.id == prev_id).cloned()
                && row.path.is_file()
                && let Ok((ob, _)) = crate::store::load_open_book_blocking(
                    &row.path,
                    Some(&row.id),
                    Some(&row.title),
                    false,
                )
            {
                self.store.open_book = Some(ob);
                self.reader_pages_cache_key = None;
                self.reader_scroll_list = None;
            }
            self.reader_peek_return = ret.previous_peek;
        } else {
            // Restore the original reading position in the same book.
            self.return_from_reader_peek(cx);
        }
        self.navigate(Route::Review, cx);
        cx.notify();
    }

    // --------------------------------------------------- Chapter preparation

    /// Opens Chapter preparation for the current book or hero book (used by
    /// Today First Visit's "Start from a book").
    pub fn open_chapter_prepare_from_hero(&mut self, cx: &mut Context<Self>) {
        if let Some(open) = self.store.open_book.clone() {
            let next_ch = (open.current_chapter + 1).min(open.chapters.len().saturating_sub(1));
            self.open_chapter_prepare(open.id, next_ch, cx);
            return;
        }
        if let Some(hero) = self.store.hero_book().cloned() {
            let ch = rs::left_at(&hero.id).map(|p| p.spine as usize).unwrap_or(0);
            self.open_chapter_prepare(hero.id, ch, cx);
            return;
        }
        self.push_toast("Add a book to your Library first", cx);
    }

    /// Opens the Chapter preparation modal (`prepare.png` left) for `book_id` at `chapter`.
    pub fn open_chapter_prepare(
        &mut self,
        book_id: String,
        chapter: usize,
        cx: &mut Context<Self>,
    ) {
        if !self.store.settings.review {
            return;
        }
        self.open_review(cx);
        let Some(row) = self.store.books.iter().find(|b| b.id == book_id).cloned() else {
            self.push_toast("This book is not in your Library", cx);
            return;
        };
        let chapters: Vec<(usize, String)> =
            if let Some(open) = self.store.open_book.as_ref().filter(|b| b.id == book_id) {
                open.chapters
                    .iter()
                    .enumerate()
                    .map(|(i, c)| {
                        let lbl = if c.label.trim().is_empty() {
                            format!("Chapter {}", i + 1)
                        } else {
                            c.label.clone()
                        };
                        (i, lbl)
                    })
                    .collect()
            } else {
                vec![(chapter, format!("Chapter {}", chapter + 1))]
            };

        let next_seq = self
            .review
            .prepare
            .as_ref()
            .map_or(1, |p| p.seq.wrapping_add(1));
        self.review.prepare = Some(PrepareState {
            book_id: row.id.clone(),
            book_title: row.title.clone(),
            chapters,
            chapter,
            lang: row.lang,
            plan: None,
            loading: true,
            error: None,
            selected: HashSet::new(),
            by_chapter_order: false,
            decks: vec![],
            deck: None,
            deck_menu_open: false,
            chapter_menu_open: false,
            submitting: false,
            seq: next_seq,
        });
        self.push_modal(ActiveModal::ReviewPrepare);
        self.load_chapter_prepare_plan(cx);
        cx.notify();
    }

    pub fn load_chapter_prepare_plan(&mut self, cx: &mut Context<Self>) {
        let Some(state) = self.review.prepare.as_mut() else {
            return;
        };
        state.loading = true;
        state.error = None;
        state.seq = state.seq.wrapping_add(1);
        let seq = state.seq;
        let book_id = state.book_id.clone();
        let book_title = state.book_title.clone();
        let chapter = state.chapter;
        let lang = state.lang;

        let Some(desk) = self.review.desk.clone() else {
            state.loading = false;
            state.error = Some("Cards are still opening…".into());
            cx.notify();
            return;
        };
        let open_ch_text = self
            .store
            .open_book
            .as_ref()
            .filter(|b| b.id == book_id)
            .and_then(|b| b.chapters.get(chapter))
            .map(|c| {
                let lbl = if c.label.trim().is_empty() {
                    format!("Chapter {}", chapter + 1)
                } else {
                    c.label.clone()
                };
                (lbl, c.paragraphs.join("\n"))
            });
        let book_path = self
            .store
            .books
            .iter()
            .find(|b| b.id == book_id)
            .map(|b| b.path.clone());
        let knowledge = self.reader_knowledge[lang]
            .clone()
            .unwrap_or_else(|| Arc::new(hanstat::anki::Knowledge::empty(lang.is_zh())));
        let fold_zh = lang.is_zh() && knowledge.fold;
        let user_words = crate::stats_engine::user_words_for(lang, &self.store.known);
        let dict_words = self.dict_engine.words();

        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    let (chapters_list, ch_title, ch_text) = if let Some((lbl, txt)) = open_ch_text
                    {
                        (None, lbl, txt)
                    } else {
                        let path = book_path.ok_or_else(|| "Book file not found.".to_owned())?;
                        let (mut loaded, _) = crate::store::load_open_book_blocking(
                            &path,
                            Some(&book_id),
                            Some(&book_title),
                            false,
                        )?;
                        let list: Vec<(usize, String)> = loaded
                            .chapters
                            .iter()
                            .enumerate()
                            .map(|(i, c)| {
                                let lbl = if c.label.trim().is_empty() {
                                    format!("Chapter {}", i + 1)
                                } else {
                                    c.label.clone()
                                };
                                (i, lbl)
                            })
                            .collect();
                        let clamped = chapter.min(loaded.chapters.len().saturating_sub(1));
                        loaded.ensure_chapter_loaded(clamped);
                        let lbl = list
                            .get(clamped)
                            .map(|(_, s)| s.clone())
                            .unwrap_or_else(|| format!("Chapter {}", clamped + 1));
                        let txt = loaded
                            .chapters
                            .get(clamped)
                            .map(|c| c.paragraphs.join("\n"))
                            .unwrap_or_default();
                        (Some(list), lbl, txt)
                    };

                    let names = Names::new(user_words.iter(), fold_zh);
                    let tokens = DesktopTokenizer::new(lang, &user_words).words(&ch_text);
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
                        let key = fold(trimmed, fold_zh);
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
                    list.truncate(120);

                    let word_strings: Vec<String> = list.iter().map(|a| a.word.clone()).collect();
                    let existing_map = desk
                        .match_existing_cards(lang, word_strings, fold_zh)
                        .unwrap_or_default();

                    let mut words = Vec::with_capacity(list.len());
                    for acc in list {
                        let first_byte = byte_index_at_utf16(&ch_text, acc.first_u16);
                        let (sentence, offset) =
                            find_sentence_in_text(&ch_text, first_byte, &acc.word);
                        let (mut reading, mut meaning) = (String::new(), String::new());
                        if let Some(group) = dict_words
                            .lookup(&acc.word, Some(lang))
                            .into_iter()
                            .find(|g| !g.entries.is_empty())
                        {
                            reading = group.raw_reading;
                            if let Some(entry) = group.entries.into_iter().next() {
                                meaning = entry
                                    .definitions
                                    .into_iter()
                                    .take(2)
                                    .collect::<Vec<_>>()
                                    .join("; ");
                            }
                        }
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
                        chapter: chapter as u32,
                        chapter_title: ch_title,
                        lang: Some(lang),
                        total_tokens,
                        known_tokens,
                        words,
                    };
                    let decks = desk.read(make::deck_names).unwrap_or_default();
                    Ok::<_, String>((chapters_list, plan, decks))
                })
                .await;

            let _ = this.update(cx, |app, cx| {
                let Some(st) = app.review.prepare.as_mut() else {
                    return;
                };
                if st.seq != seq {
                    return;
                }
                st.loading = false;
                match res {
                    Ok((chapters_list, plan, decks)) => {
                        if let Some(list) = chapters_list {
                            st.chapters = list;
                        }
                        st.selected = plan.default_selection();
                        if st.deck.is_none() {
                            let chosen = app
                                .review
                                .summary
                                .as_ref()
                                .and_then(|s| s.rules.plus_deck(lang))
                                .filter(|id| decks.iter().any(|d| d.id == *id));
                            st.deck = chosen;
                        }
                        st.decks = decks;
                        st.plan = Some(plan);
                    }
                    Err(e) => st.error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn commit_chapter_prepare(&mut self, cx: &mut Context<Self>) {
        let Some(st) = self.review.prepare.as_mut() else {
            return;
        };
        if st.submitting {
            return;
        }
        let Some(plan) = st.plan.clone() else {
            return;
        };
        if st.selected.is_empty() {
            return;
        }
        let Some(desk) = self.review.desk.clone() else {
            return;
        };
        st.submitting = true;
        let deck = st.deck;
        let lang = st.lang;
        let book_id = plan.book_id.clone();
        let book_title = plan.book_title.clone();
        let chapter = plan.chapter;
        let mut new_items = Vec::new();
        let mut pull_forward = Vec::new();
        let mut indices: Vec<usize> = st.selected.iter().copied().collect();
        indices.sort_unstable();
        for idx in indices {
            if let Some(w) = plan.words.get(idx) {
                if let Some(ex) = &w.existing {
                    pull_forward.push(ex.card_id);
                } else {
                    new_items.push(PrepareNewItem {
                        word: w.word.clone(),
                        reading: w.reading.clone(),
                        meaning: w.meaning.clone(),
                        sentence: w.sentence.clone(),
                        offset: w.offset,
                    });
                }
            }
        }
        cx.notify();

        let book_for_hist = book_id.clone();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    desk.prepare_chapter(
                        deck,
                        lang,
                        book_id,
                        book_title,
                        chapter,
                        new_items,
                        pull_forward,
                    )
                })
                .await;
            let _ = this.update(cx, |app, cx| match res {
                Ok(done) => {
                    for (word, note_id) in &done.added_notes {
                        record_yedu_card_history(lang, word, &book_for_hist, *note_id, "");
                    }
                    app.review.prepare = None;
                    if app.active_modal == Some(ActiveModal::ReviewPrepare) {
                        app.close_active_modal(None, cx);
                    }
                    app.card_words_changed(cx);
                    app.refresh_review(cx);
                    app.refresh_review_knowledge(cx);
                    app.sync_review_progress(cx);
                    if !done.card_ids.is_empty() {
                        app.navigate(Route::Review, cx);
                        app.study(What::Cards(done.card_ids), cx);
                    }
                    cx.notify();
                }
                Err(e) => {
                    if let Some(st) = app.review.prepare.as_mut() {
                        st.submitting = false;
                        st.error = Some(e.to_string());
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Leech sheet "Show another sentence".
    pub fn show_another_leech_sentence(&mut self, cx: &mut Context<Self>) {
        if let Some(s) = self.review.study.as_mut()
            && s.show_another_sentence()
        {
            s.sync_view(cx);
            self.push_toast("Will show another sentence when this card comes back", cx);
            cx.notify();
        }
    }
}

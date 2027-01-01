//! The dictionary popup and what is known of a word.

use super::*;

/// Pending hover-scan timer state for nested (child) dictionary popups.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ChildPopupScan {
    seq: u64,
    level: Option<usize>,
}

impl ChildPopupScan {
    pub fn arm(&mut self, level: usize) -> u64 {
        self.seq = self.seq.wrapping_add(1);
        self.level = Some(level);
        self.seq
    }

    pub fn cancel(&mut self) {
        self.seq = self.seq.wrapping_add(1);
        self.level = None;
    }

    pub fn cancel_level(&mut self, level: usize) {
        if self.level == Some(level) {
            self.cancel();
        }
    }

    pub fn cancel_above(&mut self, level: usize) {
        if self.level.is_some_and(|lv| lv > level) {
            self.cancel();
        }
    }

    pub fn matches(&self, seq: u64) -> bool {
        self.seq == seq
    }
}

/// Delay before hover-scanning when Lookup key is `No key`, or `None` for immediate lookup.
pub fn hover_scan_delay_ms(
    lookup_key: crate::dict_popup::LookupModifier,
    scan_delay_ms: u32,
) -> Option<u64> {
    (lookup_key == crate::dict_popup::LookupModifier::None && scan_delay_ms > 0)
        .then(|| u64::from(scan_delay_ms))
}

impl YeduApp {
    /// The comic on the screen, else the open book.
    pub fn popup_source(&self) -> Option<PopupSource> {
        if let Some(c) = self.comic_shown() {
            return Some(PopupSource {
                id: c.comic.id.clone(),
                title: c.comic.title.clone(),
                lang: c.lang,
            });
        }
        if let Some(p) = self.web_shown() {
            return Some(PopupSource {
                id: format!(
                    "web:{}",
                    hanstat_comics::web::site(&p.url).unwrap_or_default()
                ),
                title: match p.chapter() {
                    Some(chapter) => chapter.reader.source_name(),
                    None => p.title.clone(),
                },
                lang: p.lang,
            });
        }
        if let Some(source) = self.bili_source() {
            return Some(source);
        }
        if let Some(source) = self.card_source() {
            return Some(source);
        }
        self.store.open_book.as_ref().map(|b| PopupSource {
            id: b.id.clone(),
            title: b.title.clone(),
            lang: b.lang,
        })
    }

    /// The paragraph a looked-up word is in: a chapter's own text, or a
    /// bubble on a page.
    pub fn popup_source_text(&self, chapter_idx: usize, para_idx: usize) -> Option<String> {
        if self.comic_shown().is_some() {
            return self.comic_text(chapter_idx, para_idx);
        }
        if self.web_shown().is_some() {
            return self.web_text(chapter_idx, para_idx);
        }
        if self.bili_text_shown() {
            return self.bili_text(para_idx);
        }
        if self.card_text_shown() {
            return self.card_text(para_idx);
        }
        let chapter = self.text_chapter(chapter_idx)?;
        chapter.original_paragraph(para_idx).cloned()
    }

    /// The language of popup lookups: the comic's or open book's, else `fallback`.
    pub fn popup_lang(&self, fallback: Lang) -> Lang {
        if let Some(c) = self.comic_shown() {
            return c.lang;
        }
        if let Some(p) = self.web_shown() {
            return p.lang;
        }
        if self.bili_text_shown() {
            return Lang::Zh;
        }
        if let Some(source) = self.card_source() {
            return source.lang;
        }
        self.store.open_book.as_ref().map_or(fallback, |b| b.lang)
    }

    /// Follows the pointer with the popup's edge. `false` when none is dragged.
    pub fn drag_popup_size(
        &mut self,
        ev: &MouseMoveEvent,
        viewport: gpui::Size<gpui::Pixels>,
        top_clear: f32,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(drag) = self.popup_resize_drag else {
            return false;
        };
        let (Some(MouseButton::Left), Some(word)) = (
            ev.pressed_button,
            self.active_lookup
                .as_ref()
                .map(|l| (l.chapter_idx, l.para_idx, l.byte_start)),
        ) else {
            return self.end_popup_drag(cx);
        };
        let by = ev.position - drag.start_mouse;
        let (place, size) = crate::views::reader::drag_popup(&drag, by, viewport, top_clear);
        self.dict_engine.config.popup_size = Some(size);
        self.popup_placed = Some(PlacedPopup {
            word,
            viewport,
            place,
        });
        self.notify_dict_popup(cx);
        true
    }

    /// Keeps the new size. `false` when nothing was dragged.
    pub fn end_popup_drag(&mut self, cx: &mut Context<Self>) -> bool {
        if self.popup_resize_drag.take().is_none() {
            return false;
        }
        self.dict_engine.save_config();
        self.notify_dict_popup(cx);
        true
    }

    /// The words known in `lang`, for the popup and the reader's highlights
    /// alike: kept up to date as words are marked. The open analysis only
    /// stands in for it, and only for its own language.
    pub fn knowledge_of(&self, lang: Lang) -> Option<&Arc<hanstat::anki::Knowledge>> {
        self.reader_knowledge[lang].as_ref().or_else(|| {
            self.full_analysis
                .as_ref()
                .filter(|a| a.book.lang == lang)
                .map(|a| &a.knowledge)
        })
    }

    /// Change the words known in `lang` at once, ahead of the recompute.
    pub(super) fn edit_knowledge(
        &mut self,
        lang: Lang,
        edit: impl Fn(&mut hanstat::anki::Knowledge),
    ) {
        // Results computed from an older state must not undo this.
        self.known_rev = self.known_rev.wrapping_add(1);
        for k in self.reader_knowledge[lang].as_mut().into_iter().chain(
            self.full_analysis
                .as_mut()
                .filter(|a| a.book.lang == lang)
                .map(|a| &mut a.knowledge),
        ) {
            edit(Arc::make_mut(k));
        }
        crate::reader_state::invalidate_word_mark_cache();
    }

    /// The names of `lang` the reader leaves unmarked.
    pub fn reader_names(&self, lang: Lang) -> HashSet<String> {
        match self.store.known.lang_words(lang) {
            Some(lw) => lw.names.iter().cloned().collect(),
            None if lang.is_zh() => self.user_names.clone(),
            None => HashSet::new(),
        }
    }

    /// What a popup entry's known mark is about: the word, or the form the
    /// book has where every form counts apart.
    pub fn known_word_of<'a>(&self, g: &'a PopupGroup) -> &'a str {
        if self.store.known.match_word_forms {
            &g.book_word
        } else {
            &g.form
        }
    }

    pub fn set_match_word_forms(&mut self, on: bool, cx: &mut Context<Self>) {
        self.store.known.match_word_forms = on;
        let _ = self.store.known.save();
        crate::sync_backend::touch_sync_settings(&["reading_speeds"]);
        crate::reader_state::invalidate_word_mark_cache();
        // Words saved as a form of another count for it only when on.
        self.schedule_vocab_recompute(true, cx);
        cx.notify();
    }

    pub fn word_known_state(&self, word: &str, lang: Lang) -> WordKnownState {
        if let Some(k) = self.knowledge_of(lang) {
            let status = k.word(word);
            if matches!(
                status,
                hanstat::anki::Status::Young | hanstat::anki::Status::Mature
            ) {
                return WordKnownState::FromAnki(status);
            }
            if status == hanstat::anki::Status::Listed {
                return WordKnownState::RemovableKnown;
            }
            // `k` already indexes all Anki + HSK/TOCFL/list/read/marked known words
            // in O(1) and is updated in-place by `mark_word_known` / `mark_word_unknown`.
            return WordKnownState::Unknown;
        }

        // Startup fallback before `reader_knowledge_*` finishes loading: check only
        // the small manual `marked` list (avoid O(N) full `Known::knows` scan on render).
        if let Some(lw) = self.store.known.lang_words(lang) {
            if lw.marked.iter().any(|w| w == word) {
                return WordKnownState::RemovableKnown;
            }
        } else {
            let fold = self.fold_trad_simp;
            let target = hanstat::anki::fold(word, fold);
            if self
                .store
                .known
                .marked
                .iter()
                .any(|w| hanstat::anki::fold(w, fold) == target)
            {
                return WordKnownState::RemovableKnown;
            }
        }
        WordKnownState::Unknown
    }

    /// Drop what was said about `word` by hand, so lists, books and Anki decide.
    pub fn clear_word_mark(&mut self, word: &str, lang: Lang, cx: &mut Context<Self>) {
        let fold = self.fold_trad_simp;
        let back = if let Some(lw) = self.store.known.lang_words_mut(lang) {
            let n = lw.unknown.len();
            lw.unknown.retain(|w| w != word);
            let back = n != lw.unknown.len();
            self.store.known.mark_lang(lang, word, false);
            if back {
                self.store.known.record_word_state(
                    lang,
                    word,
                    hanstat_sync::lan::VocabWordStatus::Removed,
                );
            }
            back
        } else {
            self.store.known.set_marked(word, false);
            self.store.known.set_unknown(word, false, fold)
        };
        let _ = self.store.known.save();
        self.edit_knowledge(lang, |k| {
            if back {
                k.add_listed([word], "Known".to_owned())
            } else {
                k.words.remove(word);
                k.words
                    .remove(&hanstat::anki::fold(word, fold && lang.is_zh()));
            }
        });
        self.schedule_vocab_recompute(self.full_analysis.is_some(), cx);
        self.push_toast(format!("“{word}” is back to what it was"), cx);
    }

    pub fn mark_word_unknown(&mut self, word: &str, lang: Lang, cx: &mut Context<Self>) {
        if !lang.is_zh() {
            self.store.known.set_lang_known_by_hand(lang, word, false);
        } else {
            self.store
                .known
                .set_known_by_hand(word, false, self.fold_trad_simp);
        }
        let _ = self.store.known.save();
        let folded = hanstat::anki::fold(word, lang.is_zh());
        self.edit_knowledge(lang, |k| {
            k.words.remove(word);
            k.words.remove(&folded);
        });
        self.schedule_vocab_recompute(self.full_analysis.is_some(), cx);
        self.push_toast(format!("Marked “{word}” unknown"), cx);
    }

    /// Raw Anki status for `word` (including `New` and `Learning`, which are not
    /// counted as known yet but shown as badges in the lookup popup header).
    pub fn word_anki_status(&self, word: &str, lang: Lang) -> Option<hanstat::anki::Status> {
        let st = self.knowledge_of(lang)?.word(word);
        matches!(
            st,
            hanstat::anki::Status::New
                | hanstat::anki::Status::Learning
                | hanstat::anki::Status::Young
                | hanstat::anki::Status::Mature
        )
        .then_some(st)
    }

    pub fn is_word_name(&self, word: &str, lang: Lang) -> bool {
        let w = word.trim();
        if w.is_empty() {
            return false;
        }
        if let Some(lw) = self.store.known.lang_words(lang) {
            lw.names.iter().any(|x| x == w)
        } else {
            self.user_names.contains(w)
        }
    }

    pub fn toggle_word_name(&mut self, word: &str, lang: Lang, cx: &mut Context<Self>) {
        let w = word.trim();
        if w.is_empty() {
            return;
        }
        if self.is_word_name(w, lang) {
            if let Some(lw) = self.store.known.lang_words_mut(lang) {
                lw.names.retain(|x| x != w);
            } else {
                let (mut words, _) = hanstat::load_user_dict();
                words.retain(|x| x != w);
                let _ = hanstat::save_user_dict(&words);
                crate::views::vocab_modal::invalidate_user_dict_cache();
                self.user_names.remove(w);
            }
            self.store.known.record_name_state(lang, w, false);
            let _ = self.store.known.save();
            self.auto_refresh_done_key = None;
            crate::reader_state::invalidate_word_mark_cache();
            self.trigger_library_recompute(cx);
            self.push_toast(format!("Removed “{w}” from names/terms"), cx);
        } else {
            self.force_word_name(w, lang, cx);
        }
    }

    pub fn force_word_name(&mut self, word: &str, lang: Lang, cx: &mut Context<Self>) {
        let w = word.trim();
        if w.is_empty() {
            return;
        }
        self.save_forced_name(lang, w);
        self.user_names.insert(w.to_owned());
        self.auto_refresh_done_key = None;
        crate::reader_state::invalidate_word_mark_cache();
        self.trigger_library_recompute(cx);
        self.push_toast(format!("Added “{w}” as a name/term"), cx);
    }

    pub fn notify_dict_popup(&self, cx: &mut Context<Self>) {
        self.dict_popup_view.update(cx, |_, cx| cx.notify());
    }

    pub(super) fn finish_history_lookup(&mut self) {
        if let Some((started, word, lang, book, session, id)) = self.history_lookup.take() {
            self.chapter_looked_up();
            let duration = started.elapsed().as_millis().min(u32::MAX as u128) as u32;
            hanstat::progress_history::event(
                "close",
                lang.tag(),
                &word,
                &book,
                &session,
                serde_json::json!({"occurrence":id,"duration":duration}),
            );
        }
    }

    pub fn stop_popup_word_audio(&mut self) {
        self.popup_word_audio_gen = self.popup_word_audio_gen.wrapping_add(1);
        if let Some(flag) = self.popup_word_audio_stop.take() {
            flag.store(true, std::sync::atomic::Ordering::SeqCst);
        }
        self.popup_word_audio_active = None;
        self.tts.set_word_sound_pause(false);
    }

    /// Pronounce a dictionary popup word with the active Read Aloud voice for `lang`.
    pub fn speak_popup_word(
        &mut self,
        level: usize,
        gi: usize,
        text: String,
        lang: Lang,
        cx: &mut Context<Self>,
    ) {
        let clean = text.trim().to_owned();
        if clean.is_empty() {
            return;
        }
        self.stop_voice_preview();
        self.stop_popup_word_audio();
        let traditional = if lang.is_zh() {
            if !self.no_book_shown()
                && let Some(open) = &self.store.open_book
            {
                open.script_lang() == hanstat_reading_core::typeset::ScriptLang::ZhHant
            } else {
                self.tts.config.active_slot == crate::tts_engine::VoiceLangSlot::Traditional
            }
        } else {
            false
        };
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stop_bg = stop.clone();
        self.popup_word_audio_stop = Some(stop);
        let word_gen = self.popup_word_audio_gen;
        self.popup_word_audio_active = Some((level, gi));
        self.tts.set_word_sound_pause(true);
        self.notify_dict_popup(cx);
        let tts_cfg = self.tts.config.clone();

        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    let (samples, rate) = crate::tts_engine::synthesize_popup_word_audio(
                        &tts_cfg,
                        lang,
                        traditional,
                        &clean,
                    )?;
                    if stop_bg.load(std::sync::atomic::Ordering::Relaxed) || samples.is_empty() {
                        return Ok(());
                    }
                    crate::tts_engine::play_f32_samples_cancellable(&samples, rate, &stop_bg)
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.popup_word_audio_gen != word_gen {
                    return;
                }
                app.popup_word_audio_stop = None;
                app.popup_word_audio_active = None;
                app.tts.set_word_sound_pause(false);
                if let Err(e) = res {
                    app.push_toast(e, cx);
                }
                app.notify_dict_popup(cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub fn close_all_popups(&mut self) -> bool {
        self.stop_popup_word_audio();
        self.finish_history_lookup();
        let had = self.active_lookup.take().is_some() || !self.popup_children.is_empty();
        self.popup_children.clear();
        self.popup_select = Default::default();
        self.review.ask = None;
        self.popup_placed = None;
        self.popup_open_folds.clear();
        self.popup_ko_grammar.clear();
        self.popup_show_all_groups = false;
        self.popup_hover_levels = 0;
        self.popup_auto_hide_armed = false;
        self.popup_auto_hide_seq = self.popup_auto_hide_seq.wrapping_add(1);
        self.popup_scan_seq = self.popup_scan_seq.wrapping_add(1);
        self.popup_child_scan.cancel();
        self.popup_dwell_seq = self.popup_dwell_seq.wrapping_add(1);
        self.popup_lookup_seq = self.popup_lookup_seq.wrapping_add(1);
        self.popup_lookup_latest
            .store(self.popup_lookup_seq, std::sync::atomic::Ordering::Release);
        self.popup_child_lookup_seq = self.popup_child_lookup_seq.wrapping_add(1);
        self.popup_child_lookup_latest.store(
            self.popup_child_lookup_seq,
            std::sync::atomic::Ordering::Release,
        );
        if had {
            self.tts.set_popup_pause(false);
        }
        had
    }

    /// Record that the pointer is currently over a text character in the Reader,
    /// cancelling any pending auto-hide countdown.
    pub fn note_pointer_on_text(&mut self, pos: gpui::Point<gpui::Pixels>) {
        self.popup_last_text_pos = Some(pos);
        if self.popup_auto_hide_armed {
            self.popup_auto_hide_armed = false;
            self.popup_auto_hide_seq = self.popup_auto_hide_seq.wrapping_add(1);
        }
    }

    /// Whether the pointer is over any open popup level. Bits of levels that have
    /// closed since are ignored.
    pub fn popup_hovered(&self) -> bool {
        if self.active_lookup.is_none() {
            return false;
        }
        let open = 1 + self.popup_children.len().min(2);
        self.popup_hover_levels & ((1u8 << open) - 1) != 0
    }

    /// Whether the pointer is currently over open popup `level`.
    pub fn popup_level_hovered(&self, level: usize) -> bool {
        self.active_lookup.is_some()
            && level <= self.popup_children.len()
            && level < 8
            && (self.popup_hover_levels & (1u8 << level)) != 0
    }

    /// Cancel any pending delayed hover lookup inside a popup.
    pub fn cancel_child_popup_scan(&mut self) {
        self.popup_child_scan.cancel();
    }

    /// Track pointer enter/leave on popup `level` for auto-hide and scanning.
    pub fn set_popup_hovered(&mut self, level: usize, hovered: bool, cx: &mut Context<Self>) {
        let bit = 1u8 << level.min(7);
        if hovered {
            self.popup_hover_levels |= bit;
            self.keep_child_popups();
        } else {
            self.popup_hover_levels &= !bit;
            self.popup_child_scan.cancel_level(level);
        }
        if self.popup_hovered() {
            if self.popup_auto_hide_armed {
                self.popup_auto_hide_armed = false;
                self.popup_auto_hide_seq = self.popup_auto_hide_seq.wrapping_add(1);
            }
            // A word passed over on the way into the popup must not replace it
            // once the scan delay runs out.
            self.popup_scan_seq = self.popup_scan_seq.wrapping_add(1);
        } else {
            self.popup_child_scan.cancel();
            if self.dict_engine.config.auto_hide && self.active_lookup.is_some() {
                self.schedule_popup_auto_hide(None, cx);
            }
        }
    }

    /// Whether the nested popup above `level` was opened from this place in it.
    fn child_is_from(&self, level: usize, text_len: usize, byte: usize) -> bool {
        self.popup_children.get(level).is_some_and(|c| {
            c.para_idx == text_len
                && (c.byte_start == byte
                    || c.highlight_byte_ranges.iter().any(|r| r.contains(&byte)))
        })
    }

    /// A guide may stay open longer than the hover or dismissal delays.
    pub(super) fn suspend_popup_hover(&mut self) {
        self.cancel_child_popup_scan();
        self.keep_child_popups();
        self.popup_scan_seq = self.popup_scan_seq.wrapping_add(1);
        self.popup_auto_hide_seq = self.popup_auto_hide_seq.wrapping_add(1);
        self.popup_auto_hide_armed = false;
    }

    fn keep_child_popups(&mut self) {
        self.popup_child_hide = None;
        self.popup_child_hide_seq = self.popup_child_hide_seq.wrapping_add(1);
    }

    /// The pointer moved over popup `level`, on `text` (its length and the byte under the
    /// pointer) or beside any. With auto-hide on, the popups opened from this one close
    /// unless the pointer is on the word they belong to.
    pub fn popup_pointer_moved(
        &mut self,
        level: usize,
        text: Option<(usize, usize)>,
        cx: &mut Context<Self>,
    ) {
        /// Enough to cross this popup on the way to the nested one.
        const LEAST_MS: u32 = 250;
        if self.popup_children.len() <= level || !self.dict_engine.config.auto_hide {
            return;
        }
        if text.is_some_and(|(len, byte)| self.child_is_from(level, len, byte)) {
            self.keep_child_popups();
            return;
        }
        if self.popup_child_hide == Some(level) {
            return;
        }
        self.keep_child_popups();
        self.popup_child_hide = Some(level);
        let seq = self.popup_child_hide_seq;
        let delay = self.dict_engine.config.hide_delay_ms.max(LEAST_MS);
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(delay.into()))
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.popup_child_hide_seq != seq {
                    return;
                }
                app.popup_child_hide = None;
                if app.dict_engine.config.auto_hide
                    && app.popup_children.len() > level
                    && app.popup_resize_drag.is_none()
                    && !app.popup_select_busy()
                {
                    app.popup_children.truncate(level);
                    app.popup_child_scan.cancel_above(level);
                    app.sync_unlisted_inputs(cx);
                    app.notify_dict_popup(cx);
                }
            });
        })
        .detach();
    }

    /// Window-wide pointer move in the Reader, whatever is under the pointer
    /// (text, popup, a menu, a panel or the title bar). Element `on_mouse_move`
    /// handlers fire only while their own hitbox is hovered, so occluding
    /// overlays used to keep both of these from ever happening.
    pub fn reader_pointer_moved(&mut self, pos: gpui::Point<gpui::Pixels>, cx: &mut Context<Self>) {
        if self.popup_resize_drag.is_some() || self.vn_art.dragging() {
            return;
        }
        if self.reader_prefs.autohide_bar {
            let y = f32::from(pos.y);
            let any_overlay = self.reader_aa_open
                || self.reader_stats_open
                || self.reader_tts_open
                || self.reader_more_open
                || self.reader_contents_open
                || self.reader_search_open;
            if y <= 20.0 && !self.reader_bar_hovered {
                self.reader_bar_hovered = true;
                cx.notify();
            } else if y > 56.0 && self.reader_bar_hovered && !any_overlay {
                self.reader_bar_hovered = false;
                cx.notify();
            }
        }
        if self.popup_last_text_pos == Some(pos) {
            return;
        }
        // Off text: a pending "No key" scan only fires if the pointer rested on it.
        self.popup_scan_seq = self.popup_scan_seq.wrapping_add(1);
        if self.dict_engine.config.auto_hide && self.active_lookup.is_some() {
            self.schedule_popup_auto_hide(Some(pos), cx);
        }
    }

    /// Start the auto-hide countdown when the pointer moves off text and is not over the popup.
    pub fn schedule_popup_auto_hide(
        &mut self,
        mouse_pos: Option<gpui::Point<gpui::Pixels>>,
        cx: &mut Context<Self>,
    ) {
        if self.guide.is_some()
            || !self.dict_engine.config.auto_hide
            || self.active_lookup.is_none()
            || self.popup_hovered()
            || self.popup_resize_drag.is_some()
            || self.popup_select_busy()
        {
            return;
        }
        if let Some(pos) = mouse_pos
            && self.popup_last_text_pos == Some(pos)
        {
            return;
        }
        if self.popup_auto_hide_armed {
            return;
        }
        self.popup_auto_hide_armed = true;
        self.popup_auto_hide_seq = self.popup_auto_hide_seq.wrapping_add(1);
        let seq = self.popup_auto_hide_seq;
        // Minimum 25ms allows same-tick bubble handlers on ReaderParagraph / VerticalPageElement
        // to call `note_pointer_on_text` and cancel if the pointer actually landed on text.
        let delay_ms = u64::from(self.dict_engine.config.hide_delay_ms).max(25);
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(delay_ms))
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.popup_auto_hide_seq == seq
                    && app.popup_auto_hide_armed
                    && app.dict_engine.config.auto_hide
                    && !app.popup_hovered()
                    && app.popup_resize_drag.is_none()
                    && !app.popup_select_busy()
                    && app.active_lookup.is_some()
                {
                    app.close_all_popups();
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Either trigger a hover lookup immediately (modifier key held or 0 ms scan delay)
    /// or wait `scan_delay_ms` when Lookup key is set to `No key`.
    #[allow(clippy::too_many_arguments)]
    pub fn schedule_or_trigger_reader_hover_lookup(
        &mut self,
        chapter_idx: usize,
        para_idx: usize,
        byte_offset: usize,
        byte_idx: usize,
        text: &str,
        fallback_bounds: gpui::Bounds<gpui::Pixels>,
        anchor: Option<crate::views::reader::LookupAnchor>,
        cx: &mut Context<Self>,
    ) {
        if let Some(delay_ms) = hover_scan_delay_ms(
            self.dict_engine.config.lookup_key,
            self.dict_engine.config.scan_delay_ms,
        ) {
            if let Some(cur) = &self.active_lookup
                && cur.chapter_idx == chapter_idx
                && cur.para_idx == para_idx
                && cur.byte_start == byte_offset + byte_idx
            {
                self.popup_scan_seq = self.popup_scan_seq.wrapping_add(1);
                return;
            }
            self.popup_scan_seq = self.popup_scan_seq.wrapping_add(1);
            let seq = self.popup_scan_seq;
            let text_owned = text.to_owned();
            cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(delay_ms))
                    .await;
                let _ = this.update(cx, |app, cx| {
                    if app.popup_scan_seq == seq && app.is_reading() && !app.popup_hovered() {
                        app.trigger_reader_hover_lookup(
                            chapter_idx,
                            para_idx,
                            byte_offset,
                            byte_idx,
                            &text_owned,
                            fallback_bounds,
                            anchor,
                            cx,
                        );
                    }
                });
            })
            .detach();
            return;
        }
        self.trigger_reader_hover_lookup(
            chapter_idx,
            para_idx,
            byte_offset,
            byte_idx,
            text,
            fallback_bounds,
            anchor,
            cx,
        );
    }

    pub fn sync_numeric_inputs(&self, cx: &mut Context<Self>) {
        let scan_s = self.dict_engine.config.scan_delay_ms.to_string();
        self.dict_scan_delay_input.update(cx, |i, cx| {
            i.set_value(scan_s);
            cx.notify();
        });
        let hide_s = self.dict_engine.config.hide_delay_ms.to_string();
        self.dict_hide_delay_input.update(cx, |i, cx| {
            i.set_value(hide_s);
            cx.notify();
        });
        let rpp_s = self.plan_settings.read_percent.to_string();
        self.rp_percent_input.update(cx, |i, cx| {
            i.set_value(rpp_s);
            cx.notify();
        });
        let rpm_s = self.plan_settings.read_min_count.to_string();
        self.rp_min_count_input.update(cx, |i, cx| {
            i.set_value(rpm_s);
            cx.notify();
        });
        let fs_s = format!("{:.0}", self.reader_font_size);
        self.aa_font_size_input.update(cx, |i, cx| {
            i.set_value(fs_s);
            cx.notify();
        });
        let pop_s = format!("{:.0}", self.dict_engine.config.font_size.unwrap_or(13.0));
        self.aa_popup_size_input.update(cx, |i, cx| {
            i.set_value(pop_s);
            cx.notify();
        });
        let lh_s = format!("{:.1}", self.reader_line_height);
        self.aa_line_height_input.update(cx, |i, cx| {
            i.set_value(lh_s);
            cx.notify();
        });
        let ps_s = self
            .reader_prefs
            .paragraph_spacing
            .map(|p| format!("{:.2}", p.clamp(0.0, 2.5)))
            .unwrap_or_default();
        self.aa_paragraph_spacing_input.update(cx, |i, cx| {
            i.set_value(ps_s);
            cx.notify();
        });
        let m_s = format!("{:.1}", self.reader_prefs.margins);
        self.aa_margins_input.update(cx, |i, cx| {
            i.set_value(m_s);
            cx.notify();
        });
    }

    pub fn sync_unlisted_inputs(&mut self, cx: &mut Context<Self>) {
        let top_unlisted = self
            .popup_children
            .last()
            .or(self.active_lookup.as_ref())
            .and_then(|l| l.groups.iter().find(|g| g.unlisted))
            .map(|g| g.book_word.clone());
        let Some(word) = top_unlisted else {
            return;
        };
        if self.popup_unlisted_word == word {
            return;
        }
        self.popup_unlisted_word = word.clone();
        let (r, d) = self
            .popup_unlisted_typed
            .get(&word)
            .cloned()
            .unwrap_or_default();
        self.popup_unlisted_reading_input.update(cx, |inp, cx| {
            inp.value = r;
            cx.notify();
        });
        self.popup_unlisted_def_input.update(cx, |inp, cx| {
            inp.value = d;
            cx.notify();
        });
    }

    pub fn schedule_vocab_recompute(&mut self, also_book: bool, cx: &mut Context<Self>) {
        // When marking words inside the Reader, debounce heavy full library+book
        // recomputation so rapid clicks never spawn overlapping background storms.
        if !self.is_reading() {
            self.trigger_library_recompute(cx);
            if also_book && self.full_analysis.is_some() {
                self.trigger_book_analysis(cx);
            }
            return;
        }
        self.vocab_recompute_seq = self.vocab_recompute_seq.wrapping_add(1);
        let seq = self.vocab_recompute_seq;
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(2500))
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.vocab_recompute_seq == seq {
                    app.trigger_library_recompute(cx);
                    if also_book && app.full_analysis.is_some() {
                        app.trigger_book_analysis(cx);
                    }
                }
            });
        })
        .detach();
    }

    pub fn build_lookup_meta(
        &self,
        groups: &[PopupGroup],
        lang: Lang,
    ) -> Vec<crate::dict_popup::PopupGroupMeta> {
        let book_counts = self.book_word_counts.as_deref();
        let book_counts = book_counts.filter(|_| !self.no_book_shown());
        let lang = self.popup_lang(lang);
        let lib_counts = self.lib_word_counts[lang].as_deref();
        let show_counts = self.dict_engine.config.show_counts;
        let show_lookups = self.dict_engine.config.show_lookups;
        groups
            .iter()
            .map(|g| {
                let counts_line = show_counts
                    .then(|| {
                        // Japanese counts are by analysis key (the group's book word).
                        let key = if lang.is_ja() {
                            &g.book_word
                        } else {
                            &g.headword
                        };
                        let in_book = book_counts.and_then(|c| c.get(key)).map(|c| c.0);
                        let in_lib = lib_counts.and_then(|c| c.get(key));
                        crate::dict_popup::counts_line(in_book, in_lib)
                    })
                    .flatten();
                let lookup_stats = show_lookups
                    .then(|| rs::lookup_of(&g.book_word, lang))
                    .flatten()
                    .map(|l| (l.count, l.first, l.last));
                crate::dict_popup::PopupGroupMeta {
                    counts_line,
                    lookup_stats,
                }
            })
            .collect()
    }

    /// Expand/collapse a dictionary section inside a popup, lazily parsing its
    /// `GlossLine`s on first expand so collapsed dictionaries cost zero parse time on hover.
    pub fn toggle_popup_dict_collapsed(
        &mut self,
        level: usize,
        gi: usize,
        ei: usize,
        dict_title: &str,
        next_collapsed: bool,
        cx: &mut Context<Self>,
    ) {
        self.popup_collapsed_overrides
            .insert(dict_title.to_owned(), next_collapsed);
        if !next_collapsed {
            let lookup_opt = if level == 0 {
                self.active_lookup.as_mut()
            } else {
                self.popup_children.get_mut(level - 1)
            };
            if let Some(lookup) = lookup_opt
                && let Some(group) = lookup.groups.get_mut(gi)
                && let Some(entry) = group.entries.get_mut(ei)
            {
                self.dict_engine.ensure_entry_lines(entry);
            }
        }
        self.popup_layout_rev[level.min(2)] = self.popup_layout_rev[level.min(2)].wrapping_add(1);
        self.notify_dict_popup(cx);
    }

    /// Toggle the inline Korean conjugation & grammar explanation card for popup
    /// `level` and group `gi`, computing it lazily on first open.
    pub fn toggle_korean_grammar(&mut self, level: usize, gi: usize, cx: &mut Context<Self>) {
        let key = format!("ko-gram/{level}/{gi}");
        let currently_open = self.popup_open_folds.get(&key).copied().unwrap_or(false);
        if currently_open {
            self.popup_open_folds.insert(key, false);
        } else {
            if !self.popup_ko_grammar.contains_key(&key) {
                let lookup_opt = if level == 0 {
                    self.active_lookup.as_ref()
                } else {
                    self.popup_children.get(level - 1)
                };
                if let Some(lookup) = lookup_opt
                    && let Some(g) = lookup.groups.get(gi)
                    && !g.trace.is_empty()
                {
                    let card =
                        self.dict_engine
                            .explain_korean_grammar(&g.written, &g.headword, &g.trace);
                    self.popup_ko_grammar.insert(key.clone(), card);
                }
            }
            if self.popup_ko_grammar.contains_key(&key) {
                self.popup_open_folds.insert(key, true);
            }
        }
        self.popup_layout_rev[level.min(2)] = self.popup_layout_rev[level.min(2)].wrapping_add(1);
        self.notify_dict_popup(cx);
    }

    /// Expand all hidden match groups (groups 3+) in the root popup, lazily parsing
    /// their expanded dictionaries on demand.
    pub fn expand_all_popup_groups(&mut self, cx: &mut Context<Self>) {
        self.popup_show_all_groups = true;
        if let Some(lookup) = self.active_lookup.as_mut() {
            for g in lookup.groups.iter_mut().skip(3) {
                self.dict_engine
                    .ensure_group_lines(g, &self.popup_collapsed_overrides);
            }
        }
        self.popup_layout_rev[0] = self.popup_layout_rev[0].wrapping_add(1);
        self.notify_dict_popup(cx);
    }

    /// Trigger a Reader hover lookup: instant O(1) synchronous on cache hit, or
    /// coalesced off-thread lookup on cache miss so hovering never blocks the UI thread.
    /// `text` is the part of the paragraph on the page, from its byte `byte_offset` on, and
    /// `byte_idx` counts in it. The word itself may go on over the page.
    #[allow(clippy::too_many_arguments)]
    pub fn trigger_reader_hover_lookup(
        &mut self,
        chapter_idx: usize,
        para_idx: usize,
        byte_offset: usize,
        byte_idx: usize,
        text: &str,
        fallback_bounds: gpui::Bounds<gpui::Pixels>,
        anchor: Option<crate::views::reader::LookupAnchor>,
        cx: &mut Context<Self>,
    ) {
        if self.popup_resize_drag.is_some() || self.popup_lookup_off() {
            return;
        }
        if let Some(cur) = &self.active_lookup
            && cur.chapter_idx == chapter_idx
            && cur.para_idx == para_idx
            && cur.byte_start == byte_offset + byte_idx
        {
            return;
        }
        let book_lang = self.popup_lang(Lang::Zh);
        self.dict_engine.note_book_lang(book_lang);
        let shown = byte_offset..byte_offset + text.len();
        let on_page = move |ranges: &[std::ops::Range<usize>]| -> Vec<std::ops::Range<usize>> {
            ranges
                .iter()
                .filter_map(|r| crate::reader_state::range_in_slice(r, shown.start, shown.len()))
                .collect()
        };
        // Look up the book's own text while the 简/繁 switch shows it converted (same byte offsets),
        // and the whole paragraph, as a page can end inside a word.
        let whole = self
            .text_chapter(chapter_idx)
            .filter(|_| !self.no_book_shown())
            .map(|c| {
                let (whole, start) = c.whole_text(para_idx, byte_offset, text);
                (whole.to_owned(), start)
            });
        // From here on `byte_idx` counts in `text`, which starts at `text_start` of the paragraph.
        let (text, text_start) = whole
            .as_ref()
            .map_or((text, byte_offset), |(whole, start)| {
                (whole.as_str(), *start)
            });
        let byte_idx = byte_offset + byte_idx - text_start;
        let in_para = move |ranges: Vec<std::ops::Range<usize>>| -> Vec<std::ops::Range<usize>> {
            ranges
                .into_iter()
                .map(|r| r.start + text_start..r.end + text_start)
                .collect()
        };
        // Japanese and Latin: no CJK book word (ranked by Sudachi / Latin context instead).
        let (word_len, ko_lemma) = if self.no_book_shown() {
            let cutter = self.comic_cutter().or_else(|| self.web_cutter());
            crate::reader_state::segmented_word_with(text, byte_idx, book_lang, cutter.as_deref())
        } else {
            crate::reader_state::segmented_word_at(text, byte_idx, book_lang)
        };

        if !book_lang.is_latin()
            && let Some(hit) =
                self.dict_engine
                    .lookup_cache_get(text, byte_idx, word_len, ko_lemma.as_deref())
        {
            self.popup_lookup_seq = self.popup_lookup_seq.wrapping_add(1);
            self.popup_lookup_latest
                .store(self.popup_lookup_seq, std::sync::atomic::Ordering::Release);
            if let Some((ranges, groups)) = hit {
                let ranges = in_para(ranges);
                let (word_bounds, anchor_origin, vertical) = anchor
                    .as_ref()
                    .map(|a| {
                        let (wb, orig) =
                            a.resolve_bounds(para_idx, &on_page(&ranges), fallback_bounds);
                        (wb, orig, a.is_vertical())
                    })
                    .unwrap_or((fallback_bounds, fallback_bounds.origin, false));
                self.set_root_lookup(
                    ActiveLookup {
                        chapter_idx,
                        para_idx,
                        byte_start: text_start + byte_idx,
                        highlight_byte_ranges: ranges,
                        word_bounds,
                        anchor_origin,
                        vertical,
                        lang: book_lang,
                        groups,
                        meta: Vec::new(),
                    },
                    book_lang,
                    cx,
                );
            }
            return;
        }

        // English, German, French: context-aware word-snap + separable verb / phrasal verb lookup
        // returning paragraph-absolute highlight byte ranges (supports 2 spans for `ruft … an`!).
        if book_lang.is_latin() {
            let para_owned = text.to_owned();
            let show_unlisted = self.dict_engine.config.show_unlisted;
            let shared = self.dict_engine.shared_inner();
            self.popup_lookup_seq = self.popup_lookup_seq.wrapping_add(1);
            let seq = self.popup_lookup_seq;
            self.popup_lookup_latest
                .store(seq, std::sync::atomic::Ordering::Release);
            let latest = std::sync::Arc::clone(&self.popup_lookup_latest);
            cx.spawn(async move |this, cx| {
                let Some(abs_hit) = cx
                    .background_executor()
                    .spawn(async move {
                        crate::dict_popup::lookup_latin_context_coalesced(
                            &shared,
                            &para_owned,
                            byte_idx,
                            book_lang,
                            &latest,
                            seq,
                            show_unlisted,
                        )
                    })
                    .await
                else {
                    return;
                };
                let _ = this.update(cx, |app, cx| {
                    if app.popup_lookup_seq != seq || !app.is_reading() {
                        return;
                    }
                    if let Some((ranges, groups_arc)) = abs_hit {
                        let ranges = in_para(ranges);
                        let first_start = ranges.first().map_or(text_start + byte_idx, |r| r.start);
                        let (word_bounds, anchor_origin, vertical) = anchor
                            .as_ref()
                            .map(|a| {
                                let (wb, orig) =
                                    a.resolve_bounds(para_idx, &on_page(&ranges), fallback_bounds);
                                (wb, orig, a.is_vertical())
                            })
                            .unwrap_or((fallback_bounds, fallback_bounds.origin, false));
                        app.set_root_lookup(
                            ActiveLookup {
                                chapter_idx,
                                para_idx,
                                byte_start: first_start,
                                highlight_byte_ranges: ranges,
                                word_bounds,
                                anchor_origin,
                                vertical,
                                lang: book_lang,
                                groups: (*groups_arc).clone(),
                                meta: Vec::new(),
                            },
                            book_lang,
                            cx,
                        );
                    }
                });
            })
            .detach();
            return;
        }

        let Some(slice) = text.get(byte_idx..) else {
            return;
        };
        let show_unlisted = self.dict_engine.config.show_unlisted;
        let cache_key = crate::dict_popup::lookup_cache_key(
            slice,
            word_len,
            ko_lemma.as_deref(),
            show_unlisted,
        );
        let slice_owned: String = slice.chars().take(32).collect();
        let shared = self.dict_engine.shared_inner();
        self.popup_lookup_seq = self.popup_lookup_seq.wrapping_add(1);
        let seq = self.popup_lookup_seq;
        self.popup_lookup_latest
            .store(seq, std::sync::atomic::Ordering::Release);
        let latest = std::sync::Arc::clone(&self.popup_lookup_latest);
        let para_ja = book_lang.is_ja().then(|| text.to_owned());
        cx.spawn(async move |this, cx| {
            let Some(rel) = cx
                .background_executor()
                .spawn(async move {
                    // Sudachi's word at the pointer ranks the entries.
                    let hint = para_ja
                        .as_deref()
                        .and_then(|p| hanstat::japanese::hint_at(p, byte_idx));
                    crate::dict_popup::lookup_slice_coalesced(
                        &shared,
                        &slice_owned,
                        word_len,
                        &latest,
                        seq,
                        Some(book_lang),
                        hint.as_ref(),
                        ko_lemma.as_deref(),
                        show_unlisted,
                    )
                })
                .await
            else {
                // Superseded by a newer hover before or while waiting for the engine lock.
                return;
            };
            let _ = this.update(cx, |app, cx| {
                app.dict_engine.lookup_cache_put(cache_key, rel.clone());
                if app.popup_lookup_seq != seq || !app.is_reading() {
                    return;
                }

                if let Some((rel_ranges, groups_arc)) = rel {
                    let ranges: Vec<std::ops::Range<usize>> = rel_ranges
                        .into_iter()
                        .map(|r| (r.start + byte_idx)..(r.end + byte_idx))
                        .collect();
                    let ranges = in_para(ranges);
                    let (word_bounds, anchor_origin, vertical) = anchor
                        .as_ref()
                        .map(|a| {
                            let (wb, orig) =
                                a.resolve_bounds(para_idx, &on_page(&ranges), fallback_bounds);
                            (wb, orig, a.is_vertical())
                        })
                        .unwrap_or((fallback_bounds, fallback_bounds.origin, false));
                    app.set_root_lookup(
                        ActiveLookup {
                            chapter_idx,
                            para_idx,
                            byte_start: text_start + byte_idx,
                            highlight_byte_ranges: ranges,
                            word_bounds,
                            anchor_origin,
                            vertical,
                            lang: book_lang,
                            groups: (*groups_arc).clone(),
                            meta: Vec::new(),
                        },
                        book_lang,
                        cx,
                    );
                }
            });
        })
        .detach();
    }

    pub fn set_root_lookup(
        &mut self,
        mut lookup: ActiveLookup,
        lang: Lang,
        cx: &mut Context<Self>,
    ) {
        if !self.popup_collapsed_overrides.is_empty() {
            for g in &mut lookup.groups {
                for e in &mut g.entries {
                    if !e.lines_loaded
                        && self.popup_collapsed_overrides.get(&e.dict_title) == Some(&false)
                    {
                        self.dict_engine.ensure_entry_lines(e);
                    }
                }
            }
        }
        let dwell_lang = self.popup_lang(lang);
        lookup.meta = self.build_lookup_meta(&lookup.groups, dwell_lang);
        let dup_items: Vec<AnkiCardData> = lookup
            .groups
            .iter()
            .map(|g| anki_card_data_for_duplicate_check(g, dwell_lang))
            .collect();
        let dwell_word = lookup.groups.first().map(|g| g.book_word.clone());
        let dwell_book = self.popup_source().map(|b| b.id);

        self.reader_timer.note_activity();
        self.tts.set_popup_pause(true);
        self.popup_children.clear();
        self.popup_child_scan.cancel();
        self.popup_open_folds.clear();
        self.popup_ko_grammar.clear();
        self.popup_show_all_groups = false;
        self.popup_lookup_rev[0] = self.popup_lookup_rev[0].wrapping_add(1);
        self.popup_layout_rev[0] = self.popup_layout_rev[0].wrapping_add(1);
        self.finish_history_lookup();
        self.active_lookup = Some(lookup);
        self.sync_unlisted_inputs(cx);
        self.check_lookup_duplicates(dup_items, dwell_lang, cx);

        // Count a lookup after 1.0s dwell (matching legacy `popup.rs::DWELL`), so gliding
        // quickly over words doesn't inflate lookup counters.
        self.popup_dwell_seq = self.popup_dwell_seq.wrapping_add(1);
        let seq = self.popup_dwell_seq;
        if let (Some(w), Some(bid)) = (dwell_word, dwell_book) {
            let started = Instant::now();
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let _ = this.update(cx, |app, cx| {
                    if app.popup_dwell_seq == seq && app.active_lookup.is_some() {
                        if rs::looked_up(&w, &bid, crate::store::now_unix(), dwell_lang) {
                            let session = app.reader_timer.session_id.clone();
                            let id = format!("{session}.{seq}");
                            let mut extra = serde_json::json!({"occurrence":id});
                            if hanstat::progress_history::DETAIL
                                .load(std::sync::atomic::Ordering::Relaxed)
                                && let Some(cur) = &app.active_lookup
                                && cur.chapter_idx != NOTE_CHAPTER
                            {
                                let shown = &cur.highlight_byte_ranges;
                                let len = shown.last().map_or(0, |r| r.end)
                                    - shown.first().map_or(0, |r| r.start);
                                extra["chapter"] = cur.chapter_idx.into();
                                extra["paragraph"] = cur.para_idx.into();
                                extra["start"] = cur.byte_start.into();
                                extra["end"] = (cur.byte_start + len).into();
                            }
                            hanstat::progress_history::event(
                                "lookup",
                                dwell_lang.tag(),
                                &w,
                                &bid,
                                &session,
                                extra,
                            );
                            app.history_lookup =
                                Some((started, w.clone(), dwell_lang, bid.clone(), session, id));
                        }
                        if let Some(groups) =
                            app.active_lookup.as_ref().map(|cur| cur.groups.clone())
                        {
                            let updated = app.build_lookup_meta(&groups, dwell_lang);
                            if let Some(ref mut cur) = app.active_lookup {
                                cur.meta = updated;
                            }
                        }
                        app.notify_dict_popup(cx);
                    }
                });
            })
            .detach();
        }
        self.notify_dict_popup(cx);
        cx.notify();
    }

    /// Whether `source_text` at `byte_start` in `parent_level` is a valid, not-yet-open
    /// nested lookup target.
    fn can_open_child_popup(
        &self,
        parent_level: usize,
        source_text: &str,
        byte_start: usize,
        is_explicit_link: bool,
    ) -> bool {
        if parent_level >= 2
            || self.active_lookup.is_none()
            || parent_level > self.popup_children.len()
        {
            return false;
        }
        let Some(slice) = source_text.get(byte_start..) else {
            return false;
        };
        let Some(first_ch) = slice.chars().next() else {
            return false;
        };
        if !is_explicit_link && first_ch.is_whitespace() {
            return false;
        }
        let is_latin_char = first_ch.is_alphabetic()
            && !hanstat::chars::is_han(first_ch)
            && !hanstat_reading_core::chars::is_kana(first_ch)
            && !hanstat::korean::is_syllable(first_ch);
        if is_latin_char && !self.dict_engine.has_latin_term_dicts {
            return false;
        }
        !self.child_is_from(parent_level, source_text.len(), byte_start)
    }

    /// Either open a nested child popup immediately (modifier key held or 0 ms scan delay)
    /// or wait `scan_delay_ms` when Lookup key is set to `No key`.
    #[allow(clippy::too_many_arguments)]
    pub fn schedule_or_open_child_popup(
        &mut self,
        parent_level: usize,
        source_text: &str,
        byte_start: usize,
        source_dict_idx: Option<usize>,
        is_explicit_link: bool,
        is_example_line: bool,
        anchor_pos: gpui::Point<gpui::Pixels>,
        cx: &mut Context<Self>,
    ) {
        if let Some(delay_ms) = hover_scan_delay_ms(
            self.dict_engine.config.lookup_key,
            self.dict_engine.config.scan_delay_ms,
        ) {
            self.popup_child_scan.cancel();
            if !self.can_open_child_popup(parent_level, source_text, byte_start, is_explicit_link) {
                return;
            }
            let seq = self.popup_child_scan.arm(parent_level);
            let parent_lookup_rev = self.popup_lookup_rev[parent_level];
            let parent_layout_rev = self.popup_layout_rev[parent_level];
            let source_owned = source_text.to_owned();
            cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(delay_ms))
                    .await;
                let _ = this.update(cx, |app, cx| {
                    if app.popup_child_scan.matches(seq)
                        && app.is_reading()
                        && app.active_lookup.is_some()
                        && parent_level <= app.popup_children.len()
                        && app.popup_lookup_rev[parent_level] == parent_lookup_rev
                        && app.popup_layout_rev[parent_level] == parent_layout_rev
                        && app.popup_level_hovered(parent_level)
                        && app.popup_resize_drag.is_none()
                        && !app.popup_lookup_off()
                        && hover_scan_delay_ms(
                            app.dict_engine.config.lookup_key,
                            app.dict_engine.config.scan_delay_ms,
                        )
                        .is_some()
                    {
                        app.open_child_popup(
                            parent_level,
                            &source_owned,
                            byte_start,
                            source_dict_idx,
                            is_explicit_link,
                            is_example_line,
                            anchor_pos,
                            cx,
                        );
                    }
                });
            })
            .detach();
            return;
        }
        self.open_child_popup(
            parent_level,
            source_text,
            byte_start,
            source_dict_idx,
            is_explicit_link,
            is_example_line,
            anchor_pos,
            cx,
        );
    }

    /// Open a real cascading child popup (level 1 or level 2, max 3 levels total) when
    /// Shift-hovering or Shift-clicking text inside popup `parent_level`.
    /// Uses shared multi-language `lookup_popup_context_coalesced` so European languages
    /// and bilingual glosses (`DE→EN`, `FR→EN`, `ES→EN`, `CC-CEDICT`, etc.) resolve cleanly.
    #[allow(clippy::too_many_arguments)]
    pub fn open_child_popup(
        &mut self,
        parent_level: usize,
        source_text: &str,
        byte_start: usize,
        source_dict_idx: Option<usize>,
        is_explicit_link: bool,
        is_example_line: bool,
        anchor_pos: gpui::Point<gpui::Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.popup_child_scan.cancel();
        // Max 3 levels total: level 0 (main) + level 1 + level 2.
        if !self.can_open_child_popup(parent_level, source_text, byte_start, is_explicit_link) {
            return;
        }
        let first_ch = source_text[byte_start..].chars().next().unwrap();
        let is_latin_char = first_ch.is_alphabetic()
            && !hanstat::chars::is_han(first_ch)
            && !hanstat_reading_core::chars::is_kana(first_ch)
            && !hanstat::korean::is_syllable(first_ch);
        let source_len = source_text.len();
        let parent_lang = if parent_level == 0 {
            self.active_lookup
                .as_ref()
                .map(|r| r.lang)
                .unwrap_or_else(|| self.popup_lang(Lang::Zh))
        } else {
            self.popup_children
                .get(parent_level - 1)
                .map(|c| c.lang)
                .unwrap_or_else(|| self.popup_lang(Lang::Zh))
        };

        // Fast synchronous cache path for non-Latin CJK/Korean child lookups when the
        // hovered character's script matches the open book's cache.
        let book_lang = self.popup_lang(parent_lang);
        let script_matches_book_cache = match book_lang {
            Lang::Zh => hanstat::chars::is_han(first_ch),
            Lang::Ja => {
                hanstat::chars::is_han(first_ch) || hanstat_reading_core::chars::is_kana(first_ch)
            }
            Lang::Ko => hanstat::korean::is_syllable(first_ch),
            _ => false,
        };
        if !is_latin_char
            && !parent_lang.is_latin()
            && parent_lang == book_lang
            && script_matches_book_cache
            && let Some(hit) = self
                .dict_engine
                .lookup_cache_get(source_text, byte_start, 0, None)
        {
            self.popup_child_lookup_seq = self.popup_child_lookup_seq.wrapping_add(1);
            self.popup_child_lookup_latest.store(
                self.popup_child_lookup_seq,
                std::sync::atomic::Ordering::Release,
            );
            if let Some((ranges, groups)) = hit {
                let resolved_lang = if hanstat::korean::is_syllable(first_ch) {
                    Lang::Ko
                } else if hanstat_reading_core::chars::is_kana(first_ch) {
                    Lang::Ja
                } else {
                    parent_lang
                };
                self.install_child_popup(
                    parent_level,
                    source_len,
                    byte_start,
                    anchor_pos,
                    ranges,
                    groups,
                    resolved_lang,
                    cx,
                );
            }
            return;
        }

        let para_owned = source_text.to_owned();
        let show_unlisted = self.dict_engine.config.show_unlisted;
        let shared = self.dict_engine.shared_inner();
        self.popup_child_lookup_seq = self.popup_child_lookup_seq.wrapping_add(1);
        let seq = self.popup_child_lookup_seq;
        self.popup_child_lookup_latest
            .store(seq, std::sync::atomic::Ordering::Release);
        let latest = std::sync::Arc::clone(&self.popup_child_lookup_latest);
        cx.spawn(async move |this, cx| {
            let Some(abs_hit) = cx
                .background_executor()
                .spawn(async move {
                    crate::dict_popup::lookup_popup_context_coalesced(
                        &shared,
                        &para_owned,
                        byte_start,
                        parent_lang,
                        source_dict_idx,
                        is_explicit_link,
                        is_example_line,
                        &latest,
                        seq,
                        show_unlisted,
                    )
                })
                .await
            else {
                return;
            };
            let _ = this.update(cx, |app, cx| {
                if app.popup_child_lookup_seq != seq
                    || app.active_lookup.is_none()
                    || !app.is_reading()
                {
                    return;
                }
                if let Some((ranges, groups_arc, resolved_lang)) = abs_hit {
                    let first_start = ranges.first().map_or(byte_start, |r| r.start);
                    app.install_child_popup(
                        parent_level,
                        source_len,
                        first_start,
                        anchor_pos,
                        ranges,
                        (*groups_arc).clone(),
                        resolved_lang,
                        cx,
                    );
                }
            });
        })
        .detach();
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn install_child_popup(
        &mut self,
        parent_level: usize,
        source_len: usize,
        byte_start: usize,
        anchor_pos: gpui::Point<gpui::Pixels>,
        ranges: Vec<std::ops::Range<usize>>,
        mut groups: Vec<PopupGroup>,
        child_lang: Lang,
        cx: &mut Context<Self>,
    ) {
        if groups.is_empty() || parent_level >= 2 || self.active_lookup.is_none() {
            return;
        }
        if !self.popup_collapsed_overrides.is_empty() {
            for g in &mut groups {
                for e in &mut g.entries {
                    if !e.lines_loaded
                        && self.popup_collapsed_overrides.get(&e.dict_title) == Some(&false)
                    {
                        self.dict_engine.ensure_entry_lines(e);
                    }
                }
            }
        }
        let child_idx = parent_level;
        let dup_items: Vec<AnkiCardData> = groups
            .iter()
            .map(|g| anki_card_data_for_duplicate_check(g, child_lang))
            .collect();
        let meta = self.build_lookup_meta(&groups, child_lang);
        let child_bounds = gpui::Bounds::new(
            gpui::point(anchor_pos.x, anchor_pos.y - gpui::px(10.0)),
            gpui::size(gpui::px(24.0), gpui::px(20.0)),
        );
        let child = ActiveLookup {
            chapter_idx: parent_level + 1,
            para_idx: source_len,
            byte_start,
            highlight_byte_ranges: ranges,
            word_bounds: child_bounds,
            anchor_origin: anchor_pos,
            vertical: false,
            lang: child_lang,
            groups,
            meta,
        };
        self.popup_children.truncate(child_idx);
        self.popup_children.push(child);
        self.keep_child_popups();
        let lvl = (parent_level + 1).min(2);
        self.popup_lookup_rev[lvl] = self.popup_lookup_rev[lvl].wrapping_add(1);
        self.popup_layout_rev[lvl] = self.popup_layout_rev[lvl].wrapping_add(1);
        self.sync_unlisted_inputs(cx);
        self.check_lookup_duplicates(dup_items, child_lang, cx);
        self.notify_dict_popup(cx);
    }

    pub fn lookup_book_word(&mut self, word: String, cx: &mut Context<Self>) {
        let lang = self
            .full_analysis
            .as_ref()
            .map(|a| a.report.lang)
            .or_else(|| self.store.open_book.as_ref().map(|b| b.lang));
        let groups = self.dict_engine.lookup_word_standalone(&word, lang);
        self.book_lookup = Some((word, groups));
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dict_popup::LookupModifier;

    #[test]
    fn scan_delay_applies_only_when_lookup_key_is_none_and_nonzero() {
        assert_eq!(hover_scan_delay_ms(LookupModifier::None, 250), Some(250));
        assert_eq!(hover_scan_delay_ms(LookupModifier::None, 0), None);
        assert_eq!(hover_scan_delay_ms(LookupModifier::Shift, 250), None);
        assert_eq!(hover_scan_delay_ms(LookupModifier::Ctrl, 250), None);
        assert_eq!(hover_scan_delay_ms(LookupModifier::Alt, 250), None);
    }

    #[test]
    fn child_popup_scan_tracks_level_and_cancellation() {
        let mut scan = ChildPopupScan::default();
        let s0 = scan.arm(0);
        assert!(scan.matches(s0));

        // Leaving a different level does not cancel an armed scan (e.g. parent
        // hover-out arriving after child hover-in in GPUI bubble order).
        let s1 = scan.arm(1);
        assert!(!scan.matches(s0));
        assert!(scan.matches(s1));
        scan.cancel_level(0);
        assert!(scan.matches(s1));

        // Leaving the armed level cancels it.
        scan.cancel_level(1);
        assert!(!scan.matches(s1));

        // Truncating children above `level` preserves a scan armed on `level`,
        // while cancelling any scan armed on a closed child level.
        let s_parent = scan.arm(0);
        scan.cancel_above(0);
        assert!(scan.matches(s_parent));

        let s_child = scan.arm(1);
        scan.cancel_above(0);
        assert!(!scan.matches(s_child));
    }
}
